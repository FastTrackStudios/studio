//! Play: the section now and how far through it, the song's sections and
//! markers to go to, and the song after. And the set's songs.

use dioxus::prelude::*;
use progress_view_model::{Song, current, place, seek_to_section, song};
pub(crate) use progress_view_model::{back, forward};
use project::ProjectState;
use tempo_map::TempoMap;
use time::Seconds;
use transport::TransportAction;

use crate::Touch;
use crate::frame::{Frame, Page};
use crate::icon::{I, Icon};
use crate::places::{Flag, MarkRow, Spot, spots};

/// A place this close under a bar line is on it.
pub(crate) const ON_THE_LINE: f64 = 1e-3;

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

/// To `seconds`; not while it records: the take would go on from there.
pub(crate) fn seek(touch: Touch, seconds: f64) {
    if !*touch.recording.peek() {
        touch.run.call(TransportAction::Seek { seconds }.into());
    }
}

/// To section `n`; the loop, if it's on, goes with it.
pub fn jump(touch: Touch, song: &Song, n: usize) {
    let Some(seconds) = seek_to_section(song, n) else { return };
    if *touch.looping.peek()
        && !*touch.recording.peek()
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
    seek(touch, seconds);
}

/// To `seconds`: the section that starts there, as a press on it.
pub(crate) fn step(touch: Touch, song: &Song, seconds: f64) {
    match song
        .sections
        .iter()
        .position(|section| (section.start - seconds).abs() < ON_THE_LINE)
    {
        Some(n) => jump(touch, song, n),
        None => seek(touch, seconds),
    }
}

#[component]
pub fn PlayPage(wide: bool) -> Element {
    rsx! {
        div { class: "st-play",
            div { class: "st-top",
                NowBlock {}
                FactsRow {}
            }
            if wide {
                div { class: "st-two",
                    div { class: "st-pane", div { class: "st-scroll", Places {} } }
                    div { class: "st-pane", div { class: "st-scroll", div { class: "st-sections", Songs {} } } }
                }
            } else {
                div { class: "st-scroll", Places {} NextSong {} }
            }
        }
    }
}

/// The set's songs over the whole page.
#[component]
pub(crate) fn SongsPage() -> Element {
    rsx! {
        div { class: "st-scroll st-list", div { class: "st-sections", Songs {} } }
    }
}

/// The song's key, tempo and meter where it is, and a marker to leave there.
#[component]
fn FactsRow() -> Element {
    let facts = use_context::<Place>().facts;
    let Facts { key, tempo, meter } = facts();
    rsx! {
        div { class: "st-facts",
            if let Some(key) = key { span { class: "key", "data-touch-key": "", "{key}" } }
            span { class: "num", "data-touch-tempo": "", "{tempo}" }
            span { class: "num", "{meter}" }
            Flag {}
        }
    }
}

/// On through the set, after the song's last section.
#[component]
fn NextSong() -> Element {
    let touch = use_context::<Touch>();
    let n = (touch.song)() + 1;
    let songs = touch.songs.read();
    let Some(next) = songs.get(n) else { return rsx! {} };
    rsx! {
        button { class: "st-next", "data-touch": "next-song", onclick: move |_| touch.open.call(n),
            span { class: "n", "{next.title}" }
            Icon { name: I::NextSong, size: 22 }
        }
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

/// The song's sections and markers, one press to go there.
#[component]
fn Places() -> Element {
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
    let class = |n: usize| match on() {
        Some(on) if on == n => "st-section on",
        _ if next() == Some(n) => "st-section next",
        Some(on) if n < on => "st-section past",
        _ => "st-section",
    };
    rsx! {
        div { class: "st-sections", "data-touch-sections": "{song.sections.len()}",
            for spot in spots(&song, &project.marks) {
                match spot {
                    Spot::Section(n) => {
                        let section = &song.sections[n];
                        rsx! {
                            button {
                                key: "s{n}",
                                class: class(n),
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
                    Spot::Mark(mark) => rsx! { MarkRow { key: "m{mark.id.0}", mark } },
                }
            }
        }
    }
}

/// The set's songs, one press to open.
#[component]
pub fn Songs() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let open = (touch.song)();
    rsx! {
        for (n, song) in touch.songs.read().iter().enumerate() {
            button {
                key: "{n}",
                class: "st-song",
                "data-touch-song": "{song.title}",
                "data-touch-song-open": "{n == open}",
                aria_current: if n == open { "true" } else { "false" },
                onclick: move |_| {
                    // Listed over another page: back to it.
                    if frame.page() == Page::Songs && frame.is_over() {
                        frame.out();
                    }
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
