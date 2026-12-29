//! Loading: what opening a session is doing right now, as data. The
//! engine reports each step ([`Report`]) as it works; [`Progress`] is what
//! they add up to, by the rules here: which stage, which item, how many of
//! how many, the bytes read, and every problem found so far (a missing
//! file, a plug-in that won't load) while the load goes on.
//!
//! The splash window, a view over a window already open (a phone, a web
//! page), the command line and an agent all read the same [`Progress`].
//! It is the engine's, not the document's: never saved, never synced.
//!
//! - [`Stage`]: the stages a load goes through, in order.
//! - [`Progress::apply`]: the rule for each report, and when it's refused.
//! - [`Progress::fraction`]: a bar that means something: counts weighted by
//!   stage, and never moving back.
//! - [`splash_shows`]: a load quicker than [`SPLASH_AFTER_MS`] shows nothing.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A load quicker than this shows no splash: it would only flash.
pub const SPLASH_AFTER_MS: f64 = 300.0;

/// The problems a load keeps; past this many it only counts them.
pub const PROBLEMS_KEPT: usize = 100;

/// A stage of opening a session, in the order a load reaches them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The session's history (or its text) read from disk.
    Reading,
    /// The project worked out from it: tracks, items, routing.
    Building,
    /// Each audio file found, opened and decoded.
    Media,
    /// Each effect and plug-in made, and prepared.
    Effects,
    /// Instruments, their samples and rigs.
    Instruments,
    /// The lighting cooked for the song.
    Lighting,
    /// The charts read.
    Charts,
    /// The app's windows given the project, and their first frame drawn:
    /// the app's to report (the engine's part is over by then).
    Windows,
}

impl Stage {
    /// Every stage, in load order.
    pub const ALL: [Stage; 8] = [
        Stage::Reading,
        Stage::Building,
        Stage::Media,
        Stage::Effects,
        Stage::Instruments,
        Stage::Lighting,
        Stage::Charts,
        Stage::Windows,
    ];

    /// What a person reads while it runs.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Reading => "Reading the session",
            Stage::Building => "Building the project",
            Stage::Media => "Loading audio",
            Stage::Effects => "Loading effects",
            Stage::Instruments => "Loading instruments",
            Stage::Lighting => "Preparing lighting",
            Stage::Charts => "Reading charts",
            Stage::Windows => "Opening the windows",
        }
    }

    /// Its share of the bar, roughly its share of a big session's load
    /// (the golden session: reading, media and effects dominate; then the
    /// windows taking the project in).
    fn weight(self) -> u64 {
        match self {
            Stage::Reading => 30,
            Stage::Building => 5,
            Stage::Media => 30,
            Stage::Effects => 8,
            Stage::Instruments => 4,
            Stage::Lighting => 2,
            Stage::Charts => 1,
            Stage::Windows => 20,
        }
    }
}

/// What is being opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    /// A session folder.
    Session,
    /// A setlist's song.
    SetlistSong,
    /// A file brought in from another program.
    Import,
    /// A song on another computer, which opens it: how far that is isn't
    /// known here.
    Elsewhere,
    /// A song another of these programs has open and is closing: waited for
    /// before it's opened here.
    Waiting,
}

impl Opening {
    /// Whether how far along it is can be known here.
    pub fn is_measured(self) -> bool {
        !matches!(self, Opening::Elsewhere | Opening::Waiting)
    }
}

/// One step a load reports, as it happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "report", rename_all = "snake_case")]
pub enum Report {
    /// `stage` has `total` things to do (0: nothing; it's skipped).
    Stage { stage: Stage, total: u64 },
    /// One thing in `stage` is being done: a file by name, `bytes` of it.
    Item { stage: Stage, name: String, bytes: u64 },
    /// `name` in `stage` is begun and not done yet: what shows now, not
    /// counted (one long thing, a session read, is named while it's read).
    Working { stage: Stage, name: String },
    /// Something in `stage` didn't load. The load goes on without it.
    Problem { stage: Stage, problem: Problem },
    /// `stage` has nothing more to do.
    StageDone { stage: Stage },
    /// The load is over: the project is there to show.
    Finished,
}

/// Something that didn't load, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    /// What didn't load: `Kick In.wav`, `Pro-Q 4 on Vocals`.
    pub item: String,
    pub kind: ProblemKind,
    /// The detail, as the code that failed said it.
    pub why: String,
}

