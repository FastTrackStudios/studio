//! The warp engine: an item played at any speed and any pitch, in real
//! time — REAPER's model, not Ableton's. A take carries a play rate, a
//! pitch and its stretch markers; nothing is rendered to a file. While
//! the song plays, each item whose speed differs from its source's — its
//! own play rate, a stretch between its markers, the transport's rate —
//! reads its source through a time-stretch engine that keeps the pitch (or
//! moves it by the take's pitch alone).
//!
//! - **Replaceable engines.** Every algorithm is a `stretch-abi` engine
//!   ([`engines`]): the phase vocoder and WSOLA linked in, others loaded
//!   from a library at run time (Rubber Band, a third party's). An engine
//!   pulls its input from a [`Source`] and is asked for output frames at a
//!   ratio and a transposition; nothing else of it is known here. A take's
//!   [`StretchMode`](daw_proto::StretchMode) chooses one
//!   ([`EngineId::for_mode`]).
//! - **The map leads, the engine follows.** Each chunk of a block the
//!   mixer asks where in the source the chunk's ends play (offset, play
//!   rate, markers, transport rate) and runs the engine at the ratio that
//!   lands it there — so a ratio an engine applies a hop late never adds up
//!   to drift. Where the voice is far from the map (a locate, a loop, a
//!   render ahead starting again) it seeks.
//! - **Nothing allocates on the audio thread.** A voice is made (the
//!   engine's `create`, which may allocate) only on a [`Pool`]'s refill
//!   thread, or by an offline render; the renderer takes spares with a
//!   `try_lock` and gives them back ([`Voices`]). A pool run dry plays the
//!   item varispeed for the block (its pitch with its speed, as before) and
//!   asks for more.

pub(crate) mod engines;
pub(crate) mod varispeed;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use daw_proto::StretchMode;

pub(crate) use engines::EngineId;

/// What a voice is: a stretch engine's (the pitch kept), or varispeed's
/// sinc resampler (the pitch moving with the speed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Stretch(EngineId),
    Varispeed,
}

/// Every kind there can be: each engine slot, then varispeed.
const KINDS: usize = engines::MAX_ENGINES + 1;

impl Kind {
    /// Its place in the pool's per-kind counts.
    const fn slot(self) -> usize {
        match self {
            Self::Stretch(id) => id.index(),
            Self::Varispeed => engines::MAX_ENGINES,
        }
    }

    const fn from_slot(slot: usize) -> Option<Self> {
        if slot == engines::MAX_ENGINES {
            Some(Self::Varispeed)
        } else if slot < engines::MAX_ENGINES {
            Some(Self::Stretch(EngineId::from_slot(slot as u8)))
        } else {
            None
        }
    }

    /// The spares a pool keeps of it before any is asked for: the default
    /// engine's, and varispeed's (every item at another rate than its
    /// source's needs one).
    fn spares(self) -> usize {
        match self {
            Self::Stretch(id) if id == EngineId::PHASE_VOCODER => SPARE,
            Self::Stretch(_) => 0,
            Self::Varispeed => SPARE_VARISPEED,
        }
    }
}

enum Body {
    Stretch(stretch_abi::Voice),
    Varispeed(Box<varispeed::Varispeed>),
}

/// Where an engine reads its input: any stretch of the source's frames, by
/// index — zeros where the source has nothing.
pub(crate) trait Source {
    /// Fill `left` and `right` with frames `start .. start + left.len()`.
    fn read(&mut self, start: i64, left: &mut [f32], right: &mut [f32]);
}

/// A warp [`Source`] as the stretch ABI's.
struct Bridge<'a>(&'a mut dyn Source);

impl stretch_abi::AudioSource for Bridge<'_> {
    fn read(&mut self, start_frame: i64, left: &mut [f32], right: &mut [f32]) {
        self.0.read(start_frame, left, right);
    }
}

