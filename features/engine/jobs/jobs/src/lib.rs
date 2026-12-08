//! Jobs: long work done off the window's thread (reading waveforms, opening
//! or saving a file, an offline render), how far along each is, and
//! stopping one that can stop. What a bottom bar shows.
//!
//! - [`Job`] and [`JobBoard`]: the work going on, and the pure rules for
//!   starting, moving on, finishing and cancelling it.
//! - [`Jobs`]: the service the engine provides. Whoever does long work
//!   [`start`](Jobs::start)s a job, says its [`progress`](Jobs::progress),
//!   looks at [`is_cancelled`](Jobs::is_cancelled) between blocks and
//!   [`finish`](Jobs::finish)es it; anyone [`list`](Jobs::list)s them and
//!   [`cancel`](Jobs::cancel)s one. `jobs-conformance` holds its promises.
//! - [`JobsAction`]: the two a front end can ask by name (old
//!   `SESSION_JOBS`, `SESSION_JOB_CANCEL`).
//!
//! Jobs are this engine's, not the document's: not saved, not synced.
//!
//! From old Studio (`6985ad98f`): the bottom bar's job list and its cancel
//! answers (`cancelled`, `not_cancellable`, `not_running`, in
//! `SESSION_JOB_CANCEL`'s description); a total of 0 is work that doesn't
//! know its length. A cancelled job stays listed, marked, until the work
//! notices and finishes: old renders stop "at their next block".
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A job. Never used again for another, while the engine runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct JobId(pub u64);

/// One piece of work going on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    /// What a person reads: `Rendering the mix`.
    pub label: String,
    /// How far along, of `total`.
    pub done: u64,
    /// 0 for work that doesn't know its length.
    pub total: u64,
    /// Whether it can be stopped part way.
    pub cancellable: bool,
    /// It has been asked to stop, and hasn't yet.
    #[serde(default)]
    pub cancelled: bool,
}

/// The work going on, and the rules for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobBoard {
    jobs: Vec<Job>,
    next: u64,
}

impl JobBoard {
    /// The jobs going on, oldest first.
    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    pub fn job(&self, id: JobId) -> Option<&Job> {
        self.jobs.iter().find(|job| job.id == id)
    }

    fn job_mut(&mut self, id: JobId) -> Result<&mut Job, JobError> {
        self.jobs.iter_mut().find(|job| job.id == id).ok_or(JobError::NotRunning { id })
    }

    /// The board with a new job, and its id: the next never used.
    pub fn start(&self, label: impl Into<String>, total: u64, cancellable: bool) -> (JobBoard, JobId) {
        let mut next = self.clone();
        let id = JobId(next.next);
        next.next += 1;
        next.jobs.push(Job {
            id,
            label: label.into(),
            done: 0,
            total,
            cancellable,
            cancelled: false,
        });
        (next, id)
    }

    /// The board with job `id` at `done` of `total` (`done` no more than a
    /// known total), or refused when it isn't running.
    pub fn progress(&self, id: JobId, done: u64, total: u64) -> Result<JobBoard, JobError> {
        let mut next = self.clone();
        let job = next.job_mut(id)?;
        job.total = total;
        job.done = if total == 0 { done } else { done.min(total) };
        Ok(next)
    }

    /// The board without job `id`: done, failed or stopped. Finishing what
    /// isn't running changes nothing (work can finish as it's cancelled).
    pub fn finish(&self, id: JobId) -> JobBoard {
        let mut next = self.clone();
        next.jobs.retain(|job| job.id != id);
        next
    }

    /// The board with job `id` asked to stop, or why it can't be.
    pub fn cancel(&self, id: JobId) -> Result<JobBoard, JobError> {
        let mut next = self.clone();
        let job = next.job_mut(id)?;
        if !job.cancellable {
            return Err(JobError::NotCancellable { id });
        }
        job.cancelled = true;
        Ok(next)
    }

    /// Whether job `id` has been asked to stop. Work that is no longer on
    /// the board has nothing to stop.
    pub fn is_cancelled(&self, id: JobId) -> bool {
        self.job(id).is_some_and(|job| job.cancelled)
    }
}

/// Why a job couldn't be moved on or stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum JobError {
    #[error("job {} isn't running (it may just have finished)", id.0)]
    NotRunning { id: JobId },
    #[error("job {} can't stop part way", id.0)]
    NotCancellable { id: JobId },
}

/// The engine's background work. Every method is quick: it only keeps the
/// board; the work itself is the caller's.
#[architect::service(fake)]
pub trait Jobs {
    /// Start a job; its id.
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId;

