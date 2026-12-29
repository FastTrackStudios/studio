//! The mixer: a row a strip, the whole row its fader, dragged sideways so
//! the list still scrolls. Groups first, their tracks behind; or, for a
//! bus others send to (a monitor), how much of each goes there.

use std::collections::BTreeSet;

use dioxus::prelude::*;
use mixer::{Levels, MixerAction, StripId};
use mixer_view_model::{Edit as Asked, Strip as Shown, db_label, fader, gesture, master, strips};
use project::ProjectState;
use routing::{RoutingAction, Send, SendId};
use track::TrackId;

use crate::Touch;
use crate::frame::Frame;
use crate::icon::{I, Icon};
use crate::sheet::{Sheet, Showing};
use crate::strip::effect_count;

/// A finger that went less far than this hasn't said what it does.
const SLOP: f64 = 10.0;
/// It goes along the fader when it goes this many times further across than
/// up or down; anything else scrolls the list, however long it goes on.
const ALONG: f64 = 1.7;
/// Two taps within this reset the fader.
pub(crate) const TWICE_MS: f64 = 320.0;
/// The foot of a meter, dB.
const METER_FLOOR: f64 = -60.0;

/// A row: a strip, its colour, and the level it shows (its own, or into a
/// bus).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: StripId,
    pub name: String,
    pub colour: String,
    pub gain: f64,
    pub muted: bool,
    pub soloed: bool,
    /// Heard: not silenced by another's solo.
    pub heard: bool,
    pub folder: bool,
    /// The send this row's level is, or none yet, when mixing into a bus.
    pub send: Option<SendId>,
}

/// The first group of the mix, if it has any.
pub fn first_group(project: &ProjectState) -> Option<TrackId> {
    rows(project, None, None)
        .into_iter()
        .find(|row| row.folder)
        .and_then(|row| track_of(row.id))
}

pub(crate) fn track_of(id: StripId) -> Option<TrackId> {
    match id {
        StripId::Track(track) => Some(track),
        StripId::Master(_) => None,
    }
}

pub(crate) fn colour_of(color: Option<u32>) -> String {
    color.map_or_else(|| "#4d6f94".to_owned(), |rgb| format!("#{:06x}", rgb & 0xff_ffff))
}

pub(crate) fn row_of(strip: &Shown) -> Row {
    Row {
        id: strip.id,
        name: strip.name.clone(),
        colour: colour_of(strip.color),
        gain: strip.volume,
        muted: strip.muted,
        soloed: strip.soloed,
        heard: !strip.silenced_by_solo,
        folder: strip.is_folder,
        send: None,
    }
}

/// The rows in `group` (none: the top), as levels into `bus` when one is
/// mixed; the bus itself is left out.
pub fn rows(project: &ProjectState, group: Option<TrackId>, bus: Option<TrackId>) -> Vec<Row> {
    strips(project, None)
        .iter()
        .filter(|strip| !strip.hidden_in_mixer)
        .filter_map(|strip| Some((strip, track_of(strip.id)?)))
        .filter(|(_, track)| project.tracks.get(*track).is_some_and(|here| here.parent == group) && Some(*track) != bus)
        .map(|(strip, track)| {
            let row = row_of(strip);
            let Some(bus) = bus else { return row };
            let send = project.routing.sends_from(track).find(|send| send.to_track_id() == Some(bus));
            Row {
                gain: send.map_or(0.0, |send| send.gain),
                muted: send.is_some_and(|send| send.muted),
                send: send.map(|send| send.id),
                ..row
            }
        })
        .collect()
}

/// The buses others send to, by name.
pub fn buses(project: &ProjectState) -> Vec<(TrackId, String)> {
    let tracks = project.tracks.all().iter();
    tracks
        .filter(|track| project.routing.receives(track.id).next().is_some())
        .map(|track| (track.id, track.name.clone()))
        .collect()
}

/// `row` to `gain`: its fader, or its send into `bus` (made if there's none).
pub fn set_gain(project: &ProjectState, row: &Row, bus: Option<TrackId>, gain: f64) -> Asked {
    match (bus, row.send, track_of(row.id)) {
        (Some(_), Some(id), _) => RoutingAction::SetSendLevel { id, gain }.into(),
        (Some(bus), None, Some(from)) => {
            let id = SendId(project.routing.sends().iter().map(|send| send.id.0).max().unwrap_or(0) + 1);
            RoutingAction::AddSend {
                send: Send {
                    gain,
                    ..Send::to_track(id, from, bus)
                },
            }
            .into()
        }
        _ => gesture::set_volume(row.id, gain),
    }
}

