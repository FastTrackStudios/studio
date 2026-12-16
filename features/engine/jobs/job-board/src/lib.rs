//! The engine's jobs ([`jobs::Jobs`]): one [`JobBoard`] behind a lock,
//! changed by the contract's rules. Renders, listens and edits start a job,
//! move it on and finish it; `jobs.list_jobs` and `jobs.cancel_job` read
//! and stop them. Every call only keeps the board, so it's quick; the work
//! is the caller's. Only an assembly depends on it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use jobs::{Job, JobBoard, JobError, JobId, Jobs};

/// The work going on in this engine.
#[derive(Default)]
pub struct EngineJobs {
    board: Mutex<JobBoard>,
}

impl EngineJobs {
    /// No work going on.
    pub fn new() -> EngineJobs {
        EngineJobs::default()
    }

    /// Nothing that holds the board panics part way (each change is a new
    /// board, put in whole), so a poisoned lock still holds a good one.
    fn board(&self) -> MutexGuard<'_, JobBoard> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Jobs for EngineJobs {
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId {
        let mut board = self.board();
        let (next, id) = board.start(label, total, cancellable);
        *board = next;
        id
    }

    fn progress(&self, id: JobId, done: u64, total: u64) -> Result<(), JobError> {
        let mut board = self.board();
        *board = board.progress(id, done, total)?;
        Ok(())
    }

    fn finish(&self, id: JobId) {
        let mut board = self.board();
        *board = board.finish(id);
    }

    fn is_cancelled(&self, id: JobId) -> bool {
        self.board().is_cancelled(id)
    }

    fn list(&self) -> Vec<Job> {
        self.board().jobs().to_vec()
    }

    fn cancel(&self, id: JobId) -> Result<(), JobError> {
        let mut board = self.board();
        *board = board.cancel(id)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