/// The kinds of problem a load meets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// A file isn't where the session says.
    Missing,
    /// A file is there and couldn't be read.
    Unreadable,
    /// An effect or instrument couldn't be made: its sound passes through.
    Unavailable,
}

/// Where a stage is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StageState {
    /// Not reached yet, or not known to be part of this load.
    Waiting,
    Working,
    Done,
    /// Had nothing to do in this load (no lighting, no plug-ins).
    Skipped,
}

impl StageState {
    /// Done or skipped: it takes nothing more.
    pub fn over(self) -> bool {
        matches!(self, StageState::Done | StageState::Skipped)
    }
}

/// One stage's counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StageProgress {
    pub stage: Stage,
    pub state: StageState,
    /// Things done, of `total` (0: not known).
    pub done: u64,
    pub total: u64,
    /// Bytes read for it.
    pub bytes: u64,
}

/// What a load has done so far.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    /// What is being opened, as a person names it: the song's name.
    pub name: String,
    pub opening: Opening,
    /// When it began, on the reader's clock (milliseconds).
    pub started_ms: f64,
    /// When it finished, if it has.
    pub finished_ms: Option<f64>,
    /// Every stage, in load order.
    pub stages: Vec<StageProgress>,
    /// The stage and the thing being done now.
    pub now: Option<(Stage, String)>,
    /// The problems found so far, oldest first (the first [`PROBLEMS_KEPT`]).
    pub problems: Vec<(Stage, Problem)>,
    /// Problems found past those kept.
    pub problems_not_kept: u64,
    /// The bar, in thousandths: never lower than it was.
    pub shown: u32,
}

/// Why a report was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LoadError {
    /// The load is over; nothing more is added to it.
    #[error("the load has finished")]
    Finished,
    /// That stage said it was done.
    #[error("{stage:?} is done already")]
    StageOver { stage: Stage },
}

impl Progress {
    /// A load of `name` beginning at `at_ms`: reading, before anything is known.
    pub fn began(name: impl Into<String>, opening: Opening, at_ms: f64) -> Progress {
        let stages = Stage::ALL
            .iter()
            .map(|&stage| StageProgress {
                stage,
                state: StageState::Waiting,
                done: 0,
                total: 0,
                bytes: 0,
            })
            .collect();
        Progress {
            name: name.into(),
            opening,
            started_ms: at_ms,
            finished_ms: None,
            stages,
            now: None,
            problems: Vec::new(),
            problems_not_kept: 0,
            shown: 0,
        }
    }

    /// `stage`'s counts.
    pub fn stage(&self, stage: Stage) -> &StageProgress {
        self.stages
            .iter()
            .find(|s| s.stage == stage)
            .expect("every stage is listed from the start")
    }

    fn stage_mut(&mut self, stage: Stage) -> &mut StageProgress {
        self.stages
            .iter_mut()
            .find(|s| s.stage == stage)
            .expect("every stage is listed from the start")
    }

    pub fn finished(&self) -> bool {
        self.finished_ms.is_some()
    }

    /// The progress after `report`, at `at_ms`; refused once the load has
    /// finished, and for an item in a stage that said it was done.
    pub fn apply(&self, report: &Report, at_ms: f64) -> Result<Progress, LoadError> {
        if self.finished() {
            return Err(LoadError::Finished);
        }
        let mut next = self.clone();
        match report {
            Report::Stage { stage, total } => {
                let counts = next.stage_mut(*stage);
                if counts.state.over() {
                    return Err(LoadError::StageOver { stage: *stage });
                }
                counts.total = (*total).max(counts.done);
                counts.state = match (*total, counts.done) {
                    (0, 0) => StageState::Skipped,
                    (0, _) => StageState::Done,
                    _ => StageState::Working,
                };
            }
            Report::Item { stage, name, bytes } => {
                let counts = next.stage_mut(*stage);
                if counts.state.over() {
                    return Err(LoadError::StageOver { stage: *stage });
                }
                counts.state = StageState::Working;
                counts.done += 1;
                // A stage that found more than it expected: its total grows.
                counts.total = counts.total.max(counts.done);
                counts.bytes += bytes;
                next.now = Some((*stage, name.clone()));
            }
            Report::Working { stage, name } => {
                let counts = next.stage_mut(*stage);
                if counts.state.over() {
                    return Err(LoadError::StageOver { stage: *stage });
                }
                counts.state = StageState::Working;
                next.now = Some((*stage, name.clone()));
            }
            Report::Problem { stage, problem } => {
                if next.problems.len() < PROBLEMS_KEPT {
                    next.problems.push((*stage, problem.clone()));
                } else {
                    next.problems_not_kept += 1;
                }
            }
            Report::StageDone { stage } => {
                let counts = next.stage_mut(*stage);
                if counts.state == StageState::Skipped {
                    return Err(LoadError::StageOver { stage: *stage });
                }
                counts.state = StageState::Done;
                counts.total = counts.total.max(counts.done);
            }
            Report::Finished => {
                for counts in &mut next.stages {
                    if counts.state == StageState::Working {
                        counts.state = StageState::Done;
                    }
                }
                next.finished_ms = Some(at_ms);
                next.now = None;
            }
        }
        next.shown = next.shown.max(next.measured());
        if next.finished() {
            next.shown = 1000;
        }
        Ok(next)
    }

