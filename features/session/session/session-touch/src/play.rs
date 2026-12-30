//! Play: the section now and what comes after it, the mix's wave gliding by,
//! the song's sections and markers to go to, and the song after. And the
//! set's songs.

use dioxus::prelude::*;
use mix_wave::MixWave;
use progress_view_model::{Song, current, seek_to_section, song};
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

/// The section now. Changes with the section.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Now {
    pub section: Option<usize>,
    pub name: String,
}

/// Where the song is, each part told only when it changes.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub song: Memo<Song>,
    pub now: Memo<Now>,
    /// What comes, and in how many bars.
    pub next: Memo<String>,
    pub facts: Memo<Facts>,
}

/// [`Place`] over the page's [`Touch`], as `frame` shows it.
pub fn use_place(frame: Frame) -> Place {
    let touch = use_context::<Touch>();
    let song = use_memo(move || song(&touch.project.read()));
    let at = move || frame.at(touch);
    Place {
        song,
        now: use_memo(move || now(&song.read(), at())),
        next: use_memo(move || comes(&touch.project.read().tempo, &song.read(), at())),
        facts: use_memo(move || facts(&touch.project.read(), at())),
    }
}

/// The section at `seconds`; between two, the song without one.
pub fn now(song: &Song, seconds: f64) -> Now {
    let section = current(song, seconds);
    let on = section.and_then(|n| song.sections.get(n));
    Now {
        section,
        name: on.map_or_else(|| "–".to_owned(), |on| on.name.clone()),
    }
}

/// `Chorus 2 in 10 bars`, or how far the song's end is; the bar playing is
/// counted.
pub fn comes(tempo: &TempoMap, song: &Song, seconds: f64) -> String {
    let next = song.sections.iter().find(|section| section.start > seconds + ON_THE_LINE);
    let bars = bars_between(tempo, seconds, next.map_or(song.end, |next| next.start));
    let what = next.map_or("Ends", |next| &next.name);
    let bars = format!("{bars} {}", if bars == 1 { "bar" } else { "bars" });
    format!("{what} in {bars}")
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
pub fn PlayPage(width: f64, wide: bool) -> Element {
    rsx! {
        div { class: "st-play",
            div { class: "st-top",
                NowBlock {}
                Wave { width }
            }
            if wide {
                div { class: "st-two",
                    div { class: "st-pane", div { class: "st-scroll", Places {} NextSong {} } }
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

/// The section now, what comes after it, and a marker to leave here.
#[component]
fn NowBlock() -> Element {
    let place = use_context::<Place>();
    let now = place.now.read();
    rsx! {
        div { class: "st-now", "data-touch-now": "{now.name}",
            b { "{now.name}" }
            span { class: "num", "data-touch-next": "", {(place.next)()} }
            Flag {}
        }
    }
}

/// The wave's height, px.
const WAVE: f64 = 132.0;
/// Px a second on the wave: two bars or so to a finger's width.
const SCALE: f64 = 8.5;

/// The mix's wave and under it the time
/// and what key, tempo and meter are here.
#[component]
fn Wave(width: f64) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<Place>();
    // As wide as it's drawn: beside the sections on a phone on its side.
    let mut drawn = use_signal(|| None::<f64>);
    let Facts { key, tempo, meter } = (place.facts)();
    rsx! {
        div { class: "st-wave",
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size()
                    && size.width > 1.0
                    && *drawn.peek() != Some(size.width)
                {
                    drawn.set(Some(size.width));
                }
            },
            MixWave { project: touch.project, playhead: touch.playhead, finger: frame.scrub, shapes: touch.shapes, width: drawn().unwrap_or(width), height: WAVE, top: 0.0, scale: SCALE,
                on_go: move |seconds| frame.seek(seconds),
            }
            div { class: "st-facts num",
                if let Some(key) = key { span { "data-touch-key": "", "{key}" } }
                span { "data-touch-tempo": "", "{tempo}" }
                span { "{meter}" }
            }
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

/// The song's sections and markers, one press to go there.
#[component]
fn Places() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<Place>();
    let mut rows = use_signal(std::collections::BTreeMap::<usize, std::rc::Rc<MountedData>>::new);
    let on = use_memo(move || place.now.read().section);
    // The section now, kept under the one before it.
    use_effect(move || {
        let row = |n: usize| rows.peek().get(&n).cloned();
        let Some(row) = on().and_then(|on| row(on.saturating_sub(1))) else {
            return;
        };
        spawn(async move {
            let first = ScrollToOptions {
                behavior: ScrollBehavior::Smooth,
                vertical: ScrollLogicalPosition::Start,
                horizontal: ScrollLogicalPosition::Nearest,
            };
            let _ = row.scroll_to_with_options(first).await;
        });
    });
    let song = place.song.read();
    let project = touch.project.read();
    let looping = (touch.looping)();
    rsx! {
        div { class: "st-sections", "data-touch-sections": "{song.sections.len()}",
            for spot in spots(&song, &project.marks) {
                match spot {
                    Spot::Section(n) => {
                        let section = &song.sections[n];
                        rsx! {
                            button {
                                key: "s{n}",
                                class: "st-section",
                                "data-touch-section": "{section.name}",
                                aria_current: if on() == Some(n) { "true" } else { "false" },
                                onmounted: move |row| { rows.write().insert(n, row.data()); },
                                onclick: move |_| {
                                    let start = place.song.peek().sections.get(n).map(|section| section.start);
                                    if let Some(start) = start {
                                        frame.seek(start);
                                    }
                                },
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
                span { class: "b", "{song.key}" }
            }
        }
    }
}

/// The top bar already names the song. Keep its cover and the current cue
/// together, leaving the stage's larger countdown to Live.
#[component]
pub(crate) fn Listening() -> Element {
    let touch = use_context::<Touch>();
    let song = touch.open_song();
    let place = use_context::<Place>();
    let now = place.now.read();
    let Facts { key, tempo, meter } = (place.facts)();
    rsx! {
        style { {launcher_view::COVER_STYLE} }
        div { class: "st-listen", "data-touch-now": "{now.name}",
            launcher_view::Cover { title: song.title, hue: song.hue, size: 68 }
            div { class: "st-cue",
                b { "{now.name}" }
                span { "data-touch-next": "", {(place.next)()} }
                div { class: "num",
                    if let Some(key) = key { span { "data-touch-key": "", "{key}" } }
                    span { "data-touch-tempo": "", "{tempo}" }
                    span { "{meter}" }
                }
            }
            Flag {}
        }
    }
}

/// Markers and the next song follow the conversation in the same scroll.
#[component]
pub(crate) fn After() -> Element {
    let touch = use_context::<Touch>();
    let place = use_context::<Place>();
    let project = touch.project.read();
    rsx! {
        for spot in spots(&place.song.read(), &project.marks) {
            if let Spot::Mark(mark) = spot {
                MarkRow { key: "m{mark.id.0}", mark }
            }
        }
        NextSong {}
    }
}
