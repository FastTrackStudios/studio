//! Undo and redo.

use alloc::{collections::VecDeque, vec::Vec};

use crate::{Action, Instrument, LayersError};

/// How many steps back it remembers.
pub const STEPS: usize = 200;

/// One movement of a hand: every edit of one drag carries the same one, and
/// is undone with it in one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gesture(pub u64);

/// An instrument, and the way back.
#[derive(Debug, Clone, Default)]
pub struct History {
    now: Instrument,
    before: VecDeque<Instrument>,
    after: Vec<Instrument>,
    /// The gesture that made the last step, as long as nothing came between.
    gesture: Option<Gesture>,
}

impl History {
    /// `instrument`, nothing to undo.
    #[must_use]
    pub fn new(instrument: Instrument) -> History {
        History {
            now: instrument,
            ..History::default()
        }
    }

    #[must_use]
    pub fn now(&self) -> &Instrument {
        &self.now
    }

    /// Do `action`: one step, or part of the step `gesture` already made.
    /// An edit that changes nothing makes no step. Returns whether anything
    /// changed.
    ///
    /// # Errors
    ///
    /// As [`Instrument::apply`]; nothing has changed then.
    pub fn apply(&mut self, action: &Action, gesture: Option<Gesture>) -> Result<bool, LayersError> {
        let next = self.now.apply(action)?;
        if next == self.now {
            return Ok(false);
        }
        let was = core::mem::replace(&mut self.now, next);
        if gesture.is_none() || gesture != self.gesture {
            if self.before.len() == STEPS {
                self.before.pop_front();
            }
            self.before.push_back(was);
        }
        self.gesture = gesture;
        self.after.clear();
        Ok(true)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }

    /// One step back. Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.before.pop_back() else { return false };
        self.after.push(core::mem::replace(&mut self.now, before));
        self.gesture = None;
        true
    }

    /// One step forward again. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(after) = self.after.pop() else { return false };
        self.before.push_back(core::mem::replace(&mut self.now, after));
        self.gesture = None;
        true
    }
}
