//! Session under a thumb: its pages on a phone and a tablet, for playing a
//! set, mixing, moving through the arrangement and recording.
//!
//! The host fills a [`Touch`] (what is shown, and where an edit goes) and
//! draws [`TouchSession`] with the [`Page`] its foot has on. The rules are
//! plain functions beside each page: [`play`] (where the song is, what a
//! press of the transport does), [`mix`] (which strips show, what a drag
//! does to one), [`arrange`] and [`record`].

#![forbid(unsafe_code)]

pub mod arrange;
pub mod far;
pub mod icon;
pub mod mix;
pub mod play;
pub mod record;
pub mod undo;

use dioxus::prelude::*;
use mixer::{Levels, StripId};
use project::ProjectState;
use timeline_view_model::Edit;

pub use arrange::Shapes;
pub use far::Far;
use icon::{I, Icon};

const STYLE: &str = include_str!("../assets/touch.css");

/// The page the foot has on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Play,
    Mixer,
    Arrange,
    Record,
}

/// A song of the set, as the list of them says it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetSong {
    pub title: String,
    pub key: String,
}

/// What the pages show and where a press goes: the host's, shared down.
#[derive(Clone, Copy)]
pub struct Touch {
    pub project: ReadSignal<ProjectState>,
    /// Seconds along the song.
    pub playhead: ReadSignal<f64>,
    pub playing: ReadSignal<bool>,
    pub looping: ReadSignal<bool>,
    /// The meters, as last heard; empty where nothing sounds.
    pub levels: ReadSignal<Vec<(StripId, Levels)>>,
    /// The set's songs, and which is open.
    pub songs: ReadSignal<Vec<SetSong>>,
    pub song: ReadSignal<usize>,
    /// An edit, one step of undo.
    pub run: Callback<Edit>,
    /// A drag begins (true) or ends: its edits are one step.
    pub held: Callback<bool>,
    /// Another song of the set opened, playing on if it was.
    pub open: Callback<usize>,
    /// Undone (true) or done again.
    pub undo: Callback<bool>,
    /// Recording started or stopped; none where nothing records.
    pub record: Option<Callback<()>>,
    pub recording: ReadSignal<bool>,
    /// The song is played on another computer: how the line there is.
    pub far: ReadSignal<Option<Far>>,
    /// What the recordings look like; none where nobody can say.
    pub shapes: Option<Shapes>,
    /// The host's clock, milliseconds.
    pub now_ms: fn() -> f64,
}

/// The songs of the set are listed over the page.
#[derive(Clone, Copy)]
struct Choosing(Signal<bool>);

/// The page over [`Touch`] (in context), `width` logical px wide; at
/// `wide` (a tablet) in two panes where that helps. `extra` stands under
/// the set's songs: the host's own (what this device plays). `under` stands
/// under the song's name: what must be seen without looking for it.
#[component]
pub fn TouchSession(
    page: Page,
    width: f64,
    wide: bool,
    #[props(default)] extra: Option<Element>,
    #[props(default)] under: Option<Element>,
) -> Element {
    let mut choosing = use_signal(|| false);
    use_context_provider(|| Choosing(choosing));
    let down = far::use_gate();
    let place = play::use_place();
    use_context_provider(|| place);
    // Another page shows itself, not the songs.
    let mut was = use_signal(|| page);
    if *was.peek() != page {
        was.set(page);
        choosing.set(false);
    }
    rsx! {
        style { {STYLE} }
        div { class: "st", class: if wide { "wide" }, class: if down.cut() { "cut" }, "data-session-touch": "{page:?}",
            Head {}
            far::Cut { down }
            if choosing() {
                div { class: "st-scroll st-list", div { class: "st-sections", play::Songs {} }
                    if let Some(extra) = extra { div { class: "st-extra", {extra} } }
                }
            } else {
                if let Some(under) = under { div { class: "st-under", {under} } }
                match page {
                    Page::Play => rsx! { play::PlayPage { wide } },
                    Page::Mixer => rsx! { mix::MixerPage { width, wide } },
                    Page::Arrange => rsx! { arrange::ArrangePage { width } },
                    Page::Record => rsx! { record::RecordPage {} },
                }
            }
        }
    }
}

/// The song: which of the set, its key, tempo and meter where it is now.
/// Its name lists the set.
#[component]
fn Head() -> Element {
    let touch = use_context::<Touch>();
    let Choosing(mut choosing) = use_context();
    let facts = use_context::<play::Place>().facts;
    let songs = touch.songs.read();
    let n = (touch.song)();
    let title = songs.get(n).map(|song| song.title.clone()).unwrap_or_default();
    let of = songs.len();
    let far = touch.far.read();
    let play::Facts { key, tempo, meter } = facts();
    rsx! {
        div { class: "st-head",
            button { class: "title", "data-touch": "songs", aria_expanded: "{choosing}", onclick: move |_| choosing.toggle(),
                if let Some(far) = &*far { far::Mark { far: far.clone() } } else { span { class: "of num", "{n + 1}/{of}" } }
                span { class: "name", "{title}" }
            }
            if let Some(key) = key { span { class: "st-fact key", "data-touch-key": "", "{key}" } }
            span { class: "st-fact num", "data-touch-tempo": "", "{tempo}" }
            span { class: "st-fact num", "{meter}" }
        }
    }
}

/// What plays now, thin, over every page but Play: press it to stop or go.
#[component]
fn Strip() -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<play::Place>();
    let now = place.now.read();
    let through = place.through;
    let bar = place.bar;
    let playing = (touch.playing)();
    rsx! {
        div { class: "st-strip", style: "--c:{now.colour}",
            div { class: "fill", style: "transform:scaleX({through})" }
            span { class: "name", "{now.name}" }
            span { class: "num", "{bar}" }
            button { "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, onclick: move |_| play::toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 26 }
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
