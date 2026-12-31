//! The engine's jobs ([`jobs::Jobs`]): one [`JobBoard`] behind a lock,
//! changed by the contract's rules. Renders, listens and edits start a job,
//! move it on and finish it; `jobs.list_jobs` and `jobs.cancel_job` read
//! and stop them. Every call only keeps the board, so it's quick; the work
//! is the caller's. Only an assembly depends on it.
//!
//! While the board is [paused](EngineJobs::pause), work that asks whether
//! it's to stop, as it does between its blocks, waits there until the board
//! goes on or the job is cancelled.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use jobs::{Job, JobBoard, JobError, JobId, Jobs};

/// The work going on in this engine: every clone the same board.
#[derive(Clone, Default)]
pub struct EngineJobs {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    held: Mutex<Held>,
    /// Paused no more, or a job cancelled.
    moved: Condvar,
}

#[derive(Default)]
struct Held {
    board: JobBoard,
    paused: bool,
}

impl EngineJobs {
    /// No work going on.
    pub fn new() -> EngineJobs {
        EngineJobs::default()
    }

    /// Nothing that holds the board panics part way (each change is a new
    /// board, put in whole), so a poisoned lock still holds a good one.
    fn held(&self) -> MutexGuard<'_, Held> {
        self.shared.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Work waits at its next block, or goes on.
    pub fn pause(&self, on: bool) {
        self.held().paused = on;
        self.shared.moved.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.held().paused
    }
}

impl Jobs for EngineJobs {
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId {
        let mut held = self.held();
        let (next, id) = held.board.start(label, total, cancellable);
        held.board = next;
        id
    }

    fn progress(&self, id: JobId, done: u64, total: u64) -> Result<(), JobError> {
        let mut held = self.held();
        held.board = held.board.progress(id, done, total)?;
        Ok(())
    }

    fn finish(&self, id: JobId) {
        let mut held = self.held();
        held.board = held.board.finish(id);
    }

    fn is_cancelled(&self, id: JobId) -> bool {
        let waits = |held: &mut Held| held.paused && held.board.job(id).is_some_and(|job| !job.cancelled);
        let held = self.shared.moved.wait_while(self.held(), waits);
        held.unwrap_or_else(PoisonError::into_inner).board.is_cancelled(id)
    }

    fn list(&self) -> Vec<Job> {
        self.held().board.jobs().to_vec()
    }

    fn cancel(&self, id: JobId) -> Result<(), JobError> {
        let mut held = self.held();
        held.board = held.board.cancel(id)?;
        self.shared.moved.notify_all();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
