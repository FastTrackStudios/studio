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
pub mod effect;
pub mod face;
pub mod far;
mod heard;
pub mod icon;
pub mod live;
pub mod mix;
pub mod places;
pub mod play;
pub mod record;
mod sheet;
mod slide;
pub mod strip;
pub mod undo;

use dioxus::prelude::*;
use mixer::{Levels, StripId};
use project::ProjectState;
use timeline_view_model::Edit;

pub use arrange::Shapes;
pub use effect::Effects;
pub use far::{Closed, Far};
pub use heard::Heard;
use icon::{I, Icon};
pub use live::{Feeds, Live};
use sheet::{Sheets, Showing, Shows};
use strip::{Inside, Within};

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
    /// Its reference heard, or its tracks; none where that isn't chosen.
    pub heard: Option<Heard>,
    /// The song that computer closed, opened there again.
    pub again: Callback<()>,
    /// What the recordings look like; none where nobody can say.
    pub shapes: Option<Shapes>,
    /// What the effects are.
    pub effects: Effects,
    /// What an effect shows of itself while it plays; none where nobody can say.
    pub live: Option<Live>,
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
    let mut shows = use_signal(|| None);
    use_context_provider(|| Shows(shows));
    let bus = use_signal(|| None);
    use_context_provider(|| mix::Into(bus));
    let mut within = use_signal(|| None);
    use_context_provider(|| Within(within));
    let kept = arrange::use_kept();
    use_context_provider(|| kept);
    let down = far::use_gate();
    let by_reference = heard::here(&use_context::<Touch>()).is_some_and(|heard| (heard.by_reference)());
    let place = play::use_place();
    use_context_provider(|| place);
    // Another page shows itself, not the songs.
    let mut was = use_signal(|| page);
    if *was.peek() != page {
        was.set(page);
        choosing.set(false);
        shows.set(None);
        within.set(None);
    }
    rsx! {
        style { {STYLE} }
        div { class: "st", class: if wide { "wide" }, class: if down.cut() { "cut" }, class: if by_reference { "by-reference" }, class: if matches!(page, Page::Mixer | Page::Arrange) { "barred" }, "data-session-touch": "{page:?}",
            Head {}
            far::Cut { down }
            if choosing() {
                div { class: "st-scroll st-list", div { class: "st-sections", play::Songs {} }
                    if let Some(extra) = extra { div { class: "st-extra", {extra} } }
                }
            } else {
                // The line down says so itself.
                if let Some(under) = under.filter(|_| !down.cut()) { div { class: "st-under", {under} } }
                match page {
                    Page::Play => rsx! { play::PlayPage { wide } },
                    Page::Mixer => match within() {
                        None => rsx! { mix::MixerPage { width, wide } },
                        Some(Inside::Strip(id)) => rsx! { strip::StripPage { key: "{id:?}", id, width } },
                        Some(Inside::Effect(strip, id)) => rsx! { effect::EffectPage { key: "{id.0}", strip, id, width } },
                    },
                    Page::Arrange => rsx! { arrange::ArrangePage { width } },
                    Page::Record => rsx! { record::RecordPage {} },
                }
            }
            Sheets {}
        }
    }
}

/// Effect `effect` of `strip` by itself, `width` logical px wide, for a host
/// whose mixer is another page: its name leads to all of the strip. Over
/// [`Touch`], and gone (`on_close`) when it's closed or its strip is taken away.
#[component]
pub fn EffectWindow(strip: StripId, effect: effect_chains::BlockId, width: f64, on_close: Callback<()>) -> Element {
    let within = use_signal(|| Some(Inside::Effect(strip, effect)));
    use_context_provider(|| Within(within));
    use_effect(move || {
        if within().is_none() {
            on_close.call(());
        }
    });
    rsx! {
        style { {STYLE} }
        div { class: "st alone", "data-effect-window": "",
            match within() {
                Some(Inside::Effect(strip, id)) => rsx! { effect::EffectPage { key: "{id.0}", strip, id, width } },
                Some(Inside::Strip(id)) => rsx! { strip::StripPage { key: "{id:?}", id, width } },
                None => rsx! {},
            }
            button { class: "shut", "data-touch": "shut", aria_label: "Close", onclick: move |_| on_close.call(()), Icon { name: I::Close, size: 22 } }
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
                if let Some(far) = &*far { far::Mark { far: far.clone() } } else if of > 1 { span { class: "of num", "{n + 1}/{of}" } }
                span { class: "name", "{title}" }
                // What's behind it: the set's songs, and the line.
                if of > 1 || far.is_some() { Icon { name: I::Down, size: 18 } }
            }
            if let Some(heard) = heard::here(&touch) { heard::Switch { heard } }
            if let Some(key) = key { span { class: "st-fact key", "data-touch-key": "", "{key}" } }
            span { class: "st-fact num", "data-touch-tempo": "", "{tempo}" }
            span { class: "st-fact num", "{meter}" }
        }
    }
}

/// What plays now, over the foot of every page without a transport of its
/// own: undo, the section (press it for the song's places), a marker, and
/// play, all under the thumb. An [`EffectWindow`]'s host has its own.
#[component]
fn NowBar() -> Element {
    let touch = use_context::<Touch>();
    if try_use_context::<play::Place>().is_none() {
        return rsx! {};
    }
    let playing = (touch.playing)();
    rsx! {
        div { class: "st-nowbar",
            button { "data-touch": "undo", aria_label: "Undo", onclick: move |_| touch.undo.call(true), Icon { name: I::Undo, size: 24 } }
            Here {}
            places::Flag {}
            button { class: "play", "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, onclick: move |_| play::toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 28 }
            }
        }
    }
}

/// The section now, filling as it goes, and the bar. Pressed, it lists the
/// song's places.
#[component]
fn Here() -> Element {
    let place = use_context::<play::Place>();
    let Shows(mut shows) = use_context();
    let now = place.now.read();
    let (through, bar) = (place.through, place.bar);
    rsx! {
        button { class: "st-here", "data-touch": "places", aria_label: "Go to a place in the song", style: "--c:{now.colour}", onclick: move |_| shows.set(Some(Showing::Places)),
            span { class: "fill", style: "transform:scaleX({through})" }
            span { class: "name", "{now.name}" }
            span { class: "num", "{bar}" }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
