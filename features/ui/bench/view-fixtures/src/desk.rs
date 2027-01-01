//! The desk: one project, one person's timeline and a transport, held in
//! memory, and the one [`Desk::execute`] a view's edits go to. Each edit is
//! applied with its contract's own `apply`, so a gesture really changes
//! what's drawn and is refused for the reasons it would be anywhere; every
//! project step is undoable. No engine, no audio, no clock: time is the
//! frame count the caller hands in.

use project::{HistoryAction, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use time::SampleRate;
use timeline::Timeline;
use timeline_view_model::source::{Shown, Source};
use timeline_view_model::{Edit, Refusal, people::Someone};
use transport::TransportState;

use crate::Fixture;

/// One edit sent to the desk, and whether it was refused: what a view test
/// asserts the view sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub edit: Edit,
    pub refused: Option<Refusal>,
}

/// A project, a timeline and a transport, edited in memory.
#[derive(Debug, Clone)]
pub struct Desk {
    project: ProjectState,
    timeline: Timeline,
    transport: TransportState,
    /// The project before each step, latest last.
    undo: Vec<ProjectState>,
    redo: Vec<ProjectState>,
    sent: Vec<Sent>,
    /// Everyone else, as the fixture has them.
    people: Vec<timeline_view_model::people::Someone>,
}

/// The rate the desk's transport counts frames at.
pub const RATE: SampleRate = SampleRate::constant(48_000);

impl Desk {
    /// `fixture`, stopped at the start, with the metronome off.
    pub fn new(fixture: Fixture) -> Desk {
        let transport = TransportState {
            metronome: false,
            ..TransportState::new(RATE, fixture.project.tempo.bpm)
        };
        Desk {
            project: fixture.project,
            timeline: fixture.timeline,
            transport,
            undo: Vec::new(),
            redo: Vec::new(),
            sent: Vec::new(),
            people: fixture.people,
        }
    }

    /// Everyone else here, and what each is doing.
    pub fn people(&self) -> &[timeline_view_model::people::Someone] {
        &self.people
    }

    pub fn project(&self) -> &ProjectState {
        &self.project
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn transport(&self) -> &TransportState {
        &self.transport
    }

    /// Where the playhead is at frame `clock`, in seconds.
    pub fn playhead(&self, clock: u64) -> f64 {
        self.transport.rate.seconds(self.transport.position_at(clock)).0
    }

    /// Every edit sent, in order, refused ones too.
    pub fn sent(&self) -> &[Sent] {
        &self.sent
    }

    /// The edits sent since the last call, taken.
    pub fn take_sent(&mut self) -> Vec<Sent> {
        std::mem::take(&mut self.sent)
    }

    /// Steps there are to undo.
    pub fn undoable(&self) -> usize {
        self.undo.len()
    }

    /// Apply `edit` at frame `clock`: a project action is one undo step
    /// (undo and redo move through them), a timeline action changes the
    /// timeline, a transport action the transport. A refusal changes
    /// nothing and is kept with the edit in [`Desk::sent`].
    pub fn execute(&mut self, edit: Edit, clock: u64) -> Result<(), Refusal> {
        let done = self.apply(&edit, clock);
        self.sent.push(Sent {
            edit,
            refused: done.clone().err(),
        });
        done
    }

    /// Several project actions as one step: all or none, one undo.
    pub fn execute_all(&mut self, actions: Vec<ProjectAction>) -> Result<(), Refusal> {
        let next = self.project.apply_all(&actions)?;
        self.step(next);
        for action in actions {
            self.sent.push(Sent {
                edit: Edit::Project(action),
                refused: None,
            });
        }
        Ok(())
    }

    fn apply(&mut self, edit: &Edit, clock: u64) -> Result<(), Refusal> {
        match edit {
            Edit::Project(ProjectAction::History(HistoryAction::Undo)) => {
                let before = self.undo.pop().ok_or(ProjectError::from(ProjectRefusal::NothingToUndo))?;
                self.redo.push(std::mem::replace(&mut self.project, before));
                self.prune();
            }
            Edit::Project(ProjectAction::History(HistoryAction::Redo)) => {
                let after = self.redo.pop().ok_or(ProjectError::from(ProjectRefusal::NothingToRedo))?;
                self.undo.push(std::mem::replace(&mut self.project, after));
                self.prune();
            }
            Edit::Project(action) => {
                let next = self.project.apply(action)?;
                self.step(next);
            }
            Edit::Together(actions) => {
                let next = self.project.apply_all(actions)?;
                self.step(next);
            }
            // The engine's to do (it listens): a desk has no engine.
            Edit::Engine(_) | Edit::Preset(_) => return Err(Refusal::NoEngine),
            Edit::Timeline(timeline::TimelineAction::EditAutomationItem { edit }) => {
                let actions = timeline_view_model::automation_items::plan(&self.project, &self.timeline.presence, *edit)
                    .ok_or(timeline::TimelineError::NoItemCurve)?;
                let changes: Vec<_> = actions.into_iter().map(ProjectAction::AutomationItems).collect();
                self.step(self.project.apply_all(&changes)?);
            }
            Edit::Timeline(action) => self.timeline = self.timeline.apply(action)?,
            Edit::Transport(action) => self.transport = self.transport.apply(*action, clock)?,
        }
        Ok(())
    }

    /// `next` is the project now, one step on.
    fn step(&mut self, next: ProjectState) {
        if next != self.project {
            self.undo.push(std::mem::replace(&mut self.project, next));
            self.redo.clear();
            self.prune();
        }
    }

    /// Drop from the selection and the view what's no longer in the project.
    fn prune(&mut self) {
        let project = &self.project;
        self.timeline = self.timeline.prune(
            |track| project.tracks.get(track).is_some(),
            |item| project.items.get(item).is_some(),
            |mark| project.marks.markers().iter().any(|m| m.id == mark) || project.marks.regions().iter().any(|r| r.id == mark),
        );
    }
}

/// Frames of the desk's transport at `now_ms`.
pub fn desk_clock(now_ms: f64) -> u64 {
    (now_ms.max(0.0) * f64::from(RATE.hz()) / 1_000.0) as u64
}

impl Source for Desk {
    fn project(&self) -> &ProjectState {
        Desk::project(self)
    }

    fn timeline(&self) -> &Timeline {
        Desk::timeline(self)
    }

    fn playhead(&self, now_ms: f64) -> f64 {
        Desk::playhead(self, desk_clock(now_ms))
    }

    fn shown(&self) -> Shown {
        let transport = self.transport();
        Shown {
            playing: transport.playing,
            looping: transport.looping,
        }
    }

    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal> {
        Desk::execute(self, edit, desk_clock(now_ms))
    }
    fn people(&mut self, now_ms: f64) -> Vec<Someone> {
        let _ = now_ms;
        Desk::people(self).to_vec()
    }
}