    /// Job `id` is `done` of `total`.
    #[traced(skip)]
    fn progress(&self, id: JobId, done: u64, total: u64) -> Result<(), JobError>;

    /// Job `id` is over, however it ended.
    fn finish(&self, id: JobId);

    /// Whether job `id` has been asked to stop: the work looks between blocks.
    #[traced(skip)]
    fn is_cancelled(&self, id: JobId) -> bool;

    /// The jobs going on, oldest first.
    #[traced(skip)]
    fn list(&self) -> Vec<Job>;

    /// Ask job `id` to stop.
    fn cancel(&self, id: JobId) -> Result<(), JobError>;
}

/// What a front end can ask of the jobs by name. As JSON an action is
/// `{"action": "cancel_job", "id": 3}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum JobsAction {
    /// The jobs going on (old `SESSION_JOBS`). Reads.
    ListJobs,
    /// Ask a job to stop (old `SESSION_JOB_CANCEL`). Touches neither the
    /// song nor playback.
    CancelJob { id: JobId },
}

/// What [`run`] answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobsAnswer {
    Jobs(Vec<Job>),
    Cancelled { id: JobId },
}

/// Do `action` with `jobs`: the one way a front end reaches them.
pub fn run(jobs: &impl Jobs, action: &JobsAction) -> Result<JobsAnswer, JobError> {
    match action {
        JobsAction::ListJobs => Ok(JobsAnswer::Jobs(jobs.list())),
        JobsAction::CancelJob { id } => jobs.cancel(*id).map(|()| JobsAnswer::Cancelled { id: *id }),
    }
}

/// The JSON Schema of [`JobsAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(JobsAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::string::ToString;

    use super::*;

    fn board() -> (JobBoard, JobId, JobId) {
        let (board, render) = JobBoard::default().start("Rendering the mix", 100, true);
        let (board, open) = board.start("Opening the song", 0, false);
        (board, render, open)
    }

    #[test]
    fn start_lists_a_job_with_an_id_never_used_before() {
        let (board, render, open) = board();
        assert_eq!((render, open), (JobId(0), JobId(1)));
        let (board, again) = board.finish(render).start("Again", 1, true);
        assert_eq!(again, JobId(2));
        assert_eq!(board.jobs().iter().map(|job| job.id.0).collect::<std::vec::Vec<_>>(), [1, 2]);
    }

    #[test]
    fn progress_moves_a_job_on_no_further_than_its_total() {
        let (board, render, open) = board();
        let board = board.progress(render, 150, 100).unwrap().progress(open, 7, 0).unwrap();
        assert_eq!((board.job(render).unwrap().done, board.job(open).unwrap().done), (100, 7));
        assert_eq!(board.progress(JobId(9), 1, 1), Err(JobError::NotRunning { id: JobId(9) }));
    }

    #[test]
    fn finish_takes_a_job_off_and_finishing_twice_changes_nothing() {
        let (board, render, _) = board();
        let finished = board.finish(render);
        assert_eq!(finished.job(render), None);
        assert_eq!(finished.finish(render), finished);
    }

    #[test]
    fn cancel_marks_a_job_until_it_finishes() {
        let (board, render, _) = board();
        let cancelled = board.cancel(render).unwrap();
        assert!(cancelled.is_cancelled(render) && cancelled.job(render).is_some());
        assert!(!cancelled.finish(render).is_cancelled(render));
    }

    #[test]
    fn cancel_is_refused_for_work_that_cant_stop_or_isnt_running() {
        let (board, _, open) = board();
        assert_eq!(board.cancel(open), Err(JobError::NotCancellable { id: open }));
        assert_eq!(board.cancel(JobId(9)), Err(JobError::NotRunning { id: JobId(9) }));
        assert!(JobError::NotRunning { id: JobId(9) }.to_string().contains("just have finished"));
    }

    #[test]
    fn run_answers_from_the_service() {
        let fake = FakeJobs::new();
        fake.on_list(|| std::vec![]);
        fake.on_cancel(|id| Err(JobError::NotRunning { id }));
        assert_eq!(run(&fake, &JobsAction::ListJobs), Ok(JobsAnswer::Jobs(std::vec![])));
        assert_eq!(
            run(&fake, &JobsAction::CancelJob { id: JobId(4) }),
            Err(JobError::NotRunning { id: JobId(4) })
        );
        let json = serde_json::to_string(&JobsAction::CancelJob { id: JobId(3) }).unwrap();
        assert_eq!(json, r#"{"action":"cancel_job","id":3}"#);
        assert!(action_schema().as_value().to_string().contains("list_jobs"));
    }
}