/// Whether a take with `mode` has its markers rendered once, through
/// `stretch_render` — each hit's
/// attack kept sample-exact, the drum editor's — rather than read through
/// them here. Either way a rate or pitch on top plays through a voice.
pub(crate) const fn renders_markers(mode: StretchMode) -> bool {
    matches!(mode, StretchMode::ProjectDefault | StretchMode::Transient)
}

/// The longest run one algorithm call covers, output frames: a block is
/// cut into chunks this long so the ratio follows the map closely.
pub(crate) const CHUNK: usize = 256;

/// How far (seconds of source) a voice may be from where the map says
/// before it seeks rather than catching up.
pub(crate) const SEEK_AFTER: f64 = 0.05;

/// The spread of the stretch voices' lead-ins, output frames: an engine's
/// heavy work comes once a hop (the phase vocoder's FFT frame, 1024 frames
/// at 48 kHz) counted from its seek, so voices that seek together would do
/// it in the same block every hop. Each seeks a lead-in of its own early
/// (its item's key, hashed, modulo this) and throws the lead-in away: its
/// output still starts on the map, its hops fall elsewhere.
pub(crate) const STAGGER: usize = 1024;

/// Item `key`'s lead-in: well mixed, so neighbouring keys spread.
pub(crate) const fn lead_in(key: u64) -> usize {
    // splitmix64's finaliser.
    let mut z = key.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z % STAGGER as u64) as usize
}

/// One voice, playing one item.
pub(crate) struct Voice {
    kind: Kind,
    body: Body,
    /// The input frame the next output frame plays; `None`: seek first.
    pub(crate) at: Option<f64>,
    /// Output frames its seeks lead in by ([`STAGGER`]): its item's.
    lead: usize,
    pub(crate) left: Vec<f32>,
    pub(crate) right: Vec<f32>,
}

impl Voice {
    /// A voice of `kind`, every buffer it needs made now: off the audio
    /// thread. `None` when there is no such engine or it made none.
    fn new(kind: Kind, sample_rate: u32) -> Option<Box<Self>> {
        let body = match kind {
            Kind::Stretch(id) => Body::Stretch(
                engines::get(id)?
                    .create_voice(f64::from(sample_rate.max(1)))
                    .inspect_err(|error| {
                        tracing::warn!(%error, engine = id.index(), "warp: no voice");
                    })
                    .ok()?,
            ),
            Kind::Varispeed => Body::Varispeed(varispeed::Varispeed::new()),
        };
        Some(Box::new(Self {
            kind,
            body,
            at: None,
            lead: 0,
            left: vec![0.0; CHUNK],
            right: vec![0.0; CHUNK],
        }))
    }

    /// `frames` (at most [`CHUNK`]) output frames into
    /// [`left`](Self::left) / [`right`](Self::right), the first played at
    /// input frame `from` and the frame after the last at `to`: seeks
    /// when the voice is elsewhere, else runs at the ratio that lands it
    /// on `to`. A varispeed voice ignores `transpose`: its pitch is in the
    /// map (`from`, `to`) already.
    pub(crate) fn play(
        &mut self,
        frames: usize,
        from: f64,
        to: f64,
        transpose: f32,
        far: f64,
        source: &mut dyn Source,
    ) {
        let frames = frames.min(CHUNK);
        if frames == 0 {
            return;
        }
        let n = frames as f64;
        let nominal = ((to - from) / n).max(0.0);
        // Where the voice is, if it can catch the map up from there within
        // the chunk at a sane speed (half to twice the map's). Else it
        // seeks: a locate, a loop, a render going back to an edit's cut.
        let near = self.at.filter(|&at| {
            let catch_up = (to - at) / n;
            (at - from).abs() <= far && catch_up >= 0.5 * nominal && catch_up <= 2.0 * nominal
        });
        let engine = match &mut self.body {
            Body::Stretch(engine) => engine,
            Body::Varispeed(vari) => {
                let (left, right) = (&mut self.left[..frames], &mut self.right[..frames]);
                let at = vari.play(frames, from, to, near, far, source, left, right);
                self.at = Some(at);
                return;
            }
        };
        // The ABI speaks semitones; `transpose` is a frequency ratio.
        let semitones = (12.0 * f64::from(transpose.max(f32::MIN_POSITIVE)).log2()) as f32;
        let mut source = Bridge(source);
        let at = match near {
            Some(at) => at,
            None => {
                // Lead in by this voice's own stretch, thrown away: the
                // output starts at `from`, its hops off the others'.
                let lead = if nominal > 0.0 { self.lead } else { 0 };
                engine.seek(
                    (lead as f64).mul_add(-nominal, from),
                    nominal,
                    semitones,
                    &mut source,
                );
                let mut left_to_lead = lead;
                while left_to_lead > 0 {
                    let k = left_to_lead.min(CHUNK);
                    let (l, r) = (&mut self.left[..k], &mut self.right[..k]);
                    engine.render(l, r, nominal, semitones, &mut source);
                    left_to_lead -= k;
                }
                from
            }
        };
        let ratio = ((to - at) / n).max(0.0);
        let (left, right) = (&mut self.left[..frames], &mut self.right[..frames]);
        engine.render(left, right, ratio, semitones, &mut source);
        self.at = Some(ratio.mul_add(n, at));
    }

