//! Effect tails at a start: at a seek, Signal's rig (its delays, its
//! reverbs) is rebuilt as a play-through would have it there, ringing with
//! what was played before.
//!
//! A [`Replayer`] holds a bank of the patch (sharing the sample cache) and
//! a scheduler of its own. Asked for the rig at frame `to`, it builds the
//! rig fresh and plays the sampler's output from `from` to `to` through it,
//! the timeline's patch switches in place, its sound discarded. The sampler
//! renders any stretch exactly (its determinism contract), and the rig plays
//! through [`Rig::play`], the plug-in's own step, so:
//!
//! - **from the song's start** (offline, a bounce: no deadline) the rig at
//!   `to` is the play-through's, sample for sample;
//! - **from `to` − [`signal::TAIL_SECONDS`]** (live) it holds everything
//!   still ringing, to well below hearing (a tail never decays to exactly
//!   zero), for seconds of work, not the song's.
//!
//! It runs on a thread of its own ([`Worker`]): the audio thread posts a
//! request (two `Arc`s and two numbers, no allocation) and takes the rig
//! back when it's built. Turned off ([`EffectTails::Off`]), nothing is
//! replayed, as before: at a seek the rig rings on with whatever it held.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread::Thread;

use sampler_bank::{BlockTransport, RealtimeScheduler, SamplerBank, Schedule};
use sampler_dsp::engine::voice::Voice;
use signal::Patches;

use crate::rig::{Rig, Switches};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the rig's effects start ringing at a start inside their tails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectTails {
    /// Replayed: a start inside a delay's or a reverb's tail hears it.
    #[default]
    On,
    /// Nothing replayed: at a start the rig rings on with whatever it
    /// held (empty on the first).
    Off,
}

impl EffectTails {
    /// From a patch file's or the saved state's word (`on`, `off`).
    #[must_use]
    pub fn parse(word: &str) -> Option<EffectTails> {
        match word.trim().to_ascii_lowercase().as_str() {
            "on" | "true" | "yes" => Some(EffectTails::On),
            "off" | "false" | "no" => Some(EffectTails::Off),
            _ => None,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            EffectTails::On => "on",
            EffectTails::Off => "off",
        }
    }
}

/// Rebuilds the rig as a play-through would have it at a frame.
pub struct Replayer {
    patches: Patches,
    id: String,
    rate: u32,
    max_block: usize,
    bank: SamplerBank,
    scheduler: RealtimeScheduler,
    buffer: Vec<f32>,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Replayer {
    /// A replayer of `patches` after instrument `id` of `bank` (a bank of
    /// its own, sharing the sample cache), in blocks of at most `max_block`
    /// (the plug-in's: the rig is run in the same pieces).
    #[must_use]
    pub fn new(patches: Patches, id: &str, bank: SamplerBank, rate: u32, max_block: usize) -> Replayer {
        let max_block = max_block.max(1);
        Replayer {
            patches,
            id: id.to_owned(),
            rate,
            max_block,
            bank,
            scheduler: RealtimeScheduler::new(id),
            buffer: vec![0.0; max_block * 2],
            left: vec![0.0; max_block],
            right: vec![0.0; max_block],
        }
    }

    /// The rig at frame `to`: built fresh, the sampler's output from `from`
    /// to `to` played through it (switches in place, `opening` before the
    /// first), discarded. `block`
    /// lays the pieces where the plug-in's blocks fell (multiples of it from
    /// 0), so the rig runs over the same pieces a play-through did.
    ///
    /// # Errors
    ///
    /// When the rig doesn't build.
    pub fn rig_at(
        &mut self,
        schedule: &Arc<Schedule>,
        (switches, opening): (&Switches, usize),
        from: i64,
        to: i64,
        block: usize,
    ) -> Result<Rig, String> {
        let mut rig = Rig::build(&self.patches, self.rate as f32, self.max_block)?;
        rig.open_on(opening);
        let block = block.clamp(1, self.max_block) as i64;
        // From a block's edge at or before `from`.
        let from = (from.clamp(0, to.max(0)) / block) * block;
        rig.place_at(from, switches);
        // A fresh scheduler: entering the schedule at `from` rebuilds the
        // sampler's voices there exactly.
        self.scheduler = RealtimeScheduler::new(self.id.clone());
        self.scheduler.set_schedule(Some(Arc::clone(schedule)));
        let mut pos = from;
        while pos < to {
            let frames = usize::try_from((to - pos).min(block - pos % block)).unwrap_or(1);
            let t = BlockTransport {
                playing: true,
                pos_frame: pos,
                tempo_bpm: None,
            };
            let out = &mut self.buffer[..frames * 2];
            self.scheduler.process_block(&mut self.bank, &t, out);
            for (i, [l, r]) in out.as_chunks::<2>().0.iter().enumerate() {
                self.left[i] = *l;
                self.right[i] = *r;
            }
            rig.play(&mut self.left[..frames], &mut self.right[..frames], pos, switches);
            pos += frames as i64;
        }
        Ok(rig)
    }
}

/// What the audio thread let go of, kept to be freed by another thread (a
/// rig is megabytes of delay lines and captures).
pub struct Left {
    pub rigs: Vec<Rig>,
    pub workers: Vec<Arc<Worker>>,
    /// The sampler's voices that ended.
    pub voices: Vec<Voice>,
}

impl Left {
    /// The most kept of each: the room is made here, never by the audio
    /// thread.
    const MOST: usize = 8;
    /// A chord's end under the pedal, a few times over (a voice is about
    /// 10 KB).
    const VOICES: usize = 256;

