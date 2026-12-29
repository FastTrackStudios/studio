//! A player that follows an instrument kept as text: a slot's saved state.

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use sound_layers::{Instrument, Saved, Setting};

use crate::{
    FileError, Loader, Setup, SoundLayers, SoundLayersController, SoundLayersProcessor, file,
    loader::{Strike, Tell},
    plan,
};

/// Who loads: a thread of its own while the song plays on, or whoever hands
/// the text over (an export, which has all the time it needs).
enum Loads {
    Beside(Loader),
    Here {
        controller: Arc<SoundLayersController>,
        tell: Tell,
    },
}

/// The control side of a player whose instrument is kept as text
/// ([`written`]).
pub struct Follower {
    loads: Loads,
    rate: u32,
    /// The latency of the last instrument taken, loaded or not.
    latency: AtomicU32,
}

/// `instrument` as the text a [`Follower`] follows.
///
/// # Errors
///
/// When it isn't an instrument that could be read again.
pub fn written(instrument: &Instrument) -> Result<String, FileError> {
    instrument.check()?;
    Ok(serde_json::to_string(&Saved::new(instrument.clone()))?)
}

impl Follower {
    /// A player on the instrument in `state`; without one it has no parts
    /// yet. `offline`: an export's, which waits for every sound. `tell`
    /// hears what couldn't be loaded.
    ///
    /// # Errors
    ///
    /// When `state` is no instrument, or there is no thread to load it on.
    pub fn new(setup: Setup, state: Option<&str>, offline: bool, tell: Tell) -> Result<(Follower, SoundLayersProcessor), FileError> {
        let rate = setup.rate;
        let first = read(state)?;
        let (controller, mut processor) = SoundLayers::new(setup);
        processor.set_offline(offline);
        let controller = Arc::new(controller);
        let loads = if offline {
            Loads::Here { controller, tell }
        } else {
            Loads::Beside(Loader::new(controller, tell)?)
        };
        let follower = Follower {
            loads,
            rate,
            latency: AtomicU32::new(0),
        };
        // A player nothing was handed yet has room.
        follower.play(first);
        Ok((follower, processor))
    }

    /// Go on with the instrument in `state`: what it keeps of the one before
    /// plays on, and only new sounds are loaded. The newest one taken wins.
    /// `false`: it is no instrument, or there was no room for it (an export
    /// that changed it many times without rendering): nothing has changed.
    pub fn take(&self, state: Option<&str>) -> bool {
        read(state).is_ok_and(|instrument| self.play(instrument))
    }

    fn play(&self, instrument: Instrument) -> bool {
        let latency = plan::lead(&instrument, f64::from(self.rate));
        match &self.loads {
            Loads::Beside(loader) => loader.play(instrument),
            Loads::Here { controller, tell } => match controller.play(&instrument) {
                Ok(troubles) => tell(&troubles),
                Err(_) => return false,
            },
        }
        self.latency.store(latency, Ordering::Relaxed);
        true
    }

    /// Strike `key` by hand, `velocity` hard: with the sounds of the last
    /// instrument taken, as soon as they're loaded. `sent` is called when
    /// it is on its way to the player.
    pub fn strike(&self, key: u8, velocity: u8, sent: Box<dyn FnOnce() + Send>) {
        match &self.loads {
            Loads::Beside(loader) => loader.strike(Strike { key, velocity, sent }),
            Loads::Here { controller, .. } => {
                controller.strike(key, velocity);
                sent();
            }
        }
    }

    /// How many frames late the last instrument taken plays.
    #[must_use]
    pub fn latency(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    /// The most frames late any instrument can play.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        let (earliest, _) = Setting::Shift.range();
        (f64::from(-earliest) * f64::from(self.rate) / 1_000.0).ceil() as u32
    }

    /// Free what the player has finished with. Call it on a timer.
    pub fn collect(&self) {
        match &self.loads {
            Loads::Beside(loader) => loader.collect(),
            Loads::Here { controller, .. } => {
                controller.collect();
            }
        }
    }
}

fn read(state: Option<&str>) -> Result<Instrument, FileError> {
    state.map_or_else(|| Ok(Instrument::default()), |text| file::read(text.as_bytes()))
}