pub(crate) fn asks_mute(row: &Row, bus: bool) -> Option<Asked> {
    match (bus, row.send) {
        (true, Some(id)) => Some(RoutingAction::SetSendMute { id, muted: !row.muted }.into()),
        (true, None) => None,
        (false, _) => Some(Asked::Project(
            MixerAction::SetMute {
                id: row.id,
                muted: !row.muted,
            }
            .into(),
        )),
    }
}

pub(crate) fn asks_solo(row: &Row) -> Option<Asked> {
    Some(Asked::Project(
        MixerAction::SetSolo {
            id: track_of(row.id)?,
            soloed: !row.soloed,
        }
        .into(),
    ))
}

/// Where a fader held at `from` (0 to 1) is, dragged `by` px along `width`.
pub fn dragged(from: f64, by: f64, width: f64) -> f64 {
    (from + by / width.max(1.0)).clamp(0.0, 1.0)
}

/// What a finger that went `x` and `y` px from where it came down does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goes {
    /// Nothing yet: it may be a tap.
    Nowhere,
    Along,
    /// It scrolls: this finger moves no fader any more.
    Elsewhere,
}

pub fn goes(x: f64, y: f64) -> Goes {
    match (x.abs(), y.abs()) {
        (x, y) if x.hypot(y) < SLOP => Goes::Nowhere,
        (x, y) if x > ALONG * y => Goes::Along,
        _ => Goes::Elsewhere,
    }
}

/// Whether a pointer gone from what it's on lets go of what it holds. A
/// finger doesn't, wherever it goes: a browser leaves it what it was put on,
/// and Blitz does for `data-pointer-capture`.
pub(crate) fn leaves(event: &PointerEvent) -> bool {
    event.pointer_type() != "touch"
}

/// The host told of a page's drag ([`Touch::held`]): one that begins ends
/// once, also where the page goes away under the finger.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Hold {
    on: Signal<bool>,
    held: Callback<bool>,
}

impl Hold {
    pub(crate) fn begins(mut self) {
        if !self.on.replace(true) {
            self.held.call(true);
        }
    }

    pub(crate) fn ends(mut self) {
        if self.on.replace(false) {
            self.held.call(false);
        }
    }
}

pub(crate) fn use_hold() -> Hold {
    let held = use_context::<Touch>().held;
    let on = use_signal(|| false);
    let hold = Hold { on, held };
    use_drop(move || hold.ends());
    hold
}

/// How far along its row a meter reaches, 0 to 1.
pub fn meter(levels: &Levels) -> f64 {
    let peak = f64::from(levels.hold_left.max(levels.hold_right));
    if peak <= 0.0 {
        0.0
    } else {
        (1.0 - 20.0 * peak.log10() / METER_FLOOR).clamp(0.0, 1.0)
    }
}

/// What was under the thumb before opening FX. Each scroll area has its
/// own offset so the master and the adjacent pane stay put.
#[derive(Clone, Copy)]
pub(crate) struct Scroll {
    pub strips: Signal<f64>,
    top: Signal<f64>,
    inside: Signal<f64>,
}

pub(crate) fn use_scroll() -> Scroll {
    Scroll {
        strips: use_signal(|| 0.0),
        top: use_signal(|| 0.0),
        inside: use_signal(|| 0.0),
    }
}

impl Scroll {
    pub fn clear(mut self) {
        self.strips.set(0.0);
        self.top.set(0.0);
        self.inside.set(0.0);
    }
}

#[component]
pub(crate) fn Scrolled(mut offset: Signal<f64>, #[props(default)] across: bool, children: Element) -> Element {
    rsx! {
        div {
            class: if across { "strips" } else { "st-scroll" },
            onscroll: move |event| offset.set(if across { event.scroll_left() } else { event.scroll_top() }),
            onmounted: move |event| {
                let at = *offset.peek();
                async move {
                    if at > 0.0 {
                        use dioxus::html::geometry::PixelsVector2D;
                        let to = if across { PixelsVector2D::new(at, 0.0) } else { PixelsVector2D::new(0.0, at) };
                        // Hosts without programmatic scroll open at the beginning.
                        let _ = event.scroll(to, ScrollBehavior::Instant).await;
                    }
                }
            },
            {children}
        }
    }
}