    /// How far along, from 0 to 1: never lower than it was shown.
    pub fn fraction(&self) -> f32 {
        self.shown as f32 / 1000.0
    }

    /// The counts, weighted by stage, in thousandths. Every stage holds its
    /// share until it's done; one with nothing to do is done at once
    /// ([`Report::Stage`] with a total of 0) and its share goes to the rest,
    /// so a load says early which stages it has, the bar doesn't jump for
    /// what it skips, and doesn't stall at the end.
    fn measured(&self) -> u32 {
        let skipped = |s: &&StageProgress| s.state == StageState::Skipped;
        let whole: u64 = self.stages.iter().filter(|s| !skipped(s)).map(|s| s.stage.weight()).sum();
        let done: u64 = self
            .stages
            .iter()
            .filter(|s| !skipped(s))
            .map(|s| match s.state {
                StageState::Done | StageState::Skipped => s.stage.weight() * 1000,
                StageState::Working if s.total > 0 => s.stage.weight() * 1000 * s.done / s.total,
                // Working at something of unknown length: halfway.
                StageState::Working => s.stage.weight() * 500,
                StageState::Waiting => 0,
            })
            .sum();
        // Never 1000 before it has finished.
        (done / whole.max(1)).min(999) as u32
    }

    /// The stage being worked in now: the one the last item was in, else
    /// the furthest working stage, else the first not done.
    pub fn current_stage(&self) -> Stage {
        if let Some((stage, _)) = &self.now {
            return *stage;
        }
        let working = self.stages.iter().rev().find(|s| s.state == StageState::Working);
        let waiting = self.stages.iter().find(|s| !s.state.over());
        working.or(waiting).map_or(Stage::Charts, |s| s.stage)
    }

    /// Every problem found, kept or only counted.
    pub fn problem_count(&self) -> u64 {
        self.problems.len() as u64 + self.problems_not_kept
    }
}

/// Whether a splash shows `progress` at `now_ms`: not for a load that
/// finished, or one younger than [`SPLASH_AFTER_MS`].
pub fn splash_shows(progress: &Progress, now_ms: f64) -> bool {
    !progress.finished() && now_ms - progress.started_ms >= SPLASH_AFTER_MS
}

#[cfg(test)]
mod tests {
    extern crate std;
    use alloc::string::ToString;

    use super::*;

    fn item(stage: Stage, name: &str, bytes: u64) -> Report {
        Report::Item {
            stage,
            name: name.to_string(),
            bytes,
        }
    }

    fn run(reports: &[Report]) -> Progress {
        reports
            .iter()
            .enumerate()
            .fold(Progress::began("Unbreakable", Opening::Session, 0.0), |progress, (n, report)| {
                progress.apply(report, n as f64).expect("taken")
            })
    }

    #[test]
    fn stages_are_listed_in_load_order_whatever_order_they_report_in() {
        let progress = run(&[
            Report::Stage {
                stage: Stage::Effects,
                total: 2,
            },
            Report::Stage {
                stage: Stage::Media,
                total: 3,
            },
        ]);
        let order: Vec<Stage> = progress.stages.iter().map(|s| s.stage).collect();
        assert_eq!(order, Stage::ALL);
        assert!(Stage::Reading < Stage::Media && Stage::Media < Stage::Effects);
        assert_eq!(progress.current_stage(), Stage::Effects, "the furthest working");
    }

