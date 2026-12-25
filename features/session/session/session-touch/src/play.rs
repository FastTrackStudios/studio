//! Play: the section now, how far through it, the section after, the
//! song's sections to jump to, and the transport under the thumb.

use dioxus::prelude::*;
use progress_view_model::{Song, current, place, seek_to_section, song};
use project::ProjectState;
use tempo_map::TempoMap;
use time::Seconds;
use transport::TransportAction;

use crate::icon::{I, Icon};
use crate::{Choosing, Touch};

/// Within this of a section's start, Back goes to the one before.
const BACK_SECONDS: f64 = 1.5;
/// A place this close under a bar line is on it.
const ON_THE_LINE: f64 = 1e-3;

/// The song's facts where it is now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Facts {
    pub key: Option<String>,
    pub tempo: String,
    pub meter: String,
}

/// The section now: what the big words say. Changes with the section.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Now {
    pub section: Option<usize>,
    pub name: String,
    pub colour: String,
}

/// Where the song is, each part told only when it changes.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub song: Memo<Song>,
    pub now: Memo<Now>,
    /// Through the section, 0 to 1.
    pub through: Memo<f64>,
    /// `17.4`: the bar and its beat.
    pub bar: Memo<String>,
    /// The beat, and how many the bar has.
    pub beat: Memo<(i32, u32)>,
    pub left: Memo<i32>,
    pub clock: Memo<String>,
    pub facts: Memo<Facts>,
}

/// [`Place`] over the page's [`Touch`].
pub fn use_place() -> Place {
    let touch = use_context::<Touch>();
    let song = use_memo(move || song(&touch.project.read()));
    let at = touch.playhead;
    Place {
        song,
        now: use_memo(move || now(&song.read(), at())),
        through: use_memo(move || {
            // To a five-hundredth: finer than any screen's pixel here.
            (place(&song.read(), at()).through_section * 500.0).round() / 500.0
        }),
        bar: use_memo(move || bar(&touch.project.read().tempo, at())),
        beat: use_memo(move || {
            let tempo = &touch.project.read().tempo;
            (
                tempo.bar_at(Seconds(at() + ON_THE_LINE)).beat,
                tempo.signature_at(Seconds(at())).numerator,
            )
        }),
        left: use_memo(move || bars_left(&touch.project.read().tempo, &song.read(), at())),
        clock: use_memo(move || {
            let song = song.read();
            format!("{} / {}", minutes(at() - song.start), minutes(song.length()))
        }),
        facts: use_memo(move || facts(&touch.project.read(), at())),
    }
}

/// The section at `seconds`; between two, the song without one.
pub fn now(song: &Song, seconds: f64) -> Now {
    let section = current(song, seconds);
    match section.and_then(|n| song.sections.get(n)) {
        Some(on) => Now {
            section,
            name: on.name.clone(),
            colour: on.colour.clone(),
        },
        None => Now {
            section: None,
            name: "–".to_owned(),
            colour: "#4b5563".to_owned(),
        },
    }
}

fn bar(tempo: &TempoMap, seconds: f64) -> String {
    let at = tempo.bar_at(Seconds(seconds + ON_THE_LINE));
    format!("{}.{}", at.bar, at.beat)
}

/// Bars from the one playing to the section's end, this one counted.
pub fn bars_left(tempo: &TempoMap, song: &Song, seconds: f64) -> i32 {
    current(song, seconds)
        .and_then(|n| song.sections.get(n))
        .map_or(0, |on| bars_between(tempo, seconds, on.end))
}

/// The bars `from` to `to` touch.
pub fn bars_between(tempo: &TempoMap, from: f64, to: f64) -> i32 {
    let bar = |at: f64| tempo.bar_at(Seconds(at)).bar;
    (bar(to - ON_THE_LINE) - bar(from + ON_THE_LINE) + 1).max(0)
}

/// `1:12`.
pub fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

