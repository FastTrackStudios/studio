//! Places in the song: its sections and markers in order, and a marker left
//! where it's heard now, named or taken away.

use dioxus::prelude::*;
use marker::{MarkId, Marker, MarkerAction, Marks};
use progress_view_model::Song;
use project::ProjectAction;
use tempo_map::TempoMap;
use time::Seconds;

use crate::Touch;
use crate::frame::Frame;
use crate::icon::{I, Icon};
use crate::sheet::{Sheet, Showing};

/// A marker's colour, where it has none of its own.
const PLAIN: u32 = 0xf4_c352;

pub(crate) fn colour(mark: &Marker) -> String {
    format!("#{:06x}", mark.color.unwrap_or(PLAIN) & 0xff_ffff)
}

/// A marker at `seconds`, unnamed, its number after every other's.
pub fn left_at(marks: &Marks, seconds: f64) -> Marker {
    let markers = marks.markers().iter().map(|mark| mark.id.0);
    let regions = marks.regions().iter().map(|region| region.id.0);
    let id = markers.chain(regions).max().unwrap_or(0) + 1;
    Marker::new(MarkId(id), seconds, "")
}

/// Somewhere to go to.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    /// The song's section of this number.
    Section(usize),
    Mark(Marker),
}

/// The sections and markers in the song's order, a section before a marker
/// on the same spot.
pub fn spots(song: &Song, marks: &Marks) -> Vec<Spot> {
    let sections = song.sections.iter().enumerate();
    let mut all: Vec<(f64, Spot)> = sections.map(|(n, section)| (section.start, Spot::Section(n))).collect();
    all.extend(marks.markers().iter().map(|mark| (mark.at, Spot::Mark(mark.clone()))));
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, spot)| spot).collect()
}

/// `17.3`: the bar and beat at `seconds`.
fn at_bar(tempo: &TempoMap, seconds: f64) -> String {
    let at = tempo.bar_at(Seconds(seconds + 1e-3));
    format!("{}.{}", at.bar, at.beat)
}

/// A marker left where the song is now, and its name asked for.
fn leave(touch: Touch, frame: Frame) {
    let mut shows = frame.shows;
    let mark = left_at(&touch.project.peek().marks, frame.peek_at(touch));
    let id = mark.id;
    touch.run.call(ProjectAction::from(MarkerAction::AddMarker { marker: mark }).into());
    // Refused, or the line down: there's none to name.
    if touch.project.peek().marks.markers().iter().any(|mark| mark.id == id) {
        shows.set(Some(Showing::Marker(id)));
    }
}

/// The flag to press.
#[component]
pub(crate) fn Flag() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    rsx! {
        button { class: "st-flag", "data-touch": "marker", aria_label: "Leave a marker here", onclick: move |_| leave(touch, frame), Icon { name: I::Flag, size: 22 } }
    }
}

/// A marker among the sections: one press to go there, another to name it.
#[component]
pub(crate) fn MarkRow(mark: Marker) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let mut shows = frame.shows;
    let (id, at) = (mark.id, mark.at);
    rsx! {
        div { class: "st-markrow",
            button { class: "go", "data-touch-place": "{mark.name}", onclick: move |_| frame.seek(at),
                span { class: "flag", Icon { name: I::Flag, size: 18 } }
                span { class: "n", if mark.name.is_empty() { "Marker" } else { "{mark.name}" } }
                span { class: "b num", {at_bar(&touch.project.read().tempo, at)} }
            }
            button { class: "pen", "data-touch": "edit-marker", aria_label: "Name or remove this marker",
                onclick: move |_| shows.set(Some(Showing::Marker(id))),
                Icon { name: I::Pen, size: 18 }
            }
        }
    }
}

/// One marker: its name, or gone.
#[component]
pub(crate) fn MarkerSheet(id: MarkId) -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Frame>().shows;
    let mark = use_memo(move || {
        let project = touch.project.read();
        project.marks.markers().iter().find(|mark| mark.id == id).cloned()
    });
    let mut typed = use_signal(|| mark.peek().as_ref().map(|mark| mark.name.clone()).unwrap_or_default());
    // Taken away by somebody else, or undone: nothing to name.
    use_effect(move || {
        if mark.read().is_none() && matches!(*shows.peek(), Some(Showing::Marker(open)) if open == id) {
            shows.set(None);
        }
    });
    let Some(now) = mark() else { return rsx! {} };
    let mut done = move || {
        let name = typed.peek().trim().to_owned();
        if mark.peek().as_ref().is_some_and(|mark| mark.name != name) {
            touch.run.call(ProjectAction::from(MarkerAction::RenameMarker { id, name }).into());
        }
        shows.set(None);
    };
    let bar = at_bar(&touch.project.read().tempo, now.at);
    rsx! {
        Sheet { name: "Marker at {bar}", types: true, on_close: move |()| done(),
            div { class: "st-name",
                input { "data-touch": "marker-name", value: "{typed}", placeholder: "Name", autocomplete: "off", enterkeyhint: "done",
                    oninput: move |event| typed.set(event.value()),
                    onkeydown: move |event| {
                        // A field's keys are its own, never the window's shortcuts.
                        event.stop_propagation();
                        if event.key().to_string() == "Enter" {
                            done();
                        }
                    },
                }
                button { "data-touch": "remove-marker",
                    onclick: move |_| {
                        touch.run.call(ProjectAction::from(MarkerAction::RemoveMarker { id }).into());
                        shows.set(None);
                    },
                    "Remove"
                }
                button { class: "main", "data-touch": "marker-done", onclick: move |_| done(), "Done" }
            }
        }
    }
}