    #[test]
    fn an_item_counts_in_its_stage_with_its_bytes_and_is_what_shows_now() {
        let progress = run(&[
            Report::Stage {
                stage: Stage::Media,
                total: 48,
            },
            item(Stage::Media, "Kick In.wav", 1_000),
            item(Stage::Media, "Snare.wav", 500),
        ]);
        let media = progress.stage(Stage::Media);
        assert_eq!(
            (media.done, media.total, media.bytes, media.state),
            (2, 48, 1_500, StageState::Working)
        );
        assert_eq!(progress.now, Some((Stage::Media, "Snare.wav".to_string())));
    }

    #[test]
    fn a_stage_that_finds_more_than_it_planned_grows_its_total() {
        let progress = run(&[
            Report::Stage {
                stage: Stage::Effects,
                total: 1,
            },
            item(Stage::Effects, "Pro-Q 4 on Vocals", 0),
            item(Stage::Effects, "Reverb on Vocals", 0),
        ]);
        assert_eq!((progress.stage(Stage::Effects).done, progress.stage(Stage::Effects).total), (2, 2));
    }

    #[test]
    fn a_problem_is_kept_and_the_load_goes_on() {
        let missing = Problem {
            item: "Kick In.wav".into(),
            kind: ProblemKind::Missing,
            why: "there's no file at Media/Kick In.wav".into(),
        };
        let progress = run(&[
            Report::Stage {
                stage: Stage::Media,
                total: 2,
            },
            Report::Problem {
                stage: Stage::Media,
                problem: missing.clone(),
            },
            item(Stage::Media, "Snare.wav", 10),
            Report::Finished,
        ]);
        assert_eq!(progress.problems, [(Stage::Media, missing)]);
        assert!(progress.finished());
        assert_eq!(progress.stage(Stage::Media).done, 1);
    }

    #[test]
    fn problems_past_those_kept_are_counted() {
        let problem = Report::Problem {
            stage: Stage::Media,
            problem: Problem {
                item: "x".into(),
                kind: ProblemKind::Missing,
                why: String::new(),
            },
        };
        let reports: Vec<Report> = (0..PROBLEMS_KEPT + 3).map(|_| problem.clone()).collect();
        let progress = run(&reports);
        assert_eq!(
            (progress.problems.len(), progress.problems_not_kept, progress.problem_count()),
            (PROBLEMS_KEPT, 3, PROBLEMS_KEPT as u64 + 3)
        );
    }

    #[test]
    fn nothing_is_taken_after_the_load_finishes() {
        let progress = run(&[Report::Finished]);
        assert_eq!(progress.apply(&item(Stage::Media, "late.wav", 1), 9.0), Err(LoadError::Finished));
        assert_eq!(progress.finished_ms, Some(0.0));
        assert_eq!(progress.fraction(), 1.0);
    }

    #[test]
    fn a_stage_done_takes_no_more_items() {
        let progress = run(&[
            Report::Stage {
                stage: Stage::Media,
                total: 1,
            },
            item(Stage::Media, "a.wav", 1),
            Report::StageDone { stage: Stage::Media },
        ]);
        assert_eq!(
            progress.apply(&item(Stage::Media, "b.wav", 1), 5.0),
            Err(LoadError::StageOver { stage: Stage::Media })
        );
        assert_eq!(
            progress.apply(
                &Report::Stage {
                    stage: Stage::Media,
                    total: 4
                },
                5.0
            ),
            Err(LoadError::StageOver { stage: Stage::Media })
        );
    }

    #[test]
    fn a_stage_with_nothing_to_do_is_done_at_once() {
        let progress = run(&[Report::Stage {
            stage: Stage::Lighting,
            total: 0,
        }]);
        assert_eq!(progress.stage(Stage::Lighting).state, StageState::Skipped);
        assert_eq!(
            progress.apply(&item(Stage::Lighting, "late", 0), 1.0),
            Err(LoadError::StageOver { stage: Stage::Lighting })
        );
    }

