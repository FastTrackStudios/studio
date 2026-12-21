//! Saving shortly after the last change, one write at a time.

use std::cell::{Cell, RefCell};

/// The latest of what's to be written, and who is to write it: a change
/// starts a wait (a [`Ticket`]); only the wait the last change started goes on
/// to write, and while one write runs the next waits for it.
pub struct Debounce<T> {
    generation: Cell<u64>,
    pending: RefCell<Option<T>>,
    writing: Cell<bool>,
}

/// A change's turn: [`Debounce::due`] once the wait is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

impl<T> Default for Debounce<T> {
    fn default() -> Debounce<T> {
        Debounce {
            generation: Cell::new(0),
            pending: RefCell::new(None),
            writing: Cell::new(false),
        }
    }
}

impl<T> Debounce<T> {
    /// `latest` is what's to be written now. The wait it starts.
    pub fn changed(&self, latest: T) -> Ticket {
        *self.pending.borrow_mut() = Some(latest);
        self.generation.set(self.generation.get() + 1);
        Ticket(self.generation.get())
    }

    /// Whether `ticket`'s wait is over with no change since: it is to write.
    #[must_use]
    pub fn due(&self, ticket: Ticket) -> bool {
        self.generation.get() == ticket.0
    }

    /// Takes the write, if nothing is writing: the latest, and the duty to
    /// call [`Debounce::done`] when it's over. None: one is running (it takes
    /// the latest when it ends) or nothing is waiting.
    pub fn begin(&self) -> Option<T> {
        if self.writing.get() {
            return None;
        }
        let latest = self.pending.borrow_mut().take()?;
        self.writing.set(true);
        Some(latest)
    }

    /// The write is over. What changed while it ran, to write next.
    pub fn done(&self) -> Option<T> {
        match self.pending.borrow_mut().take() {
            Some(next) => Some(next),
            None => {
                self.writing.set(false);
                None
            }
        }
    }

    /// Whether nothing is waiting to be written (what a write that just ended
    /// may call "saved").
    #[must_use]
    pub fn settled(&self) -> bool {
        self.pending.borrow().is_none()
    }
}
