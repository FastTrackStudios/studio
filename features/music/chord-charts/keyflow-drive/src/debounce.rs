//! Saving shortly after the last change, one write at a time, each song's
//! last change kept until it is written.

use std::cell::{Cell, RefCell};

/// The latest of each song that's to be written, and who is to write it: a
/// change starts a wait (a [`Ticket`]); only the wait the last change started
/// goes on to write, and while one write runs the next waits for it. A change
/// to one song never takes another's place.
pub struct Debounce<T> {
    generation: Cell<u64>,
    /// By song (where it is on Drive), in the order they changed.
    pending: RefCell<Vec<(String, T)>>,
    /// The one being written.
    writing: RefCell<Option<(String, T)>>,
    /// Those that can't be written as things are: nothing tries them again
    /// until they're changed, and they are there still.
    refused: RefCell<Vec<(String, T)>>,
}

/// A change's turn: [`Debounce::due`] once the wait is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

impl<T> Default for Debounce<T> {
    fn default() -> Debounce<T> {
        Debounce {
            generation: Cell::new(0),
            pending: RefCell::default(),
            writing: RefCell::default(),
            refused: RefCell::default(),
        }
    }
}

impl<T: Clone> Debounce<T> {
    /// `latest` is what's to be written of `song` now. The wait it starts.
    pub fn changed(&self, song: &str, latest: T) -> Ticket {
        self.refused.borrow_mut().retain(|(refused, _)| refused != song);
        let mut pending = self.pending.borrow_mut();
        match pending.iter_mut().find(|(waiting, _)| waiting == song) {
            Some((_, was)) => *was = latest,
            None => pending.push((song.to_owned(), latest)),
        }
        self.generation.set(self.generation.get() + 1);
        Ticket(self.generation.get())
    }

    /// Whether `ticket`'s wait is over with no change since: it is to write.
    #[must_use]
    pub fn due(&self, ticket: Ticket) -> bool {
        self.generation.get() == ticket.0
    }

    /// Takes the write, if nothing is writing: a song and its latest, and the
    /// duty to call [`Debounce::done`] or [`Debounce::failed`] when it's over.
    /// None: one is running (it takes the rest when it ends) or nothing waits.
    pub fn begin(&self) -> Option<(String, T)> {
        if self.writing.borrow().is_some() {
            return None;
        }
        self.next()
    }

    /// The write is over. What waits, to write next.
    pub fn done(&self) -> Option<(String, T)> {
        *self.writing.borrow_mut() = None;
        self.next()
    }

    /// The write failed: it waits again, unless the song changed since.
    pub fn failed(&self) {
        if let Some((song, value)) = self.writing.borrow_mut().take() {
            let mut pending = self.pending.borrow_mut();
            if pending.iter().all(|(waiting, _)| *waiting != song) {
                pending.push((song, value));
            }
        }
    }

    /// The write was refused: it stays `song`'s latest, unless the song
    /// changed since, and isn't tried again. What waits, to write next.
    pub fn refuse(&self) -> Option<(String, T)> {
        if let Some((song, value)) = self.writing.borrow_mut().take()
            && self.waiting(&song).is_none()
        {
            self.refused.borrow_mut().push((song, value));
        }
        self.next()
    }

    /// The refused are let go of: they are kept elsewhere, or not wanted.
    pub fn forget_refused(&self) {
        self.refused.borrow_mut().clear();
    }

    /// `song` is kept at `now` from here on: what waits of it goes there.
    pub fn moved(&self, song: &str, now: &str) {
        for (waiting, _) in self.pending.borrow_mut().iter_mut() {
            if waiting == song {
                now.clone_into(waiting);
            }
        }
    }

    /// What waits of `song`, if anything does, changed as `amend` changes it.
    pub fn amend(&self, song: &str, amend: impl FnOnce(&mut T)) {
        let mut pending = self.pending.borrow_mut();
        if let Some((_, value)) = pending.iter_mut().find(|(waiting, _)| waiting == song) {
            amend(value);
        }
    }

    /// `song`'s latest, if it waits to be written or was refused.
    #[must_use]
    pub fn waiting(&self, song: &str) -> Option<T> {
        let (pending, refused) = (self.pending.borrow(), self.refused.borrow());
        let mut all = pending.iter().chain(refused.iter());
        all.find(|(waiting, _)| waiting == song).map(|(_, value)| value.clone())
    }

    /// `song`'s latest that isn't written yet: what waits, else what is being written.
    #[must_use]
    pub fn latest(&self, song: &str) -> Option<T> {
        self.waiting(song).or_else(|| {
            let writing = self.writing.borrow();
            writing.as_ref().filter(|(at, _)| at == song).map(|(_, value)| value.clone())
        })
    }

    /// Whether `song` is being written now.
    #[must_use]
    pub fn writing(&self, song: &str) -> bool {
        self.writing.borrow().as_ref().is_some_and(|(writing, _)| writing == song)
    }

    /// Whether nothing is waiting to be written (what a write that just ended
    /// may call "saved").
    #[must_use]
    pub fn settled(&self) -> bool {
        self.pending.borrow().is_empty()
    }

    fn next(&self) -> Option<(String, T)> {
        let mut pending = self.pending.borrow_mut();
        if pending.is_empty() {
            return None;
        }
        let next = pending.remove(0);
        *self.writing.borrow_mut() = Some(next.clone());
        Some(next)
    }
}
