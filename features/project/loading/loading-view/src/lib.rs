//! What opening a session is doing, on screen: the song's name, the stage,
//! the thing loading now, how many of how many, a bar that follows the
//! counts, each stage, and every problem found so far.
//!
//! One view, two places: [`LoadingView`] is the splash window's whole
//! content on desktop; [`LoadingOver`] lays the same over a window already
//! open, dimming it (a phone or a web page joining, a song opened inside a
//! running Studio). Both read a `loading::Progress`, wherever it came
//! from: the engine in this process, a feed of JSON lines, a socket.
//!
//! Plain Dioxus and CSS ([`STYLE`]), themed by the app's CSS variables
//! (`--surface`, `--ink`, `--accent`, `--font`… as Studio's `style.css`
//! sets them on `:root`); each has a fallback, so it draws the same alone.
//! What it says is worked out first, as plain values ([`Card::of`]).

use dioxus::prelude::*;
use loading::{Opening, Problem, ProblemKind, Progress, Stage, StageProgress, StageState};

/// The splash window's size, px: the card, every stage, room for a few problems.
pub const WINDOW: (f64, f64) = (560.0, 540.0);

/// The brief card's size over a window.
const BRIEF: (f64, f64) = (420.0, 112.0);

/// The card's size over a window while another computer opens the song:
/// there's a name and a line to say.
const ELSEWHERE: (f64, f64) = (560.0, 200.0);

/// The problems the splash has room for, the newest.
pub const PROBLEMS_SHOWN: usize = 4;

/// The view's stylesheet: every class under `.loading`, every colour, size
/// and font a CSS variable of the app's theme with its own fallback.
pub const STYLE: &str = include_str!("loading.css");

/// `bytes` as a person reads a size: `210 MB`, `1.4 GB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// What each thing a stage counts is called, one and many.
fn things(stage: Stage) -> (&'static str, &'static str) {
    match stage {
        Stage::Reading => ("file", "files"),
        Stage::Building => ("part", "parts"),
        Stage::Media => ("audio file", "audio files"),
        Stage::Effects => ("effect", "effects"),
        Stage::Instruments => ("instrument", "instruments"),
        Stage::Lighting => ("light show", "light shows"),
        Stage::Charts => ("chart", "charts"),
        Stage::Windows => ("window", "windows"),
    }
}

/// A stage's counts in words: `12 of 48 audio files · 210 MB`, `none` for
/// a stage skipped, or nothing for one with nothing counted.
pub fn counts(stage: &StageProgress) -> String {
    if stage.state == StageState::Skipped {
        return "none".to_owned();
    }
    let (one, many) = things(stage.stage);
    let mut said = match (stage.done, stage.total) {
        (0, 0) => String::new(),
        (done, 0) => format!("{done} {}", if done == 1 { one } else { many }),
        (done, total) => format!("{done} of {total} {}", if total == 1 { one } else { many }),
    };
    if stage.bytes > 0 {
        if !said.is_empty() {
            said.push_str(" · ");
        }
        said.push_str(&size(stage.bytes));
    }
    said
}

/// A problem's kind in words.
pub fn kind(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::Missing => "missing",
        ProblemKind::Unreadable => "unreadable",
        ProblemKind::Unavailable => "unavailable",
    }
}

/// A stage's row: its name, its counts, and where it is (its CSS class:
/// `waiting`, `working`, `done`, `skipped`).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub counts: String,
    pub state: &'static str,
}

/// Everything the card says, worked out from a load's progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub name: String,
    /// The stage in words, `Ready` once finished.
    pub stage: &'static str,
    /// The thing in hand now: a file, an effect on a track.
    pub item: String,
    /// The current stage's counts.
    pub counts: String,
    /// How far along, 0 to 100, never back; none when nobody here knows
    /// (another computer opens it): no bar and no stages then.
    pub percent: Option<u32>,
    pub rows: Vec<Row>,
    /// `2 problems: it loads without them`, none without any.
    pub problems: Option<String>,
    /// The newest problems, oldest first.
    pub newest: Vec<Problem>,
}