pub fn facts(project: &ProjectState, seconds: f64) -> Facts {
    let at = Seconds(seconds + ON_THE_LINE);
    let meter = project.tempo.signature_at(at);
    let bpm = project.tempo.tempo_at(at);
    Facts {
        key: project.key.key_at(seconds + ON_THE_LINE).or_else(|| project.key.key()).map(|key| {
            let root = key.root_name().replace('b', "♭").replace('#', "♯");
            if key.minor { format!("{root}m") } else { root }
        }),
        tempo: if (bpm - bpm.round()).abs() < 0.05 {
            format!("{bpm:.0}")
        } else {
            format!("{bpm:.1}")
        },
        meter: format!("{}/{}", meter.numerator, meter.denominator),
    }
}

/// Where Back goes: this section's start, or, just after it, the one before's.
pub fn back(song: &Song, seconds: f64) -> f64 {
    let starts = song.sections.iter().map(|section| section.start);
    starts.filter(|start| *start < seconds - BACK_SECONDS).fold(song.start, f64::max)
}

/// Where Forward goes: the next section's start, if there is one.
pub fn forward(song: &Song, seconds: f64) -> Option<f64> {
    song.sections
        .iter()
        .map(|section| section.start)
        .find(|start| *start > seconds + ON_THE_LINE)
}

/// What the loop button asks: this section (the song, between two) round
/// and round, or no more.
pub fn loop_press(song: &Song, seconds: f64, looping: bool) -> Vec<TransportAction> {
    if looping {
        return vec![TransportAction::SetLooping { on: false }];
    }
    let (start, end) = current(song, seconds)
        .and_then(|n| song.sections.get(n))
        .map_or((song.start, song.end), |on| (on.start, on.end));
    vec![
        TransportAction::SetLoopRange { start, end },
        TransportAction::SetLooping { on: true },
    ]
}

/// Play, or stop where it is.
pub fn toggle(touch: Touch) {
    let action = if *touch.playing.peek() {
        TransportAction::Stop
    } else {
        TransportAction::Play
    };
    touch.run.call(action.into());
}

/// To section `n`; the loop, if it's on, goes with it.
pub fn jump(touch: Touch, song: &Song, n: usize) {
    let Some(seconds) = seek_to_section(song, n) else { return };
    if *touch.looping.peek()
        && let Some(section) = song.sections.get(n)
    {
        touch.run.call(
            TransportAction::SetLoopRange {
                start: section.start,
                end: section.end,
            }
            .into(),
        );
    }
    touch.run.call(TransportAction::Seek { seconds }.into());
}

/// Back or Forward to `seconds`: the section that starts there, as a press
/// on it.
fn step(touch: Touch, song: &Song, seconds: f64) {
    match song.sections.iter().position(|section| section.start == seconds) {
        Some(n) => jump(touch, song, n),
        None => touch.run.call(TransportAction::Seek { seconds }.into()),
    }
}

#[component]
pub fn PlayPage(wide: bool) -> Element {
    rsx! {
        NowBlock {}
        if wide {
            div { class: "st-two", style: "margin-top:12px",
                div { class: "st-pane", div { class: "st-scroll", Sections {} } }
                div { class: "st-pane", div { class: "st-scroll", div { class: "st-sections", Songs {} } } }
            }
        } else {
            div { class: "st-scroll", Sections {} }
        }
        Transport {}
    }
}

#[component]
fn NowBlock() -> Element {
    let place = use_context::<Place>();
    let now = place.now.read();
    let (through, bar, clock) = (place.through, place.bar, place.clock);
    let (beat, beats) = (place.beat)();
    let left = (place.left)();
    let words = if left == 1 { "bar" } else { "bars" };
    rsx! {
        div { class: "st-now", style: "--c:{now.colour}", "data-touch-now": "{now.name}",
            div { class: "fill", style: "transform:scaleX({through})" }
            div { class: "in",
                div { class: "row",
                    span { class: "name", "{now.name}" }
                    if left > 0 { span { class: "left num", "{left} {words}" } }
                }
                div { class: "row", style: "align-items:flex-end",
                    span { class: "st-bar num", "data-touch-bar": "", "{bar}" }
                    span { style: "display:flex; flex-direction:column; align-items:flex-end; gap:8px",
                        span { class: "st-beats",
                            for n in 1..=beats.min(12) {
                                i { key: "{n}", class: if i64::from(n) <= i64::from(beat) { "on" } else { "" } }
                            }
                        }
                        span { class: "clock num", "{clock}" }
                    }
                }
            }
        }
    }
}

