//! Places in the song: a marker left where it's heard now, and the list of
//! sections and markers to go to, from any page.

use dioxus::prelude::*;
use marker::{MarkId, Marker, MarkerAction, Marks};
use progress_view_model::Song;
use project::ProjectAction;
use tempo_map::TempoMap;
use time::Seconds;
use transport::TransportAction;

use crate::icon::{I, Icon};
use crate::sheet::{Sheet, Showing, Shows};
use crate::{Touch, play};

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
fn leave(touch: Touch, mut shows: Shows) {
    let mark = left_at(&touch.project.peek().marks, *touch.playhead.peek());
    let id = mark.id;
    touch.run.call(ProjectAction::from(MarkerAction::AddMarker { marker: mark }).into());
    // Refused, or the line down: there's none to name.
    if touch.project.peek().marks.markers().iter().any(|mark| mark.id == id) {
        shows.0.set(Some(Showing::Marker(id)));
    }
}

/// The flag to press, on every page.
#[component]
pub(crate) fn Flag() -> Element {
    let touch = use_context::<Touch>();
    let shows = use_context::<Shows>();
    rsx! {
        button { "data-touch": "marker", aria_label: "Leave a marker here", onclick: move |_| leave(touch, shows), Icon { name: I::Flag, size: 26 } }
    }
}

/// The song's places, one press to go there.
#[component]
pub(crate) fn PlacesSheet() -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Shows>();
    let place = use_context::<play::Place>();
    let song = place.song.read();
    let on = place.now.read().section;
    let project = touch.project.read();
    rsx! {
        Sheet { name: "Places",
            div { class: "st-sections",
                for spot in spots(&song, &project.marks) {
                    match spot {
                        Spot::Section(n) => rsx! {
                            button {
                                key: "s{n}",
                                class: if on == Some(n) { "st-section on" } else { "st-section" },
                                style: "--c:{song.sections[n].colour}",
                                "data-touch-place": "{song.sections[n].name}",
                                onclick: move |_| {
                                    play::jump(touch, &place.song.peek(), n);
                                    shows.0.set(None);
                                },
                                span { class: "n", "{song.sections[n].name}" }
                                span { class: "b num", {at_bar(&project.tempo, song.sections[n].start)} }
                            }
                        },
                        Spot::Mark(mark) => rsx! {
                            div { key: "m{mark.id.0}", class: "st-markrow", style: "--c:{colour(&mark)}",
                                button { class: "go", "data-touch-place": "{mark.name}",
                                    onclick: move |_| {
                                        touch.run.call(TransportAction::Seek { seconds: mark.at }.into());
                                        shows.0.set(None);
                                    },
                                    span { class: "flag", Icon { name: I::Flag, size: 20 } }
                                    span { class: "n", if mark.name.is_empty() { "Marker" } else { "{mark.name}" } }
                                    span { class: "b num", {at_bar(&project.tempo, mark.at)} }
                                }
                                button { class: "pen", "data-touch": "edit-marker", aria_label: "Name or remove this marker",
                                    onclick: move |_| shows.0.set(Some(Showing::Marker(mark.id))),
                                    Icon { name: I::Pen, size: 20 }
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}

/// One marker: its name, or gone.
#[component]
pub(crate) fn MarkerSheet(id: MarkId) -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Shows>();
    let mark = use_memo(move || {
        let project = touch.project.read();
        project.marks.markers().iter().find(|mark| mark.id == id).cloned()
    });
    let mut typed = use_signal(|| mark.peek().as_ref().map(|mark| mark.name.clone()).unwrap_or_default());
    // Taken away by somebody else, or undone: nothing to name.
    let Some(now) = mark() else { return rsx! {} };
    let mut done = move || {
        let name = typed.peek().trim().to_owned();
        if mark.peek().as_ref().is_some_and(|mark| mark.name != name) {
            touch.run.call(ProjectAction::from(MarkerAction::RenameMarker { id, name }).into());
        }
        shows.0.set(None);
    };
    let bar = at_bar(&touch.project.read().tempo, now.at);
    rsx! {
        Sheet { name: "Marker at {bar}", on_close: move |()| done(),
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
                        shows.0.set(None);
                    },
                    "Remove"
                }
                button { class: "main", "data-touch": "marker-done", onclick: move |_| done(), "Done" }
            }
        }
    }
}
