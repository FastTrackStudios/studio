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
//! Drawn from the look's Frame pages (`loading.splash`, `loading.stage`,
//! `loading.problem`; FTS's in `features/ui/themes/fts`): this crate only
//! works out what each binds.

use dioxus::prelude::*;
use loading::{Problem, ProblemKind, Progress, Stage, StageProgress, StageState};
use theme::pages::Values;
use theme_widget::Page;

/// The splash card's page and its height, px.
pub const SPLASH: &str = "loading.splash";
pub const SPLASH_HEIGHT: f64 = 232.0;
/// A stage's row and its height.
pub const STAGE: &str = "loading.stage";
pub const STAGE_HEIGHT: f64 = 24.0;
/// A problem's row and its height.
pub const PROBLEM: &str = "loading.problem";
pub const PROBLEM_HEIGHT: f64 = 34.0;
/// The splash window's size, px: the card, every stage, and room for a few problems.
pub const WINDOW: (f64, f64) = (560.0, SPLASH_HEIGHT + 8.0 * STAGE_HEIGHT + 16.0 + 4.0 * PROBLEM_HEIGHT + 16.0);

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

/// A stage's counts in words: `12 of 48 audio files · 210 MB`, or
/// nothing for a stage with nothing counted.
pub fn counts(stage: &StageProgress) -> String {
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

/// What the splash card binds for `progress`.
pub fn splash_values(progress: &Progress) -> Values {
    let stage = progress.stage(progress.current_stage());
    let item = progress.now.as_ref().map_or("", |(_, item)| item.as_str());
    let problems = progress.problem_count();
    let label = if progress.finished() { "Ready" } else { stage.stage.label() };
    Values::new()
        .text("load.name", &progress.name)
        .text("load.stage", label)
        .text("load.item", item)
        .text("load.counts", &counts(stage))
        .text("load.percent", &format!("{:.0}%", progress.fraction() * 100.0))
        .num("load.progress", f64::from(progress.fraction()))
        .text(
            "load.problems",
            &match problems {
                1 => "1 problem: it loads without it".to_owned(),
                n => format!("{n} problems: it loads without them"),
            },
        )
        .flag("load.has_problems", problems > 0)
}

/// What a stage's row binds.
pub fn stage_values(stage: &StageProgress) -> Values {
    let skipped = stage.state == StageState::Skipped;
    Values::new()
        .text("stage.label", stage.stage.label())
        .text("stage.counts", &if skipped { "none".to_owned() } else { counts(stage) })
        .flag("stage.done", stage.state.over())
        .flag("stage.working", stage.state == StageState::Working)
}

/// What a problem's row binds.
pub fn problem_values(problem: &Problem) -> Values {
    Values::new()
        .text("problem.item", &problem.item)
        .text("problem.kind", kind(problem.kind))
        .text("problem.why", &problem.why)
}

/// The problems shown under the stages: the newest `room` of them.
pub fn problems_shown(progress: &Progress, room: usize) -> &[(Stage, Problem)] {
    let from = progress.problems.len().saturating_sub(room);
    &progress.problems[from..]
}

/// The load `progress`, drawn: the card, each stage, the newest problems
/// (as many as `problems` rows). `progress` none: nothing.
#[component]
pub fn LoadingView(progress: Signal<Option<Progress>>, #[props(default = 4)] problems: usize) -> Element {
    let look = theme::current::use_look();
    let ink = theme::pages::paint_of(look.chrome.text);
    let read = progress.read();
    let Some(progress) = read.as_ref() else {
        return rsx! {};
    };
    let row = |role: &str, height: f64, values: Values| {
        rsx! {
            div { style: "position:relative; flex:none; width:100%; height:{height}px;",
                Page { pages: look.pages.clone(), role: role.to_owned(), values, ink, style: "position:absolute; inset:0;" }
            }
        }
    };
    let shown = problems_shown(progress, problems);
    rsx! {
        div { "data-loading": "{progress.name}", style: "display:flex; flex-direction:column; width:100%; height:100%; background:{look.chrome.surface_deep.css()}; overflow:hidden;",
            {row(SPLASH, SPLASH_HEIGHT, splash_values(progress))}
            for stage in progress.stages.iter() {
                {row(STAGE, STAGE_HEIGHT, stage_values(stage))}
            }
            div { style: "flex:none; height:16px;" }
            for (_, problem) in shown.iter() {
                {row(PROBLEM, PROBLEM_HEIGHT, problem_values(problem))}
            }
        }
    }
}

/// The load laid over a window already open: the window dimmed under it,
/// the card in the middle (the web's and a phone's splash, and a song
/// opened inside a running Studio). Nothing while `progress` is none.
#[component]
pub fn LoadingOver(progress: Signal<Option<Progress>>) -> Element {
    if progress.read().is_none() {
        return rsx! {};
    }
    let (w, h) = WINDOW;
    rsx! {
        div { "data-loading-over": "true", style: "position:absolute; inset:0; z-index:1000; display:flex; align-items:center; justify-content:center; background:rgba(0,0,0,0.55);",
            div { style: "position:relative; width:min({w}px, calc(100% - 32px)); height:min({h}px, calc(100% - 32px)); border-radius:10px; overflow:hidden; box-shadow:0 12px 40px rgba(0,0,0,0.5);",
                LoadingView { progress }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use loading::{Opening, Report};

    use super::*;

    fn loaded() -> Progress {
        let reports = [
            Report::StageDone { stage: Stage::Reading },
            Report::StageDone { stage: Stage::Building },
            Report::Stage {
                stage: Stage::Media,
                total: 48,
            },
            Report::Item {
                stage: Stage::Media,
                name: "Kick In.wav".into(),
                bytes: 210_000_000,
            },
            Report::Problem {
                stage: Stage::Media,
                problem: Problem {
                    item: "Gone.wav".into(),
                    kind: ProblemKind::Missing,
                    why: "there's no file at Media/Gone.wav".into(),
                },
            },
            Report::Stage {
                stage: Stage::Lighting,
                total: 0,
            },
        ];
        reports
            .iter()
            .fold(Progress::began("Unbreakable", Opening::Session, 0.0), |progress, report| {
                progress.apply(report, 1.0).unwrap()
            })
    }

    fn drawn(role: &str, size: (f64, f64), values: &Values) -> String {
        theme::pages::Pages::fts()
            .draw(role, size, values, "k", theme::Color::rgb(255, 255, 255), &mut |_, _| {})
            .expect("FTS draws it")
            .svg
    }

    #[test]
    fn sizes_and_counts_read_as_a_person_says_them() {
        assert_eq!(
            (size(0), size(999), size(1_500), size(210_000_000), size(1_400_000_000)),
            ("0 B".into(), "999 B".into(), "1.5 KB".into(), "210 MB".into(), "1.4 GB".into())
        );
        let progress = loaded();
        assert_eq!(counts(progress.stage(Stage::Media)), "1 of 48 audio files · 210 MB");
        assert_eq!(counts(progress.stage(Stage::Effects)), "");
        assert_eq!(
            stage_values(progress.stage(Stage::Lighting)).static_key(),
            stage_values(&StageProgress {
                stage: Stage::Lighting,
                state: StageState::Skipped,
                done: 0,
                total: 0,
                bytes: 0
            })
            .static_key()
        );
    }

    #[test]
    fn the_card_says_the_song_the_stage_the_file_and_its_problems() {
        let svg = drawn(SPLASH, (560.0, SPLASH_HEIGHT), &splash_values(&loaded()));
        for said in ["Unbreakable", "Loading audio", "Kick In.wav", "1 of 48 audio files", "1 problem"] {
            assert!(svg.contains(said), "{said} in the card");
        }
    }

    #[test]
    fn the_card_has_no_problem_line_until_there_is_one() {
        let progress = Progress::began("Song", Opening::Session, 0.0);
        assert!(!splash_values(&progress).flag_of("load.has_problems"));
        assert!(splash_values(&loaded()).flag_of("load.has_problems"));
    }

    #[test]
    fn each_stage_and_problem_has_its_row() {
        let progress = loaded();
        let media = drawn(STAGE, (560.0, STAGE_HEIGHT), &stage_values(progress.stage(Stage::Media)));
        assert!(media.contains("Loading audio") && media.contains("1 of 48"), "{media}");
        let skipped = drawn(STAGE, (560.0, STAGE_HEIGHT), &stage_values(progress.stage(Stage::Lighting)));
        assert!(skipped.contains("none"), "a stage with nothing to do says so");
        let problem = drawn(PROBLEM, (560.0, PROBLEM_HEIGHT), &problem_values(&progress.problems[0].1));
        assert!(problem.contains("Gone.wav") && problem.contains("missing"), "{problem}");
    }

    #[test]
    fn the_newest_problems_are_the_ones_shown() {
        let mut progress = loaded();
        for n in 0..6 {
            let problem = Problem {
                item: format!("{n}.wav"),
                kind: ProblemKind::Missing,
                why: String::new(),
            };
            progress = progress
                .apply(
                    &Report::Problem {
                        stage: Stage::Media,
                        problem,
                    },
                    2.0,
                )
                .unwrap();
        }
        let shown: Vec<&str> = problems_shown(&progress, 4)
            .iter()
            .map(|(_, problem)| problem.item.as_str())
            .collect();
        assert_eq!(shown, ["2.wav", "3.wav", "4.wav", "5.wav"]);
    }
}