    #[must_use]
    pub fn new() -> Left {
        Left {
            rigs: Vec::with_capacity(Self::MOST),
            workers: Vec::with_capacity(Self::MOST),
            voices: Vec::with_capacity(Self::VOICES),
        }
    }

    /// Whether a rig, the one fading out under it and its worker fit.
    #[must_use]
    pub fn has_room(&self) -> bool {
        self.rigs.len() + 2 <= Self::MOST && self.workers.len() < Self::MOST
    }

    /// Take a finished voice to be freed (the audio thread); with no room it
    /// ends here.
    pub fn take_voice(&mut self, voice: Voice) {
        if self.voices.len() < Self::VOICES {
            self.voices.push(voice);
        }
    }

    /// Take `rig` to be freed (the audio thread), or give it back: no room,
    /// or it's being emptied this very moment.
    pub fn take(left: &Mutex<Left>, rig: Rig) -> Option<Rig> {
        match left.try_lock() {
            Ok(mut left) if left.rigs.len() < Self::MOST => {
                left.rigs.push(rig);
                None
            }
            _ => Some(rig),
        }
    }

    /// Free it all (any other thread). Taken out first: the audio thread
    /// finds the lock free while they're dropped.
    pub fn free(left: &Mutex<Left>) {
        let mut kept = lock(left);
        let rigs: Vec<Rig> = kept.rigs.drain(..).collect();
        let workers: Vec<Arc<Worker>> = kept.workers.drain(..).collect();
        let voices: Vec<Voice> = kept.voices.drain(..).collect();
        drop(kept);
        drop((rigs, workers, voices));
    }
}

impl Default for Left {
    fn default() -> Self {
        Self::new()
    }
}

/// A replay asked for: the rig at `to`, replayed from `from`.
struct Request {
    schedule: Arc<Schedule>,
    switches: Arc<Switches>,
    /// The patch before the first of them.
    opening: usize,
    from: i64,
    to: i64,
    block: usize,
}

/// The replay thread and its hand-over slots.
pub struct Worker {
    asked: Arc<Mutex<Option<Request>>>,
    built: Arc<Mutex<Option<(i64, Rig)>>>,
    quit: Arc<AtomicBool>,
    thread: Thread,
}

impl Worker {
    /// A thread replaying with `replayer`, which frees what's in `left`
    /// each time it's woken.
    ///
    /// # Errors
    ///
    /// When the thread can't start.
    pub fn start(mut replayer: Replayer, left: Weak<Mutex<Left>>) -> std::io::Result<Worker> {
        let asked: Arc<Mutex<Option<Request>>> = Arc::default();
        let built: Arc<Mutex<Option<(i64, Rig)>>> = Arc::default();
        let quit = Arc::new(AtomicBool::new(false));
        let (take, give, stop) = (Arc::clone(&asked), Arc::clone(&built), Arc::clone(&quit));
        let join = std::thread::Builder::new().name("signal-clap-rig-replay".into()).spawn(move || {
            while !stop.load(Ordering::Acquire) {
                // Not kept: what was let go of may hold this very worker.
                if let Some(left) = left.upgrade() {
                    Left::free(&left);
                }
                let request = lock(&take).take();
                let Some(request) = request else {
                    std::thread::park();
                    continue;
                };
                match replayer.rig_at(
                    &request.schedule,
                    (&request.switches, request.opening),
                    request.from,
                    request.to,
                    request.block,
                ) {
                    Ok(rig) => {
                        // A rig not taken yet is freed here, on this thread.
                        let old = lock(&give).replace((request.to, rig));
                        drop(old);
                    }
                    Err(e) => tracing::warn!(error = %e, "the rig didn't replay"),
                }
            }
        })?;
        Ok(Worker {
            asked,
            built,
            quit,
            thread: join.thread().clone(),
        })
    }

    /// Ask for the rig at `to`, replayed from `from` in pieces of `block`
    /// (the audio thread: it moves `Arc`s in and wakes the thread; with the
    /// slot busy this very moment, false: ask again next block).
    pub fn ask(&self, schedule: &Arc<Schedule>, (switches, opening): (&Arc<Switches>, usize), from: i64, to: i64, block: usize) -> bool {
        let Ok(mut slot) = self.asked.try_lock() else { return false };
        // A request replaced unread lets go of its `Arc`s only (the
        // annotator holds what they point at).
        *slot = Some(Request {
            schedule: Arc::clone(schedule),
            switches: Arc::clone(switches),
            opening,
            from,
            to,
            block,
        });
        drop(slot);
        self.thread.unpark();
        true
    }

    /// The rig built for frame `to`, if it's ready (any thread).
    pub fn take(&self, to: i64) -> Option<Rig> {
        let mut slot = self.built.try_lock().ok()?;
        if slot.as_ref().is_some_and(|(at, _)| *at == to) {
            slot.take().map(|(_, rig)| rig)
        } else {
            None
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        self.thread.unpark();
    }
}