    /// Whether it plays varispeed (its pitch with its speed).
    pub(crate) const fn is_varispeed(&self) -> bool {
        matches!(self.kind, Kind::Varispeed)
    }
}

/// The voices a pool keeps spare of the default engine and of varispeed,
/// and the most it holds.
const SPARE: usize = 8;
const SPARE_VARISPEED: usize = 32;
const CAPACITY: usize = 256;

/// Spare voices, made on a thread of their own and handed to renderers.
pub(crate) struct Pool {
    sample_rate: u32,
    free: Mutex<Vec<Box<Voice>>>,
    /// Per kind: voices asked for and not there since the last refill.
    missed: [AtomicUsize; KINDS],
    /// Per kind: whether a voice of it was ever asked for (spares are kept
    /// for those, and for the defaults).
    asked: [AtomicBool; KINDS],
    refill: OnceLock<std::thread::Thread>,
    stopped: AtomicBool,
}

impl Pool {
    pub(crate) fn new(sample_rate: u32) -> Arc<Self> {
        Arc::new(Self {
            sample_rate,
            free: Mutex::new(Vec::with_capacity(CAPACITY)),
            missed: [const { AtomicUsize::new(0) }; KINDS],
            asked: [const { AtomicBool::new(false) }; KINDS],
            refill: OnceLock::new(),
            stopped: AtomicBool::new(false),
        })
    }

