//! Mix: the strips upright beside each other, scrolled sideways, the master
//! always at the right. A fader goes as far as the finger, up and down. A
//! group's tracks come out beside it.

use std::collections::BTreeSet;
use std::rc::Rc;

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{db_label, fader, master, strips};
use project::ProjectState;
use routing::Send;
use track::TrackId;

use crate::Touch;
use crate::frame::Frame;
use crate::icon::{I, Icon};
use crate::mix::{
    Goes, Into, Opened, Row, TWICE_MS, asks_mute, asks_solo, buses, dragged, goes, leaves, meter, row_of, rows, set_gain, track_of,
    use_hold,
};
use crate::sheet::Showing;
use crate::strip::effect_count;

/// The cap's height: a fader's way is this much shorter than its slot.
const CAP: f64 = 24.0;

/// A strip's place among the others.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub row: Row,
    /// How many groups it is in.
    pub depth: usize,
}

/// The strips from left to right: each group, and after one of `open` its
/// tracks.
pub fn columns(project: &ProjectState, open: &BTreeSet<TrackId>, bus: Option<TrackId>) -> Vec<Column> {
    fn into(project: &ProjectState, open: &BTreeSet<TrackId>, bus: Option<TrackId>, group: Option<TrackId>, depth: usize) -> Vec<Column> {
        let each = |row: Row| {
            let inside = track_of(row.id).filter(|id| row.folder && open.contains(id));
            let inside = inside.map(|id| into(project, open, bus, Some(id), depth + 1));
            std::iter::once(Column { row, depth }).chain(inside.unwrap_or_default())
        };
        rows(project, group, bus).into_iter().flat_map(each).collect()
    }
    into(project, open, bus, None, 0)
}

/// A finger on a fader.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    pointer: i32,
    row: Row,
    from: f64,
    x: f64,
    y: f64,
    moving: bool,
}

/// The finger, the last press, and the slots' height: every strip's.
#[derive(Clone, Copy, PartialEq)]
struct Hand {
    held: Signal<Option<Held>>,
    tapped: Signal<Option<(f64, StripId)>>,
    slot: Signal<Option<Rc<MountedData>>>,
    way: Signal<f64>,
}

impl Hand {
    /// A second finger takes nothing; the first of a touch does, whatever
    /// was held before it.
    fn take(mut self, held: Held, first: bool) {
        if self.held.peek().is_some() && !first {
            return;
        }
        self.held.set(Some(held));
        // As high as it is now: the page is another size once it's turned.
        let (slot, mut way) = (self.slot.peek().clone(), self.way);
        spawn(async move {
            let Some(slot) = slot else { return };
            if let Ok(at) = slot.get_client_rect().await {
                way.set((at.size.height - CAP).max(1.0));
            }
        });
    }
}

#[component]
pub fn MixPage() -> Element {
    let touch = use_context::<Touch>();
    let Into(bus) = use_context();
    let scroll = use_context::<crate::mix::Scroll>();
    let Opened { strips: mut open, .. } = use_context();
    let hand = Hand {
        held: use_signal(|| None),
        tapped: use_signal(|| None),
        slot: use_signal(|| None),
        way: use_signal(|| 260.0),
    };
    use_context_provider(|| hand);
    let Hand {
        mut held, mut tapped, way, ..
    } = hand;
    let hold = use_hold();
    // One taken away (undone, or by someone else) is left.
    let into = use_memo(move || bus().filter(|id| touch.project.read().tracks.get(*id).is_some()));
    let shown = use_memo(move || columns(&touch.project.read(), &open.read(), into()));
    let last = use_memo(move || {
        let project = touch.project.read();
        match into() {
            Some(bus) => strips(&project, None)
                .iter()
                .find(|strip| strip.id == StripId::Track(bus))
                .map(row_of),
            None => Some(Row {
                name: "Master".to_owned(),
                colour: "#fff".to_owned(),
                ..row_of(&master(&project))
            }),
        }
    });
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
            let to = into.peek().filter(|bus| StripId::Track(*bus) != id);
            let edit = set_gain(&touch.project.peek(), &now.row, to, 1.0);
            touch.run.call(edit.into());
        }
    };
    rsx! {
        div { class: "st-mix",
            onpointermove: move |event| {
                let Some(mut now) = held.peek().clone() else { return };
                if now.pointer != event.pointer_id() {
                    return;
                }
                let at = event.client_coordinates();
                if !now.moving {
                    match goes(at.y - now.y, at.x - now.x) {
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
                    now.y = at.y;
                    held.set(Some(now));
                    hold.begins();
                    event.prevent_default();
                    return;
                }
                // The finger is the fader's: the strips don't scroll.
                event.prevent_default();
                let gain = fader::gain(dragged(now.from, now.y - at.y, *way.peek()));
                let project = touch.project.peek().clone();
                let to = into.peek().filter(|bus| StripId::Track(*bus) != now.row.id);
                touch.run.call(set_gain(&project, &sent(&project, &now.row, to), to, gain).into());
            },
            onpointerup: move |event| let_go(&event, true),
            onpointercancel: move |event| let_go(&event, false),
            onpointerleave: move |event| if leaves(&event) { let_go(&event, false) },
            crate::mix::Scrolled { offset: scroll.strips, across: true,
                for Column { row, depth } in shown() {
                    Upright {
                        key: "{row.id:?}",
                        open: track_of(row.id).is_some_and(|id| open.read().contains(&id)),
                        row, depth,
                        on_open: move |id| {
                            let mut open = open.write();
                            if !open.remove(&id) {
                                open.insert(id);
                            }
                        },
                    }
                }
            }
            if let Some(row) = last() {
                div { class: "last", "data-touch-master": "", Upright { row, own: true } }
            }
        }
    }
}

