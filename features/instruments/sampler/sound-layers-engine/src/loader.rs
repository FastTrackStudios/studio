//! Loading beside whoever asks for it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use sound_layers::Instrument;

use crate::{SoundLayersController, Trouble};

/// Told what couldn't be loaded, each time an instrument is in.
pub type Tell = Box<dyn Fn(&[Trouble]) + Send + Sync>;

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
        if next.over { None } else { next.instrument.take() }
    }

    /// The player had no room for `instrument`: it waits, unless a newer one
    /// has come.
    fn put_back(&self, instrument: Instrument) {
        let mut next = self.next();
        next.instrument.get_or_insert(instrument);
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
                    Ok(troubles) => tell(&troubles),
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
