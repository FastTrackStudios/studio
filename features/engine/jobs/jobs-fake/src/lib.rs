//! Jobs for tests that behave like the engine's. The generated
//! `jobs::FakeJobs` answers what a test tells it; this one keeps a
//! [`JobBoard`] by the contract's rules, so it keeps the same promises
//! (`jobs-conformance`).

use std::sync::{Mutex, MutexGuard, PoisonError};

use jobs::{Job, JobBoard, JobError, JobId, Jobs};

#[derive(Default)]
pub struct BoardJobs {
    board: Mutex<JobBoard>,
}

impl BoardJobs {
    pub fn new() -> BoardJobs {
        BoardJobs::default()
    }

    /// Nothing that holds the board can panic, so a poisoned lock still
    /// holds a good board.
    fn board(&self) -> MutexGuard<'_, JobBoard> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Jobs for BoardJobs {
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
