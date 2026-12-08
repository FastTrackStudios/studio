//! **A processor asleep while it has nothing to do** (old Studio's
//! `plugin_sleep.rs` at `6985ad98f`, CLAP's process status and tail):
//! after every block a processor says what it needs
//! ([`Processor::status`](crate::Processor::status)); before every block
//! its slot asks its [`SleepState`] whether to call it at all. It falls
//! asleep only on a block whose input was exact zeros, with no events in,
//! and whose output was quiet, under one of:
//!
//! - [`Status::Sleep`]: at once.
//! - [`Status::Tail`]: once its input has been silent for its tail plus
//!   its latency; never with an infinite one.
//! - [`Status::ContinueIfNotQuiet`]: once quiet for its latency. Only a
//!   processor whose quiet is honest says it (it says so only once nothing
//!   more can come, its own gaps held); a hosted plug-in's is taken as
//!   [`Status::Continue`] unless it declares so (old `EXT_SLEEP`).
//! - [`Status::Continue`] (every processor's default): never, so one that
//!   never says otherwise runs every block exactly as before.
//!
//! **Quiet** is every output sample at or under [`SILENCE`], -150 dBFS. What
//! a processor put out under that level when it fell asleep is the most a
//! render with sleep differs from one without, at any sample.
//!
//! An asleep processor is woken (called again, the song where it is) by a
//! non-zero input sample, an event in (a note), or a change of its key
//! ([`SleepState::skip`]: its parameter values, its automation). Real-time
//! safe: plain fields, owned by the slot that runs it.

/// -150 dBFS: the loudest a sample may be and still be "quiet".
pub const SILENCE: f32 = 3.162_277_7e-8;

/// What a processor needs after a block (CLAP's `clap_process_status`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Call it every block.
    #[default]
    Continue,
    /// Call it unless its output is quiet (from one whose quiet is honest).
    ContinueIfNotQuiet,
    /// Ringing out for this long after its input stops.
    Tail(Tail),
    /// Nothing to do until input or an event.
    Sleep,
}

/// How long a processor rings after its input stops (`clap_plugin_tail`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tail {
    /// This many frames.
    Finite(u32),
    /// Forever: never put to sleep on its tail.
    Infinite,
}

/// What a block said about one processor's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    /// Its input (and any key) were exact zeros.
    pub input_silent: bool,
    /// It was sent events (notes).
    pub events: bool,
    /// Its output was at or under [`SILENCE`] throughout, and it put out
    /// no events.
    pub output_quiet: bool,
    pub frames: u32,
}

/// Whether a processor that has heard silence for `silent_in` frames, and
/// silence while quiet for `quiet` frames, falls asleep after this block:
/// the rule of the module's docs.
#[must_use]
pub fn falls_asleep(status: Status, heard: Heard, silent_in: u64, quiet: u64, latency: u32) -> bool {
    if !heard.input_silent || heard.events || !heard.output_quiet {
        return false;
    }
    let latency = u64::from(latency);
    match status {
        Status::Continue => false,
        Status::Sleep => true,
        Status::Tail(Tail::Finite(tail)) => silent_in >= u64::from(tail) + latency,
        Status::Tail(Tail::Infinite) => false,
        Status::ContinueIfNotQuiet => quiet >= latency,
    }
}

/// Whether `samples` are exact zeros (`-0.0` too), and whether they're
/// quiet ([`SILENCE`]). A NaN is neither.
#[must_use]
pub fn silence<'a>(samples: impl IntoIterator<Item = &'a f32>) -> (bool, bool) {
    let (mut zero, mut quiet) = (true, true);
    for sample in samples {
        zero &= *sample == 0.0;
        quiet &= sample.abs() <= SILENCE;
    }
    (zero, quiet)
}

/// One processor's sleep, beside it in its slot.
#[derive(Debug, Default, Clone)]
pub struct SleepState {
    asleep: bool,
    /// Frames since its input was last non-silent (or it was sent events).
    silent_in: u64,
    /// Frames since its input was non-silent or its output loud.
    quiet: u64,
    /// What it was sent when it fell asleep ([`skip`](Self::skip)'s key).
    key: u64,
    /// Blocks it wasn't called for.
    skipped: u64,
}

impl SleepState {
    /// Before a block: whether to call the processor (`true`) or leave it
    /// asleep. An asleep one stays so while its input is silent, it's sent
    /// no event, and `key` (everything else that wakes it: its values, its
    /// automation) is the one it fell asleep with.
    pub fn skip(&mut self, input_silent: bool, events: bool, key: u64) -> bool {
        if !self.asleep {
            return false;
        }
        if input_silent && !events && key == self.key {
            self.skipped += 1;
            return true;
        }
        *self = SleepState {
            skipped: self.skipped,
            ..SleepState::default()
        };
        false
    }

    /// After a block it ran: its counters moved, and asleep if
    /// [`falls_asleep`] says so, keyed by `key`. Whether it fell asleep.
    pub fn ran(&mut self, status: Status, heard: Heard, latency: u32, key: u64) -> bool {
        let frames = u64::from(heard.frames);
        self.silent_in = if heard.input_silent && !heard.events {
            self.silent_in.saturating_add(frames)
        } else {
            0
        };
        self.quiet = if heard.input_silent && !heard.events && heard.output_quiet {
            self.quiet.saturating_add(frames)
        } else {
            0
        };
        if falls_asleep(status, heard, self.silent_in, self.quiet, latency) {
            self.asleep = true;
            self.key = key;
        }
        self.asleep
    }

    /// Whether it's asleep now.
    #[must_use]
    pub const fn asleep(&self) -> bool {
        self.asleep
    }

    /// How many blocks it wasn't called for, all told.
    #[must_use]
    pub const fn skipped(&self) -> u64 {
        self.skipped
    }
}
