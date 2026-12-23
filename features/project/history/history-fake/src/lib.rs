//! A history store for tests that behaves like a real one: a [`History`]
//! in memory, kept by the contract's rules (`history-conformance`). It
//! holds no document, so a restore is the step it records and nothing more.

use std::sync::{Mutex, MutexGuard, PoisonError};

use history::{By, History, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, NewStep, Revision, When};

#[derive(Default)]
pub struct MemoryHistory {
    history: Mutex<History>,
}

impl MemoryHistory {
    pub fn new() -> MemoryHistory {
        MemoryHistory::default()
    }

    fn history(&self) -> MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HistoryStore for MemoryHistory {
    fn record(&self, step: NewStep) -> Revision {
        let mut history = self.history();
        *history = history.record(step);
        history.revision()
    }

    fn apply(&self, action: HistoryAction, by: By, when: When) -> Result<Revision, HistoryError> {
        let mut history = self.history();
        *history = history.apply(&action, by, when)?;
        Ok(history.revision())
    }

    fn close_abandoned(&self, now: When) -> bool {
        let mut history = self.history();
        let abandoned = history.is_abandoned(now);
        *history = history.expire(now);
        abandoned
    }

    fn answer(&self, query: HistoryQuery) -> HistoryAnswer {
        self.history().answer(&query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    history_conformance::suite!(MemoryHistory::new);
}