#[component]
fn Sections() -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<Place>();
    let mut rows = use_signal(std::collections::BTreeMap::<usize, std::rc::Rc<MountedData>>::new);
    let on = use_memo(move || place.now.read().section);
    // The section now, kept in the middle of the list.
    use_effect(move || {
        let Some(row) = on().and_then(|on| rows.peek().get(&on).cloned()) else {
            return;
        };
        spawn(async move {
            let middle = ScrollToOptions {
                behavior: ScrollBehavior::Smooth,
                vertical: ScrollLogicalPosition::Center,
                horizontal: ScrollLogicalPosition::Nearest,
            };
            let _ = row.scroll_to_with_options(middle).await;
        });
    });
    let next = use_memo(move || {
        let song = place.song.read();
        let after = on().map_or_else(|| (touch.playhead)(), |on| song.sections[on].start);
        song.sections.iter().position(|section| section.start > after + ON_THE_LINE)
    });
    let song = place.song.read();
    let project = touch.project.read();
    let looping = (touch.looping)();
    rsx! {
        div { class: "st-sections", "data-touch-sections": "{song.sections.len()}",
            for (n, section) in song.sections.iter().enumerate() {
                button {
                    key: "{n}",
                    class: if on() == Some(n) { "st-section on" } else if next() == Some(n) { "st-section next" } else if on().is_some_and(|on| n < on) { "st-section past" } else { "st-section" },
                    style: "--c:{section.colour}",
                    "data-touch-section": "{section.name}",
                    aria_current: if on() == Some(n) { "true" } else { "false" },
                    onmounted: move |row| { rows.write().insert(n, row.data()); },
                    onclick: move |_| jump(touch, &place.song.peek(), n),
                    span { class: "n", "{section.name}" }
                    if looping && on() == Some(n) { Icon { name: I::Loop, size: 20 } }
                    span { class: "b num", {bars_between(&project.tempo, section.start, section.end).to_string()} }
                }
            }
        }
    }
}

/// The set's songs, one press to open.
#[component]
pub fn Songs() -> Element {
    let touch = use_context::<Touch>();
    let Choosing(mut choosing) = use_context();
    let open = (touch.song)();
    rsx! {
        for (n, song) in touch.songs.read().iter().enumerate() {
            button {
                key: "{n}",
                class: "st-song",
                "data-touch-song": "{song.title}",
                aria_current: if n == open { "true" } else { "false" },
                onclick: move |_| {
                    choosing.set(false);
                    if n != open {
                        touch.open.call(n);
                    }
                },
                span { class: "i num", "{n + 1}" }
                span { class: "n", "{song.title}" }
                span { class: "k", "{song.key}" }
            }
        }
    }
}

#[component]
fn Transport() -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<Place>();
    let playing = (touch.playing)();
    let looping = (touch.looping)();
    let last = (touch.song)() + 1 >= touch.songs.read().len();
    rsx! {
        div { class: "st-transport",
            button { "data-touch": "loop", aria_label: "Loop this section", aria_pressed: "{looping}",
                onclick: move |_| {
                    for action in loop_press(&place.song.peek(), *touch.playhead.peek(), looping) {
                        touch.run.call(action.into());
                    }
                },
                Icon { name: I::Loop, size: 26 }
            }
            button { "data-touch": "back", aria_label: "The section before",
                onclick: move |_| {
                    let seconds = back(&place.song.peek(), *touch.playhead.peek());
                    step(touch, &place.song.peek(), seconds);
                },
                Icon { name: I::Back, size: 26 }
            }
            button { class: "play", "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, aria_pressed: "{playing}", onclick: move |_| toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 34 }
            }
            button { "data-touch": "forward", aria_label: "The section after",
                onclick: move |_| {
                    if let Some(seconds) = forward(&place.song.peek(), *touch.playhead.peek()) {
                        step(touch, &place.song.peek(), seconds);
                    }
                },
                Icon { name: I::Forward, size: 26 }
            }
            button { "data-touch": "next-song", aria_label: "The song after", disabled: last,
                onclick: move |_| touch.open.call(*touch.song.peek() + 1),
                Icon { name: I::NextSong, size: 26 }
            }
        }
    }
}