/// A finger on a fader.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    pointer: i32,
    row: Row,
    from: f64,
    x: f64,
    y: f64,
    width: f64,
    moving: bool,
}

/// What the whole page shares: the finger on a fader, the last press, the bus.
#[derive(Clone, Copy, PartialEq)]
struct Hand {
    held: Signal<Option<Held>>,
    /// When, and on which strip, a fader was last tapped.
    tapped: Signal<Option<(f64, StripId)>>,
}

/// The bus the levels go into, none for the mix: the pages' and its sheet's.
#[derive(Clone, Copy)]
pub(crate) struct Into(pub Signal<Option<TrackId>>);

/// The groups opened, which stay so while another page is looked at.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Opened {
    /// The one the list of tracks is in.
    pub group: Signal<Option<TrackId>>,
    /// Those whose tracks stand beside them among the strips.
    pub strips: Signal<BTreeSet<TrackId>>,
}

impl Opened {
    pub fn shut(mut self) {
        self.group.set(None);
        self.strips.set(BTreeSet::new());
    }
}

pub(crate) fn use_opened() -> Opened {
    Opened {
        group: use_signal(|| None),
        strips: use_signal(BTreeSet::new),
    }
}

#[component]
pub fn MixerPage(width: f64, wide: bool) -> Element {
    let touch = use_context::<Touch>();
    let Opened { mut group, .. } = use_context();
    let scroll = use_context::<Scroll>();
    let hand = Hand {
        held: use_signal(|| None),
        tapped: use_signal(|| None),
    };
    use_context_provider(|| hand);
    let Hand { mut held, mut tapped } = hand;
    let hold = use_hold();
    let Into(bus) = use_context();
    // A bus or a group taken away (undone, or by someone else) is left. Two
    // panes open on the first group, not on nothing.
    let here = use_memo(use_reactive!(|wide| {
        let project = touch.project.read();
        (
            group()
                .filter(|id| project.tracks.get(*id).is_some())
                .or_else(|| wide.then(|| first_group(&project)).flatten()),
            bus().filter(|id| project.tracks.get(*id).is_some()),
        )
    }));
    let top = use_memo(move || rows(&touch.project.read(), None, here().1));
    let inside = use_memo(move || {
        here()
            .0
            .map(|id| rows(&touch.project.read(), Some(id), here().1))
            .unwrap_or_default()
    });
    let name = use_memo(move || {
        here()
            .0
            .and_then(|id| touch.project.read().tracks.get(id).map(|track| track.name.clone()))
    });
    let above = move || here().0.and_then(|id| touch.project.peek().tracks.get(id)?.parent);
    let foot = use_memo(move || {
        let project = touch.project.read();
        match here().1 {
            Some(bus) => strips(&project, None)
                .iter()
                .find(|strip| strip.id == StripId::Track(bus))
                .map(row_of),
            None => Some(Row {
                name: "Master".to_owned(),
                colour: "#2e9bff".to_owned(),
                ..row_of(&master(&project))
            }),
        }
    });
    let keys = if wide { 56.0 } else { 44.0 };
    // A row's fader: what its three keys and the gaps leave.
    let fader = move |room: f64| room - 3.0 * (keys + 6.0);
    let whole = width - 24.0;
    let pane = |share: f64| (whole - 12.0) * share;
    // The finger lifted (`up`), or taken away: a tap is only the first.
    let mut let_go = move |event: &PointerEvent, up: bool| {
        // Another finger's: this one is still on it.
        if held.peek().as_ref().is_none_or(|now| now.pointer != event.pointer_id()) {
            return;
        }
        let Some(now) = held.write().take() else { return };
        if now.moving {
            hold.ends();
            return;
        }
        let at = (touch.now_ms)();
        let id = now.row.id;
        let twice = tapped.peek().is_some_and(|(then, on)| on == id && at - then < TWICE_MS);
        tapped.set((up && !twice).then_some((at, id)));
        if up && twice {
            let to = here.peek().1.filter(|bus| StripId::Track(*bus) != id);
            let edit = set_gain(&touch.project.peek(), &now.row, to, 1.0);
            touch.run.call(edit.into());
        }
    };
    rsx! {
        div {
            style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column;",
            onpointermove: move |event| {
                let Some(mut now) = held.peek().clone() else { return };
                if now.pointer != event.pointer_id() {
                    return;
                }
                let by = event.client_coordinates().x - now.x;
                if !now.moving {
                    match goes(by, event.client_coordinates().y - now.y) {
                        Goes::Nowhere => return,
                        Goes::Elsewhere => {
                            held.set(None);
                            tapped.set(None);
                            return;
                        }
                        Goes::Along => {}
                    }
                    tapped.set(None);
                    // From here, so the level doesn't jump by the slop.
                    now.moving = true;
                    now.x = event.client_coordinates().x;
                    held.set(Some(now));
                    hold.begins();
                    event.prevent_default();
                    return;
                }
                // The finger is the fader's: it scrolls nothing.
                event.prevent_default();
                let gain = fader::gain(dragged(now.from, by, now.width));
                let project = touch.project.peek().clone();
                let to = here.peek().1.filter(|bus| StripId::Track(*bus) != now.row.id);
                // A send made by this drag is set, not made again.
                let row = to.and_then(|bus| {
                    let from = track_of(now.row.id)?;
                    let send = project.routing.sends_from(from).find(|send| send.to_track_id() == Some(bus))?.id;
                    Some(Row { send: Some(send), ..now.row.clone() })
                }).unwrap_or_else(|| now.row.clone());
                touch.run.call(set_gain(&project, &row, to, gain).into());
            },
            onpointerup: move |event| let_go(&event, true),
            onpointercancel: move |event| let_go(&event, false),
            onpointerleave: move |event| if leaves(&event) { let_go(&event, false) },
            if wide && here().0.is_some() {
                div { class: "st-two even",
                    div { class: "st-pane", Scrolled { offset: scroll.top,
                        Rows { rows: top(), open: here().0, width: fader(pane(0.5)), on_into: move |id| group.set(Some(id)) }
                    } }
                    div { class: "st-pane",
                        // A folder in the folder: back out of it.
                        if above().is_some() && let Some(name) = name() { Up { name, on_up: move |()| group.set(above()) } }
                        for folder in [here().0] {
                            Scrolled { key: "{folder:?}", offset: scroll.inside,
                                Rows { rows: inside(), open: None, width: fader(pane(0.5)), on_into: move |id| group.set(Some(id)) }
                            }
                        }
                    }
                }
            } else {
                if let Some(name) = name() { Up { name, on_up: move |()| group.set(above()) } }
                for folder in [here().0] {
                    Scrolled { key: "{folder:?}", offset: if folder.is_some() { scroll.inside } else { scroll.top },
                        Rows { rows: if folder.is_some() { inside() } else { top() }, open: None, width: fader(whole), on_into: move |id| group.set(Some(id)) }
                    }
                }
            }
            if let Some(row) = foot() {
                div { class: "st-master", "data-touch-master": "", FaderRow { row, width: fader(whole) + keys + 6.0, own: true } }
            }
        }
    }
}