/// `row` with its send into `bus`, one made by this very drag too: that is
/// set, not made again.
fn sent(project: &ProjectState, row: &Row, bus: Option<TrackId>) -> Row {
    let made = track_of(row.id).zip(bus).and_then(|(from, bus)| {
        let mut sends = project.routing.sends_from(from);
        sends.find(|send: &&Send| send.to_track_id() == Some(bus)).map(|send| send.id)
    });
    Row {
        send: made.or(row.send),
        ..row.clone()
    }
}

/// Keep the distinguishing end of a track name even on renderers that
/// clip text without drawing the CSS ellipsis.
pub(crate) fn label(name: &str, room: usize) -> String {
    let count = name.chars().count();
    if count <= room {
        return name.to_owned();
    }
    let tail = room / 2;
    let front = name.chars().take(room - tail - 1).collect::<String>();
    let end = name.chars().skip(count - tail).collect::<String>();
    format!("{front}…{end}")
}

/// One strip. `own`: its own level though a bus is mixed (the bus's, last).
#[component]
fn Upright(
    row: Row,
    #[props(default)] depth: usize,
    #[props(default)] open: bool,
    #[props(default)] own: bool,
    #[props(default)] on_open: Option<EventHandler<TrackId>>,
) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let hand = use_context::<Hand>();
    let Into(bus) = use_context();
    let mut shows = frame.shows;
    let id = row.id;
    let at = fader::position(row.gain);
    let level = use_memo(use_reactive!(|id| {
        let levels = touch.levels.read();
        let levels = levels.iter().find(|(strip, _)| *strip == id);
        levels.map(|(_, levels)| ((meter(levels) * 100.0).round() / 100.0, levels.clipped()))
    }));
    let effects = use_memo(use_reactive!(|id| effect_count(&touch.project.read(), id)));
    // The last says what the levels go into, where there's a choice.
    let chooses = use_memo(move || own && !buses(&touch.project.read()).is_empty());
    let group = on_open.filter(|_| row.folder).zip(track_of(id));
    let into = if own { None } else { bus() };
    let asked = move |edit: Option<mixer_view_model::Edit>| {
        if let Some(edit) = edit {
            touch.run.call(edit.into());
        }
    };
    let (muted, soloed) = (row.muted, row.soloed);
    let mut slot = hand.slot;
    rsx! {
        div { class: "strip", class: if depth > 0 { "in" }, class: if open { "open" }, class: if muted || !row.heard { "off" }, style: "--c:{row.colour}", "data-touch-strip": "{row.name}",
            if let Some((on_open, track)) = group {
                button { class: "name", "data-touch-into": "", aria_expanded: "{open}", aria_label: "The tracks in {row.name}", onclick: move |_| on_open.call(track),
                    span { {label(&row.name, 7)} }
                    Icon { name: if open { I::Out } else { I::Into }, size: 14 }
                }
            } else {
                div { class: "name", title: "{row.name}", span { {label(&row.name, 8)} } }
            }
            span { class: "db num", "{db_label(row.gain)}" }
            div { class: "slot", "data-touch-fader": "{db_label(row.gain)}", "data-pointer-capture": "", role: "slider", aria_label: "{row.name}", aria_orientation: "vertical", aria_valuetext: "{db_label(row.gain)} dB",
                onmounted: move |event| if own { slot.set(Some(event.data())) },
                onpointerdown: {
                    let row = row.clone();
                    move |event: PointerEvent| {
                        let down = event.client_coordinates();
                        hand.take(Held { pointer: event.pointer_id(), row: row.clone(), from: at, x: down.x, y: down.y, moving: false }, event.is_primary());
                    }
                },
                div { class: "st-meter",
                    if let Some((through, hot)) = level() { i { class: if hot { "hot" }, style: "transform:scaleY({through})" } }
                }
                div { class: "way",
                    u { style: "bottom:{fader::position(1.0) * 100.0}%" }
                    b { style: "bottom:{at * 100.0}%" }
                }
            }
            div { class: "st-keys",
                button { class: "st-key fx", class: if effects() == 0 { "none" }, "data-touch": "effects", aria_label: "{row.name}: effects", onclick: move |_| frame.open_fx(id), "FX" }
                button { class: "st-key m", "data-touch": "mute", aria_label: "Mute {row.name}", aria_pressed: "{muted}",
                    onclick: { let row = row.clone(); move |_| asked(asks_mute(&row, into.is_some())) },
                    i { "M" }
                }
                if chooses() {
                    button { class: "st-key", "data-touch": "buses", aria_label: "What the levels go into", onclick: move |_| shows.set(Some(Showing::Buses)), Icon { name: I::Buses, size: 20 } }
                } else if track_of(id).is_some() {
                    button { class: "st-key s", "data-touch": "solo", aria_label: "Solo {row.name}", aria_pressed: "{soloed}",
                        onclick: { let row = row.clone(); move |_| asked(asks_solo(&row)) },
                        i { "S" }
                    }
                }
            }
        }
    }
}