    /// Keep spare voices made on a thread of the pool's own — for a
    /// realtime renderer, which may not make one. Fills the pool first.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn start_refill(self: &Arc<Self>) {
        if self.refill.get().is_some() {
            return;
        }
        self.fill();
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("warp-voices".into())
            .spawn(move || {
                loop {
                    std::thread::park_timeout(std::time::Duration::from_secs(1));
                    let Some(pool) = weak.upgrade() else { return };
                    if pool.stopped.load(Ordering::Acquire) {
                        return;
                    }
                    pool.fill();
                }
            });
        match spawned {
            Ok(handle) => {
                let _ = self.refill.set(handle.thread().clone());
            }
            Err(error) => tracing::warn!(%error, "warp: no voice refill thread"),
        }
    }

    /// Top the spare voices up, per kind in use: its spares, or [`SPARE`]
    /// once asked for, and twice what was missed. Makes them outside the
    /// lock.
    fn fill(&self) {
        for slot in 0..KINDS {
            let Some(kind) = Kind::from_slot(slot) else {
                continue;
            };
            let missed = self.missed[slot].swap(0, Ordering::AcqRel);
            let base = if self.asked[slot].load(Ordering::Acquire) {
                kind.spares().max(SPARE)
            } else {
                kind.spares()
            };
            if base == 0 {
                continue;
            }
            let have = self
                .free
                .lock()
                .map_or(0, |f| f.iter().filter(|v| v.kind == kind).count());
            let want = base.saturating_add(missed.saturating_mul(2)).min(CAPACITY);
            if have >= want {
                continue;
            }
            let made: Vec<_> = (have..want)
                .map_while(|_| Voice::new(kind, self.sample_rate))
                .collect();
            if let Ok(mut free) = self.free.lock() {
                let room = CAPACITY.saturating_sub(free.len());
                free.extend(made.into_iter().take(room));
            }
        }
    }

    /// A spare voice of `kind`, from the audio thread: never waits and
    /// never allocates. `None` (and more asked for) when there is none.
    fn take(&self, kind: Kind) -> Option<Box<Voice>> {
        if let Ok(mut free) = self.free.try_lock()
            && let Some(i) = free.iter().rposition(|v| v.kind == kind)
        {
            return Some(free.swap_remove(i));
        }
        if let (Some(missed), Some(asked)) =
            (self.missed.get(kind.slot()), self.asked.get(kind.slot()))
        {
            missed.fetch_add(1, Ordering::AcqRel);
            asked.store(true, Ordering::Release);
        }
        if let Some(thread) = self.refill.get() {
            thread.unpark();
        }
        None
    }

    /// A voice made now, off the audio thread — an offline render's.
    fn make(&self, kind: Kind) -> Option<Box<Voice>> {
        self.take(kind)
            .or_else(|| Voice::new(kind, self.sample_rate))
    }

    /// `voice` back, if there is room without allocating; `Err` with it
    /// when not, for the caller to keep.
    fn give(&self, mut voice: Box<Voice>) -> Result<(), Box<Voice>> {
        voice.at = None;
        match self.free.try_lock() {
            Ok(mut free) if free.len() < free.capacity() => {
                free.push(voice);
                Ok(())
            }
            _ => Err(voice),
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(thread) = self.refill.get() {
            thread.unpark();
        }
    }
}

struct Slot {
    key: u64,
    voice: Box<Voice>,
    used: u64,
}

/// One renderer's voices, by item: kept from block to block while the
/// item plays, given back to the pool the first block it does not.
pub(crate) struct Voices {
    slots: Vec<Slot>,
    block: u64,
}

impl Default for Voices {
    fn default() -> Self {
        Self {
            slots: Vec::with_capacity(CAPACITY),
            block: 0,
        }
    }
}

impl Voices {
    /// A new block begins.
    pub(crate) fn begin(&mut self) {
        self.block = self.block.wrapping_add(1);
    }

    /// The voice of `kind` playing item `key` — its own from last block, or
    /// one from `pool` (made there and then when `offline`). `None` when the
    /// pool has none to spare.
    pub(crate) fn voice(
        &mut self,
        key: u64,
        kind: Kind,
        pool: &Pool,
        offline: bool,
    ) -> Option<&mut Voice> {
        let block = self.block;
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.key == key && s.voice.kind == kind)
        {
            let slot = &mut self.slots[i];
            slot.used = block;
            return Some(&mut slot.voice);
        }
        if self.slots.len() >= self.slots.capacity() {
            return None;
        }
        let mut voice = if offline {
            pool.make(kind)?
        } else {
            pool.take(kind)?
        };
        voice.lead = lead_in(key);
        self.slots.push(Slot {
            key,
            voice,
            used: block,
        });
        self.slots.last_mut().map(|s| &mut *s.voice)
    }

    /// The block is done: voices no item played in it go back to `pool`.
    pub(crate) fn end(&mut self, pool: &Pool) {
        let block = self.block;
        let mut i = 0;
        while i < self.slots.len() {
            if self.slots[i].used == block {
                i += 1;
                continue;
            }
            let slot = self.slots.swap_remove(i);
            if let Err(voice) = pool.give(slot.voice) {
                // No room: kept, idle, until there is.
                self.slots.push(Slot {
                    key: u64::MAX,
                    voice,
                    used: block,
                });
                break;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests;
