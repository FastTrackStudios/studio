//! The stretch engines the warp voices can run: the ones linked into the
//! engine (stretch-pv, stretch-wsola, stretch-windowed), then any
//! registered from a library
//! (`stretch_abi::host::LoadedPlugin`: Rubber Band, a third party's).
//!
//! Every engine is a `stretch_abi::Engine`, whichever way it arrived, and
//! is named here by its slot ([`EngineId`]), so the audio thread compares
//! small numbers and never looks an engine up. Looking one up (to make a
//! voice) takes a lock: the pool's refill thread does it, and an offline
//! render.

use std::sync::{Arc, OnceLock, RwLock};

use daw_proto::StretchMode;
use stretch_abi::Engine;

/// The most engines there can be, the built-in ones included.
pub(crate) const MAX_ENGINES: usize = 16;

/// An engine, by its slot in the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EngineId(u8);

impl EngineId {
    /// stretch-pv: the phase vocoder, identity phase locking and onset
    /// resets, no latency. The default.
    pub(crate) const PHASE_VOCODER: Self = Self(0);
    /// stretch-wsola: time-domain WSOLA. Linked and registered, but not
    /// chosen by any stretch mode yet: its voice allocates in `render` and
    /// restarts WSOLA every block, so it is not realtime-safe.
    pub(crate) const WSOLA: Self = Self(1);
    /// stretch-windowed: WDL's simple windowed shifter (REAPER's "Simple
    /// windowed"), cheap and of low latency. Linked and registered; no
    /// stretch mode names it yet (daw-proto's `StretchMode` has no "fast"
    /// mode to map it to).
    pub(crate) const WINDOWED: Self = Self(2);

    /// The engine a take's stretch mode plays it with.
    pub(crate) const fn for_mode(mode: StretchMode) -> Self {
        match mode {
            StretchMode::ProjectDefault
            | StretchMode::Balanced
            | StretchMode::Tonal
            | StretchMode::Transient
            | StretchMode::NoPreEcho => Self::PHASE_VOCODER,
        }
    }

    /// The engine in slot `slot`.
    pub(crate) const fn from_slot(slot: u8) -> Self {
        Self(slot)
    }

    /// Its slot: what a snapshot's fingerprint hashes.
    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }
}

type Slots = Vec<Option<Arc<Engine>>>;

fn catalogue() -> &'static RwLock<Slots> {
    static CATALOGUE: OnceLock<RwLock<Slots>> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let linked = [
            (EngineId::PHASE_VOCODER, stretch_pv::vtable()),
            (EngineId::WSOLA, stretch_wsola::vtable()),
            (EngineId::WINDOWED, stretch_windowed::vtable()),
        ];
        let mut slots: Slots = Vec::with_capacity(MAX_ENGINES);
        for (id, vtable) in linked {
            // SAFETY: the linked engines implement the ABI, their strings
            // are static and their vtables live as long as the program.
            #[allow(unsafe_code)]
            let engine = unsafe { Engine::from_static(vtable) };
            let engine = engine
                .inspect_err(
                    |error| tracing::warn!(%error, slot = id.index(), "warp: engine refused"),
                )
                .ok();
            debug_assert_eq!(slots.len(), id.index());
            slots.push(engine);
        }
        RwLock::new(slots)
    })
}

/// The engine in slot `id`, to make a voice of. Takes a lock: never on the
/// audio thread.
pub(crate) fn get(id: EngineId) -> Option<Arc<Engine>> {
    let slots = catalogue().read().ok()?;
    slots.get(id.index()).cloned().flatten()
}

/// Adds `engine` (one loaded from a library) and returns its slot. An
/// engine with the same id string replaces the one there (its voices
/// already made play on). `None` when every slot is taken.
pub(crate) fn register(engine: Arc<Engine>) -> Option<EngineId> {
    let mut slots = catalogue().write().ok()?;
    let same = slots.iter().position(|s| {
        s.as_ref()
            .is_some_and(|e| e.metadata().id == engine.metadata().id)
    });
    let index = match same {
        Some(i) => i,
        None if slots.len() < MAX_ENGINES => {
            slots.push(None);
            slots.len() - 1
        }
        None => return None,
    };
    let id = EngineId(u8::try_from(index).ok()?);
    if let Some(slot) = slots.get_mut(index) {
        *slot = Some(engine);
    }
    Some(id)
}

/// The slot of the engine whose id string is `id` (`"fts.stretch.pv"`).
pub(crate) fn find(id: &str) -> Option<EngineId> {
    let slots = catalogue().read().ok()?;
    let index = slots
        .iter()
        .position(|s| s.as_ref().is_some_and(|e| e.metadata().id == id))?;
    u8::try_from(index).ok().map(EngineId)
}