    #[test]
    fn the_bar_follows_the_counts_and_never_moves_back() {
        let mut progress = Progress::began("Song", Opening::Session, 0.0);
        let mut last = progress.fraction();
        let reports = [
            item(Stage::Reading, "Song.session", 4_000_000),
            Report::StageDone { stage: Stage::Reading },
            Report::StageDone { stage: Stage::Building },
            Report::Stage {
                stage: Stage::Instruments,
                total: 0,
            },
            Report::Stage {
                stage: Stage::Lighting,
                total: 0,
            },
            Report::Stage {
                stage: Stage::Charts,
                total: 0,
            },
            Report::Stage {
                stage: Stage::Windows,
                total: 1,
            },
            Report::Stage {
                stage: Stage::Media,
                total: 4,
            },
            Report::Stage {
                stage: Stage::Effects,
                total: 2,
            },
            item(Stage::Media, "1.wav", 1),
            item(Stage::Media, "2.wav", 1),
            item(Stage::Effects, "EQ on Bass", 0),
            item(Stage::Media, "3.wav", 1),
            item(Stage::Media, "4.wav", 1),
            item(Stage::Effects, "Comp on Bass", 0),
            item(Stage::Windows, "You", 0),
            Report::Finished,
        ];
        for (n, report) in reports.iter().enumerate() {
            progress = progress.apply(report, n as f64).unwrap();
            assert!(progress.fraction() >= last, "{report:?} moved the bar back");
            assert!(progress.fraction() < 1.0 || progress.finished(), "full only when finished");
            last = progress.fraction();
        }
        assert_eq!(last, 1.0);
    }

    #[test]
    fn the_bar_is_halfway_through_media_when_half_the_files_are_in() {
        let progress = run(&[
            Report::StageDone { stage: Stage::Reading },
            Report::StageDone { stage: Stage::Building },
            Report::Stage {
                stage: Stage::Media,
                total: 2,
            },
            item(Stage::Media, "1.wav", 1),
        ]);
        // Reading 30 + building 5 + half of media's 30, of every stage's 100.
        assert_eq!(progress.shown, 500);
    }

    #[test]
    fn a_stage_skipped_gives_its_share_to_the_rest() {
        let with_effects = run(&[
            Report::StageDone { stage: Stage::Reading },
            Report::Stage {
                stage: Stage::Effects,
                total: 3,
            },
        ]);
        let without = run(&[
            Report::StageDone { stage: Stage::Reading },
            Report::Stage {
                stage: Stage::Effects,
                total: 0,
            },
        ]);
        assert!(
            without.fraction() > with_effects.fraction(),
            "reading is more of a load with no effects"
        );
        assert!(without.fraction() < 0.5, "and skipping isn't progress: {}", without.fraction());
    }

    #[test]
    fn a_long_thing_is_named_while_it_is_done_and_counted_once_it_is() {
        let reading = run(&[
            Report::Stage {
                stage: Stage::Reading,
                total: 1,
            },
            Report::Working {
                stage: Stage::Reading,
                name: "Song.session".to_string(),
            },
        ]);
        assert_eq!(reading.now, Some((Stage::Reading, "Song.session".to_string())));
        assert_eq!(
            (reading.stage(Stage::Reading).done, reading.stage(Stage::Reading).state),
            (0, StageState::Working)
        );
        assert_eq!(reading.fraction(), 0.0, "named isn't done");
        let read = reading.apply(&item(Stage::Reading, "Song.session", 4), 9.0).unwrap();
        assert_eq!(read.stage(Stage::Reading).done, 1);
        let done = read.apply(&Report::StageDone { stage: Stage::Reading }, 9.0).unwrap();
        assert_eq!(
            done.apply(
                &Report::Working {
                    stage: Stage::Reading,
                    name: "again".to_string()
                },
                9.0
            ),
            Err(LoadError::StageOver { stage: Stage::Reading })
        );
    }

    #[test]
    fn a_load_shows_a_splash_only_past_the_threshold_and_not_once_finished() {
        let progress = Progress::began("Song", Opening::Session, 1_000.0);
        assert!(!splash_shows(&progress, 1_000.0 + SPLASH_AFTER_MS - 1.0));
        assert!(splash_shows(&progress, 1_000.0 + SPLASH_AFTER_MS));
        let finished = progress.apply(&Report::Finished, 1_100.0).unwrap();
        assert!(!splash_shows(&finished, 5_000.0), "a quick load never flashes one");
    }

    #[test]
    fn reports_and_progress_read_the_same_as_json() {
        let report = item(Stage::Media, "Kick In.wav", 3);
        let json = serde_json::to_string(&report).unwrap();
        assert_eq!(json, r#"{"report":"item","stage":"media","name":"Kick In.wav","bytes":3}"#);
        let progress = run(&[report]);
        let back: Progress = serde_json::from_str(&serde_json::to_string(&progress).unwrap()).unwrap();
        assert_eq!(back, progress);
        assert!(schemars::schema_for!(Progress).as_value().to_string().contains("problems"));
    }
}