/// What the levels go into: the mix, or a bus others send to (a monitor).
#[component]
pub(crate) fn BusSheet() -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Frame>().shows;
    let Into(mut bus) = use_context();
    let mut to = move |id: Option<TrackId>| {
        bus.set(id);
        shows.set(None);
    };
    rsx! {
        Sheet { name: "Levels into",
            div { class: "st-sections",
                button { class: "st-song", "data-touch-bus": "", aria_current: "{bus().is_none()}", onclick: move |_| to(None), span { class: "n", "Mix" } }
                for (id, name) in buses(&touch.project.read()) {
                    button { key: "{id.0}", class: "st-song", "data-touch-bus": "{name}", aria_current: "{bus() == Some(id)}", onclick: move |_| to(Some(id)), span { class: "n", "{name}" } }
                }
            }
        }
    }
}

#[component]
fn Up(name: String, on_up: EventHandler<()>) -> Element {
    rsx! {
        button { class: "st-up", "data-touch": "up", onclick: move |_| on_up.call(()), Icon { name: I::Out, size: 24 } "{name}" }
    }
}

#[component]
fn Rows(rows: Vec<Row>, open: Option<TrackId>, width: f64, on_into: EventHandler<TrackId>) -> Element {
    rsx! {
        div { class: "st-rows",
            for row in rows {
                FaderRow { key: "{row.id:?}", open: open.is_some() && track_of(row.id) == open, row, width, on_into }
            }
        }
    }
}

