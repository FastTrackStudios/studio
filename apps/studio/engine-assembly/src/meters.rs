//! The strips' levels, for whoever shows them: a mixer's meters, a control
//! surface's. Each strip has a meter in the graph after its fader
//! (`strip-meter`, placed by `project-graph`); [`Meters`] holds their
//! controllers and reads them at the reader's pace. Clone it and keep it:
//! reading takes a read lock for as long as it copies the readings, never
//! the engine's, and never waits on the audio thread.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use mixer::Levels;
use strip_meter::StripMeterController;
use track::TrackId;

use crate::elsewhere::Elsewhere;

/// Every strip's meter: the master's and each track's.
#[derive(Clone, Default)]
pub struct Meters {
    bank: Arc<RwLock<Bank>>,
    /// How many times the master was measured afresh.
    afresh: Arc<AtomicU64>,
    /// Asked first: the song may be on another machine, its meters there.
    elsewhere: Arc<Elsewhere>,
}

#[derive(Default)]
struct Bank {
    master: Option<StripMeterController>,
    tracks: BTreeMap<TrackId, StripMeterController>,
}

/// One reading of the whole mix.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MixLevels {
    pub master: Levels,
    /// Each track's, in track id order.
    pub tracks: Vec<(TrackId, Levels)>,
}

impl Meters {
    /// This engine's, or while the song is `elsewhere` those there.
    pub(crate) fn of(elsewhere: Arc<Elsewhere>) -> Meters {
        Meters {
            elsewhere,
            ..Meters::default()
        }
    }

    /// Every strip's levels now.
    #[must_use]
    pub fn levels(&self) -> MixLevels {
        if let Some(there) = self.elsewhere.levels() {
            return there;
        }
        let bank = self.bank.read().unwrap_or_else(PoisonError::into_inner);
        MixLevels {
            master: bank.master.as_ref().map(StripMeterController::levels).unwrap_or_default(),
            tracks: bank.tracks.iter().map(|(id, meter)| (*id, meter.levels())).collect(),
        }
    }

    /// Track `id`'s levels now; `None` for a track the engine hasn't (yet).
    #[must_use]
    pub fn track(&self, id: TrackId) -> Option<Levels> {
        if let Some(there) = self.elsewhere.meters(|meters| meters.tracks.get(&id).copied()) {
            return there;
        }
        self.bank
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .tracks
            .get(&id)
            .map(StripMeterController::levels)
    }

    /// The master's levels now.
    #[must_use]
    pub fn master(&self) -> Levels {
        if let Some(there) = self.elsewhere.meters(|meters| meters.master) {
            return there;
        }
        self.bank
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .master
            .as_ref()
            .map(StripMeterController::levels)
            .unwrap_or_default()
    }

    /// The master's loudness, true peak and clips measured afresh.
    pub fn measure_master_afresh(&self) {
        self.elsewhere.measure_afresh();
        if let Some(master) = &self.bank.read().unwrap_or_else(PoisonError::into_inner).master {
            master.measure_afresh();
        }
        self.afresh.fetch_add(1, Ordering::Relaxed);
    }

    /// How many times [`measure_master_afresh`](Self::measure_master_afresh)
    /// was asked, by anyone: one who keeps what was heard forgets it then.
    #[must_use]
    pub fn measured_afresh(&self) -> u64 {
        self.afresh.load(Ordering::Relaxed)
    }

    /// The master hears a reference in the mix's place, or the mix again.
    pub(crate) fn measure_master_aside(&self, aside: bool) {
        if let Some(master) = &self.bank.read().unwrap_or_else(PoisonError::into_inner).master {
            master.measure_aside(aside);
        }
    }

    pub(crate) fn set_master(&self, meter: StripMeterController) {
        self.bank.write().unwrap_or_else(PoisonError::into_inner).master = Some(meter);
    }

    pub(crate) fn insert(&self, track: TrackId, meter: StripMeterController) {
        self.bank
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .tracks
            .insert(track, meter);
    }

    pub(crate) fn remove(&self, track: TrackId) {
        self.bank.write().unwrap_or_else(PoisonError::into_inner).tracks.remove(&track);
    }
}
