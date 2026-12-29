//! Strip levels, groups and sends shared by the mixer and the bus sheet.

use std::collections::BTreeSet;

use dioxus::prelude::*;
use mixer::{Levels, MixerAction, StripId};
use mixer_view_model::{Edit as Asked, Strip as Shown, gesture, strips};
use project::ProjectState;
use routing::{RoutingAction, Send, SendId};
use track::TrackId;

use crate::Touch;
use crate::frame::Frame;
use crate::sheet::Sheet;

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
            // Beside the track's own way out, whatever else it has: made with
            // nothing said, the track's only send would be taken for its output.
            let send = Send::to_track(project.next_send(), from, bus).beside();
            RoutingAction::AddSend {
                send: Send { gain, ..send },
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

/// The mixer’s horizontal position before opening FX.
#[derive(Clone, Copy)]
pub(crate) struct Scroll {
    pub strips: Signal<f64>,
}

pub(crate) fn use_scroll() -> Scroll {
    Scroll {
        strips: use_signal(|| 0.0),
    }
}

impl Scroll {
    pub fn clear(mut self) {
        self.strips.set(0.0);
    }
}

#[component]
pub(crate) fn Scrolled(mut offset: Signal<f64>, children: Element) -> Element {
    rsx! {
        div {
            class: "strips",
            onscroll: move |event| offset.set(event.scroll_left()),
            onmounted: move |event| {
                let at = *offset.peek();
                async move {
                    if at > 0.0 {
                        use dioxus::html::geometry::PixelsVector2D;
                        let to = PixelsVector2D::new(at, 0.0);
                        // Hosts without programmatic scroll open at the beginning.
                        let _ = event.scroll(to, ScrollBehavior::Instant).await;
                    }
                }
            },
            {children}
        }
    }
}

/// The bus the levels go into, none for the mix: the pages' and its sheet's.
#[derive(Clone, Copy)]
pub(crate) struct Into(pub Signal<Option<TrackId>>);

/// The groups opened, which stay so while another page is looked at.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Opened {
    /// Those whose tracks stand beside them among the strips.
    pub strips: Signal<BTreeSet<TrackId>>,
}

impl Opened {
    pub fn shut(mut self) {
        self.strips.set(BTreeSet::new());
    }
}

pub(crate) fn use_opened() -> Opened {
    Opened {
        strips: use_signal(BTreeSet::new),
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
