//! What a drawing needs of the recordings on show, read or worked out on a
//! thread of its own, each asked for once and kept while there's room.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// Things waiting to be read: past this the oldest asked for are let go
/// (they've been scrolled past).
const WAITING: usize = 192;

struct Held<P, T> {
    things: HashMap<P, T>,
    held: usize,
    wanted: VecDeque<P>,
    /// Being read now.
    reading: Option<P>,
    closed: bool,
}

struct Shared<P, T> {
    held: Mutex<Held<P, T>>,
    woken: Condvar,
    arrived: AtomicU64,
    /// How much is kept in all, and how much one thing is of it.
    most: usize,
    size: fn(&T) -> usize,
}

impl<P: Eq + Hash + Clone, T> Shared<P, T> {
    fn held(&self) -> std::sync::MutexGuard<'_, Held<P, T>> {
        // A reader that panicked left it whole: every change to it is one insert.
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self, place: P, thing: T) {
        let mut held = self.held();
        if held.held > self.most {
            // What's on screen is asked for again at once.
            held.things.clear();
            held.held = 0;
        }
        held.held += (self.size)(&thing);
        held.reading = None;
        held.things.insert(place, thing);
        drop(held);
        self.arrived.fetch_add(1, Ordering::Relaxed);
    }

    /// The thing asked for last, once there is one; none when closed.
    fn next(&self) -> Option<P> {
        let mut held = self.held();
        loop {
            if held.closed {
                return None;
            }
            if let Some(place) = held.wanted.pop_back() {
                held.reading = Some(place.clone());
                return Some(place);
            }
            held = self.woken.wait(held).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

type Reader<P, T> = Box<dyn FnMut(&P) -> T>;

pub struct Shelf<P: Eq + Hash + Clone, T> {
    shared: Arc<Shared<P, T>>,
    /// Read where it's asked for: nowhere to run a thread (a browser).
    here: Option<Reader<P, T>>,
}

impl<P: Eq + Hash + Clone + Send + 'static, T: Clone + Send + 'static> Shelf<P, T> {
    /// Kept up to `most`, each thing counted as `size` says; `reader` makes
    /// what reads them, where it's read.
    pub fn new<R: FnMut(&P) -> T + 'static>(
        name: &str,
        most: usize,
        size: fn(&T) -> usize,
        reader: impl Fn() -> R + Clone + Send + 'static,
    ) -> Shelf<P, T> {
        let shared = Arc::new(Shared {
            held: Mutex::new(Held {
                things: HashMap::new(),
                held: 0,
                wanted: VecDeque::new(),
                reading: None,
                closed: false,
            }),
            woken: Condvar::new(),
            arrived: AtomicU64::new(0),
            most,
            size,
        });
        let started = {
            let (shared, reader) = (shared.clone(), reader.clone());
            std::thread::Builder::new().name(name.to_owned()).spawn(move || {
                let mut read = reader();
                while let Some(place) = shared.next() {
                    let thing = read(&place);
                    shared.keep(place, thing);
                }
            })
        };
        let here = started.is_err().then(|| Box::new(reader()) as Reader<P, T>);
        Shelf { shared, here }
    }

    /// Counts up as things arrive.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        self.shared.arrived.load(Ordering::Relaxed)
    }

    /// What's at `place`: `Err` while it's on its way (now asked for).
    pub fn get(&mut self, place: &P) -> Result<T, Waiting> {
        let mut held = self.shared.held();
        if let Some(thing) = held.things.get(place) {
            return Ok(thing.clone());
        }
        if let Some(read) = &mut self.here {
            drop(held);
            let thing = read(place);
            self.shared.keep(place.clone(), thing.clone());
            return Ok(thing);
        }
        if held.reading.as_ref() != Some(place) && !held.wanted.contains(place) {
            if held.wanted.len() >= WAITING {
                held.wanted.pop_front();
            }
            held.wanted.push_back(place.clone());
            drop(held);
            self.shared.woken.notify_one();
        }
        Err(Waiting)
    }
}

/// Asked for, not here yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting;

impl<P: Eq + Hash + Clone, T> Drop for Shelf<P, T> {
    fn drop(&mut self) {
        self.shared.held().closed = true;
        self.shared.woken.notify_all();
    }
}
