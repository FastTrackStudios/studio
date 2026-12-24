//! The mixer: a row a strip, the whole row its fader, dragged sideways so
//! the list still scrolls. Groups first, their tracks behind; or, for a
//! bus others send to (a monitor), how much of each goes there.

use dioxus::prelude::*;
use mixer::{Levels, MixerAction, StripId};
use mixer_view_model::{Edit as Asked, Strip as Shown, db_label, fader, gesture, master, strips};
use project::ProjectState;
use routing::{RoutingAction, Send, SendId};
use track::TrackId;

use crate::icon::{I, Icon};
use crate::{Strip, Touch};

/// Sideways this far before a press is a drag: less is a scroll's or a tap's.
const SLOP: f64 = 8.0;
/// Two presses within this reset the fader.
const TWICE_MS: f64 = 320.0;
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

fn track_of(id: StripId) -> Option<TrackId> {
    match id {
        StripId::Track(track) => Some(track),
        StripId::Master(_) => None,
    }
}

fn colour_of(color: Option<u32>) -> String {
    color.map_or_else(|| "#4d6f94".to_owned(), |rgb| format!("#{:06x}", rgb & 0xff_ffff))
}

fn row_of(strip: &Shown) -> Row {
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

fn mute(row: &Row, bus: bool) -> Option<Asked> {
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

fn solo(row: &Row) -> Option<Asked> {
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

/// How far along its row a meter reaches, 0 to 1.
pub fn meter(levels: &Levels) -> f64 {
    let peak = f64::from(levels.hold_left.max(levels.hold_right));
    if peak <= 0.0 {
        0.0
    } else {
        (1.0 - 20.0 * peak.log10() / METER_FLOOR).clamp(0.0, 1.0)
    }
}

/// A finger on a fader.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    pointer: i32,
    row: Row,
    from: f64,
    x: f64,
    width: f64,
    moving: bool,
}

/// What the whole page shares: the finger on a fader, the last press, the bus.
#[derive(Clone, Copy, PartialEq)]
struct Hand {
    held: Signal<Option<Held>>,
    /// When, and on which strip, a fader was last pressed.
    pressed: Signal<Option<(f64, StripId)>>,
    bus: Signal<Option<TrackId>>,
}

#[component]
pub fn MixerPage(width: f64, wide: bool) -> Element {
    let touch = use_context::<Touch>();
    let mut group = use_signal(|| None::<TrackId>);
    let hand = Hand {
        held: use_signal(|| None),
        pressed: use_signal(|| None),
        bus: use_signal(|| None),
    };
    use_context_provider(|| hand);
    let Hand { mut held, mut bus, .. } = hand;
    let listed = use_memo(move || buses(&touch.project.read()));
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
    let keys = if wide { 56.0 } else { 48.0 };
    // A row's fader: what its two keys and the gaps leave.
    let fader = move |room: f64| room - 2.0 * (keys + 6.0);
    let whole = width - 24.0;
    let pane = |share: f64| (whole - 12.0) * share;
    let mut let_go = move || {
        if held.write().take().is_some_and(|held| held.moving) {
            touch.held.call(false);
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
                    if by.abs() < SLOP {
                        return;
                    }
                    // From here, so the level doesn't jump by the slop.
                    now.moving = true;
                    now.x = event.client_coordinates().x;
                    held.set(Some(now));
                    touch.held.call(true);
                    return;
                }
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
            onpointerup: move |_| let_go(),
            onpointercancel: move |_| let_go(),
            onpointerleave: move |_| let_go(),
            Strip {}
            if !listed.read().is_empty() {
                div { class: "st-pick",
                    button { "data-touch-bus": "", aria_pressed: "{here().1.is_none()}", onclick: move |_| bus.set(None), "Mix" }
                    for (id, name) in listed() {
                        button { key: "{id.0}", "data-touch-bus": "{name}", aria_pressed: "{here().1 == Some(id)}", onclick: move |_| bus.set(Some(id)), "{name}" }
                    }
                }
            }
            if wide && here().0.is_some() {
                div { class: "st-two even",
                    div { class: "st-pane", div { class: "st-scroll",
                        Rows { rows: top(), open: here().0, width: fader(pane(1.0 / 2.25)), on_into: move |id| group.set(Some(id)) }
                    } }
                    div { class: "st-pane",
                        // A folder in the folder: back out of it.
                        if above().is_some() && let Some(name) = name() { Up { name, on_up: move |()| group.set(above()) } }
                        div { class: "st-scroll",
                            Rows { rows: inside(), open: None, width: fader(pane(1.25 / 2.25)), on_into: move |id| group.set(Some(id)) }
                        }
                    }
                }
            } else {
                if let Some(name) = name() { Up { name, on_up: move |()| group.set(above()) } }
                div { class: "st-scroll",
                    Rows { rows: if here().0.is_some() { inside() } else { top() }, open: None, width: fader(whole), on_into: move |id| group.set(Some(id)) }
                }
            }
            if let Some(row) = foot() {
                div { class: "st-master", "data-touch-master": "", FaderRow { row, width: fader(whole), own: true } }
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

/// One strip: its fader, Mute and Solo. `own`: its own level though a bus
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
    let Hand {
        mut held,
        mut pressed,
        bus,
    } = use_context();
    let into = if own { None } else { bus() };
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
    let asked = move |edit: Option<Asked>| {
        if let Some(edit) = edit {
            touch.run.call(edit.into());
        }
    };
    let (muted, soloed) = (row.muted, row.soloed);
    rsx! {
        div { class: if open { "st-row sel" } else { "st-row" }, "data-touch-strip": "{row.name}",
            div {
                class: if enter.is_some() && (row.muted || !row.heard) { "st-fader st-group off" } else if enter.is_some() { "st-fader st-group" } else if row.muted || !row.heard { "st-fader off" } else { "st-fader" },
                style: "--c:{row.colour}",
                "data-touch-fader": "{db_label(row.gain)}",
                role: "slider",
                aria_label: "{row.name}",
                aria_valuetext: "{db_label(row.gain)} dB",
                onpointerdown: {
                    let row = row.clone();
                    move |event: PointerEvent| {
                        if held.peek().is_some() {
                            return;
                        }
                        let now = (touch.now_ms)();
                        if pressed.replace(Some((now, id))).is_some_and(|(then, on)| on == id && now - then < TWICE_MS) {
                            pressed.set(None);
                            let edit = set_gain(&touch.project.peek(), &row, into, 1.0);
                            touch.run.call(edit.into());
                            return;
                        }
                        held.set(Some(Held { pointer: event.pointer_id(), row: row.clone(), from: at, x: event.client_coordinates().x, width, moving: false }));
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
                }
                div { class: "words",
                    span { class: "n", "{row.name}" }
                    span { class: "db num", "{db_label(row.gain)}" }
                }
            }
            button { class: "st-key m", "data-touch": "mute", aria_label: "Mute {row.name}", aria_pressed: "{muted}",
                onclick: { let row = row.clone(); move |_| asked(mute(&row, into.is_some())) },
                "M"
            }
            if track_of(id).is_some() {
                button { class: "st-key s", "data-touch": "solo", aria_label: "Solo {row.name}", aria_pressed: "{soloed}",
                    onclick: { let row = row.clone(); move |_| asked(solo(&row)) },
                    "S"
                }
            }
        }
    }
}
