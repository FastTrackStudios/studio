//! Loading beside whoever asks for it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use sound_layers::Instrument;

use crate::{SoundLayersController, Trouble};

/// How many strikes wait for a load, at most.
const WAITING: usize = 8;

/// Told what couldn't be loaded, each time an instrument is in.
pub type Tell = Box<dyn Fn(&[Trouble]) + Send + Sync>;

/// A key struck by hand, and who is told when the player gets it.
pub(crate) struct Strike {
    pub key: u8,
    pub velocity: u8,
    pub sent: Box<dyn FnOnce() + Send>,
}

impl Strike {
    fn on(self, controller: &SoundLayersController) {
        controller.strike(self.key, self.velocity);
        (self.sent)();
    }
}

/// Hands instruments to a player from a thread of its own, so that nobody
/// waits for a pack to be decoded. The newest instrument wins: one that is
/// overtaken before its turn is never loaded, and the player goes on playing
/// what it has until the next is in.
pub struct Loader {
    shared: Arc<Shared>,
}

struct Shared {
    controller: Arc<SoundLayersController>,
    next: Mutex<Next>,
    changed: Condvar,
}

#[derive(Default)]
struct Next {
    /// What is still to be loaded.
    instrument: Option<Instrument>,
    /// The player had no room for it: wait until it has been collected.
    full: bool,
    /// One is being loaded.
    loading: bool,
    /// Keys struck by hand since then, for the player to hear with what is
    /// being loaded: whoever swaps a sound and strikes it means the new one.
    strikes: Vec<Strike>,
    /// The loader is gone, and so goes its thread.
    over: bool,
}

impl Shared {
    fn next(&self) -> MutexGuard<'_, Next> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next instrument to load, once there is one; `None`: it is over.
    fn wait(&self) -> Option<Instrument> {
        let idle = |next: &mut Next| !next.over && (next.full || next.instrument.is_none());
        let mut next = self.changed.wait_while(self.next(), idle).unwrap_or_else(PoisonError::into_inner);
        if next.over {
            return None;
        }
        next.loading = true;
        next.instrument.take()
    }

    /// What was being loaded is in: the strikes that waited for it are
    /// heard, unless a newer one has come.
    fn loaded(&self) {
        let mut next = self.next();
        next.loading = false;
        if next.instrument.is_none() {
            for strike in next.strikes.drain(..) {
                strike.on(&self.controller);
            }
        }
    }

    /// The player had no room for `instrument`: it waits, unless a newer one
    /// has come.
    fn put_back(&self, instrument: Instrument) {
        let mut next = self.next();
        next.instrument.get_or_insert(instrument);
        next.loading = false;
        next.full = true;
    }
}

impl Loader {
    /// A loader for `controller`'s player.
    ///
    /// # Errors
    ///
    /// When the system gives it no thread.
    pub fn new(controller: Arc<SoundLayersController>, tell: Tell) -> std::io::Result<Loader> {
        let shared = Arc::new(Shared {
            controller,
            next: Mutex::default(),
            changed: Condvar::new(),
        });
        let its = Arc::clone(&shared);
        std::thread::Builder::new().name("sound-layers".into()).spawn(move || {
            while let Some(instrument) = its.wait() {
                match its.controller.play(&instrument) {
                    Ok(troubles) => {
                        its.loaded();
                        tell(&troubles);
                    }
                    Err(_) => its.put_back(instrument),
                }
            }
        })?;
        Ok(Loader { shared })
    }

    /// Play `instrument` as soon as its sounds are loaded.
    pub fn play(&self, instrument: Instrument) {
        self.shared.next().instrument = Some(instrument);
        self.shared.changed.notify_all();
    }

    /// Pass `strike` on: now, or as soon as what is being loaded is in.
    pub(crate) fn strike(&self, strike: Strike) {
        let mut next = self.shared.next();
        if !next.loading && next.instrument.is_none() {
            drop(next);
            strike.on(&self.shared.controller);
        } else if next.strikes.len() < WAITING {
            next.strikes.push(strike);
        }
    }

    /// Free what the player has finished with, and hand it again what it had
    /// no room for. Call it on a timer.
    pub fn collect(&self) {
        self.shared.controller.collect();
        let was_full = std::mem::take(&mut self.shared.next().full);
        if was_full {
            self.shared.changed.notify_all();
        }
    }
}

impl Drop for Loader {
    /// What is being loaded is finished and thrown away, without anyone
    /// waiting for it.
    fn drop(&mut self) {
        self.shared.next().over = true;
        self.shared.changed.notify_all();
    }
}