/// One strip: its fader, its effects, Mute and Solo. `own`: its own level though a bus
/// is mixed (the bus's at the foot).
#[component]
fn FaderRow(
    row: Row,
    width: f64,
    #[props(default)] open: bool,
    #[props(default)] own: bool,
    #[props(default)] on_into: Option<EventHandler<TrackId>>,
) -> Element {
    let touch = use_context::<Touch>();
    let Hand { mut held, .. } = use_context();
    let Into(bus) = use_context();
    let frame = use_context::<Frame>();
    let mut shows = frame.shows;
    let into = if own { None } else { bus() };
    // Width changes with rotation, opening a folder and the master's
    // shorter row of keys. Freeze the rendered width for this gesture.
    let mut measured = use_signal(|| None);
    let at = fader::position(row.gain);
    let id = row.id;
    let level = use_memo(use_reactive!(|id| {
        let levels = touch.levels.read();
        levels
            .iter()
            .find(|(strip, _)| *strip == id)
            .map(|(_, levels)| ((meter(levels) * 200.0).round() / 200.0, levels.clipped()))
    }));
    let enter = on_into.filter(|_| row.folder).zip(track_of(id));
    // The foot's says what the levels go into, where there's a choice.
    let chooses = use_memo(move || own && !buses(&touch.project.read()).is_empty());
    let leads = enter.is_some() || chooses();
    let asked = move |edit: Option<Asked>| {
        if let Some(edit) = edit {
            touch.run.call(edit.into());
        }
    };
    let (muted, soloed) = (row.muted, row.soloed);
    let effects = use_memo(use_reactive!(|id| effect_count(&touch.project.read(), id)));
    rsx! {
        div { class: if open { "st-row sel" } else { "st-row" }, "data-touch-strip": "{row.name}",
            div {
                class: "st-fader",
                class: if leads { "st-group" },
                class: if row.muted || !row.heard { "off" },
                style: "--c:{row.colour}",
                "data-touch-fader": "{db_label(row.gain)}",
                "data-pointer-capture": "",
                role: "slider",
                aria_label: "{row.name}",
                aria_valuetext: "{db_label(row.gain)} dB",
                onresize: move |event| {
                    if let Ok(size) = event.get_content_box_size() && size.width > 0.0 {
                        measured.set(Some(size.width));
                    }
                },
                onpointerdown: {
                    let row = row.clone();
                    move |event: PointerEvent| {
                        if held.peek().is_some() && !event.is_primary() {
                            return;
                        }
                        let from = event.client_coordinates();
                        held.set(Some(Held { pointer: event.pointer_id(), row: row.clone(), from: at, x: from.x, y: from.y, width: measured.peek().unwrap_or(width), moving: false }));
                    }
                },
                div { class: "st-level", style: "transform:scaleX({at})" }
                div { class: "edge", style: "left:{at * 100.0}%" }
                span { class: "unity", style: "left:{fader::position(1.0) * 100.0}%" }
                if let Some((through, hot)) = level() {
                    div { class: "st-meter", i { class: if hot { "hot" } else { "" }, style: "transform:scaleX({through})" } }
                }
                if let Some((into, track)) = enter {
                    button { class: "st-into", "data-touch-into": "", aria_label: "The tracks in {row.name}", onpointerdown: move |event| event.stop_propagation(), onclick: move |_| into.call(track),
                        Icon { name: I::Into, size: 24 }
                    }
                } else if chooses() {
                    button { class: "st-into", "data-touch": "buses", aria_label: "What the levels go into", onpointerdown: move |event| event.stop_propagation(), onclick: move |_| shows.set(Some(Showing::Buses)),
                        Icon { name: I::Buses, size: 22 }
                    }
                }
                div { class: "words",
                    span { class: "n", "{row.name}" }
                    span { class: "db num", "{db_label(row.gain)}" }
                }
            }
            button { class: "st-key fx", "data-touch": "effects", aria_label: "{row.name}: pan, sends and effects", onclick: move |_| frame.open_fx(id),
                "FX"
                if effects() > 0 { i { class: "num", "{effects}" } }
            }
            button { class: "st-key m", "data-touch": "mute", aria_label: "Mute {row.name}", aria_pressed: "{muted}",
                onclick: { let row = row.clone(); move |_| asked(asks_mute(&row, into.is_some())) },
                "M"
            }
            if track_of(id).is_some() {
                button { class: "st-key s", "data-touch": "solo", aria_label: "Solo {row.name}", aria_pressed: "{soloed}",
                    onclick: { let row = row.clone(); move |_| asked(asks_solo(&row)) },
                    "S"
                }
            }
        }
    }
}