impl Card {
    /// The card for `progress`, with room for `room` problems.
    pub fn of(progress: &Progress, room: usize) -> Card {
        let stage = progress.stage(progress.current_stage());
        let count = progress.problem_count();
        let here = progress.opening.is_measured();
        Card {
            name: progress.name.clone(),
            stage: match stage.stage {
                _ if progress.finished() => "Ready",
                Stage::Reading if progress.opening == Opening::Waiting => "Waiting for the other Session to close",
                Stage::Reading if !here => "Opened by your other computer",
                stage => stage.label(),
            },
            item: progress.now.as_ref().map(|(_, item)| item.clone()).unwrap_or_default(),
            counts: counts(stage),
            percent: here.then(|| (progress.fraction() * 100.0).round() as u32),
            rows: progress
                .stages
                .iter()
                .filter(|_| here)
                .map(|stage| Row {
                    label: stage.stage.label(),
                    counts: counts(stage),
                    state: state(stage.state),
                })
                .collect(),
            problems: match count {
                0 => None,
                1 => Some("1 problem: it loads without it".to_owned()),
                n => Some(format!("{n} problems: it loads without them")),
            },
            newest: problems_shown(progress, room).iter().map(|(_, problem)| problem.clone()).collect(),
        }
    }
}

fn state(state: StageState) -> &'static str {
    match state {
        StageState::Waiting => "waiting",
        StageState::Working => "working",
        StageState::Done => "done",
        StageState::Skipped => "skipped",
    }
}

/// The problems shown under the stages: the newest `room` of them.
pub fn problems_shown(progress: &Progress, room: usize) -> &[(Stage, Problem)] {
    let from = progress.problems.len().saturating_sub(room);
    &progress.problems[from..]
}

/// The load `progress`, drawn: the card, each stage, the newest problems
/// (`problems` of them). `progress` none: nothing. `app` is the app
/// opening it; `brief` is its name and the bar alone.
#[component]
pub fn LoadingView(
    progress: Signal<Option<Progress>>,
    #[props(default = PROBLEMS_SHOWN)] problems: usize,
    #[props(default = "Studio")] app: &'static str,
    #[props(default)] brief: bool,
) -> Element {
    let read = progress.read();
    let Some(progress) = read.as_ref() else {
        return rsx! {};
    };
    let card = Card::of(progress, problems);
    if brief {
        return rsx! {
            style { {STYLE} }
            div { class: "loading brief", "data-loading": "{card.name}",
                div { class: "title", "{card.name}" }
                if let Some(percent) = card.percent { div { class: "bar", div { class: "fill", style: "width:{percent}%;" } } }
            }
        };
    }
    let mark: String = app.chars().take(1).collect();
    rsx! {
        style { {STYLE} }
        div { class: "loading", "data-loading": "{card.name}",
            div { class: "brand",
                span { class: "mark", "{mark}" }
                span { class: "name", "{app}" }
                span { class: "org", "FastTrackStudio" }
            }
            div { class: "opening", "Opening" }
            div { class: "title", "{card.name}" }
            div { class: "now",
                div { class: "stage", "{card.stage}" }
                div { class: "item", "{card.item}" }
            }
            if let Some(percent) = card.percent {
                div { class: "bar", div { class: "fill", style: "width:{percent}%;" } }
                div { class: "line",
                    span { "{card.counts}" }
                    span { class: "percent", "{percent}%" }
                }
            }
            if !card.rows.is_empty() {
                div { class: "stages",
                    for row in card.rows.iter() {
                        div { class: "row {row.state}",
                            span { class: "dot" }
                            span { class: "label", "{row.label}" }
                            span { class: "counts", "{row.counts}" }
                        }
                    }
                }
            }
            if let Some(problems) = &card.problems {
                div { class: "problems",
                    div { class: "heading", "{problems}" }
                    for problem in card.newest.iter() {
                        div { class: "problem",
                            div { class: "what",
                                span { class: "item", "{problem.item}" }
                                span { class: "kind", "{kind(problem.kind)}" }
                            }
                            div { class: "why", "{problem.why}" }
                        }
                    }
                }
            }
        }
    }
}

/// The load laid over a window already open: the window dimmed under it,
/// the card in the middle (the web's and a phone's splash, and a song
/// opened inside a running Studio). Nothing while `progress` is none.
/// `app` and `brief` as [`LoadingView`]'s.
#[component]
pub fn LoadingOver(
    progress: Signal<Option<Progress>>,
    #[props(default = "Studio")] app: &'static str,
    #[props(default)] brief: bool,
) -> Element {
    let (w, h) = match &*progress.read() {
        None => return rsx! {},
        Some(_) if brief => BRIEF,
        Some(progress) if progress.opening == Opening::Elsewhere && progress.problems.is_empty() => ELSEWHERE,
        Some(_) => WINDOW,
    };
    rsx! {
        div { class: "loading-over", "data-loading-over": "true",
            div { class: "card", style: "width:min({w}px, calc(100% - 32px)); height:min({h}px, calc(100% - 32px));",
                LoadingView { progress, app, brief }
            }
        }
    }
}

#[cfg(test)]
mod tests;
