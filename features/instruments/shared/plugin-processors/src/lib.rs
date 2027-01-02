//! The plugins' effects, headless: each one's parameter table and its
//! `dsp` engines wired behind one [`BlockProcessor`] interface. No nice-plug, no
//! Dioxus, no allocation on the audio path, `no_std` + `alloc`; so the same
//! EQ runs as a CLAP here, as a block inside Signal (`signal-core`), and
//! compiled into Studio's engine on iOS and in the browser.
//!
//! The algorithms are `dsp`'s; this crate decides what an effect *is*:
//! which parameters, in what units and ranges, how they print and parse
//! ([`param`]), and how they reach the engine.
//!
//! | name     | feature    | engine                                  |
//! |----------|------------|-----------------------------------------|
//! | `gain`   | (always)   | level and constant-power pan            |
//! | `gate`   | `gate`     | `dynamics_dsp::gate::DrumGate`                   |
//! | `drive`  | `saturate` | `saturation_dsp::preamp::ClassAPreamp`   |
//! | `eq`     | `eq`       | `dsp_core` biquads (a channel strip)    |
//! | `dyn_eq` | `eq`       | `eq_dsp::dynamics::DynBand`: four bands keyed by their own level, a key's audio or its hits ([`dyn_eq`]) |
//! | `comp`   | `comp`     | `dynamics_dsp::comp`, the generic model          |
//! | `delay`  | `delay`    | `delay_dsp::clean_delay`               |
//! | `reverb` | `reverb`   | `reverb_dsp::ReverbChain`              |
//! | `transient` | `transient` | `transient::TransientDesigner`: attack and sustain, keyable by hits |
//!
//! The plugin apps (`apps/plugins/*`) still carry their own nice-plug
//! parameter trees; moving each onto its table here is the follow-up that
//! makes "the EQ block" and "the EQ plugin" one thing in every parameter.

#![no_std]
// Moved as it was. `!(x > y)` in `algorithms` also rejects NaN on purpose.
#![allow(clippy::neg_cmp_op_on_partial_ord)]
// The old workspace denied clippy pedantic and nursery; its `#[expect]`s for
// those lints have nothing to meet here.
#![allow(unfulfilled_lint_expectations)]

extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

use alloc::boxed::Box;
use alloc::string::String;
use core::fmt;

pub mod param;

pub mod algorithms;
#[cfg(feature = "comp")]
pub mod comp;
#[cfg(feature = "eq")]
pub mod dyn_eq;
pub mod engines;
#[cfg(feature = "eq")]
pub mod eq;
pub mod expr;
#[cfg(feature = "gate")]
pub mod gate;
#[cfg(feature = "saturate")]
pub mod saturate;
#[cfg(feature = "transient")]
pub mod transient;
#[cfg(feature = "trigger")]
pub mod trigger;

pub use param::{ParamSpec, Unit, ValueText};

/// A modulation source a block exposes: an envelope, its gain reduction,
/// a detected pitch. Read after each [`BlockProcessor::process`]; Signal's
/// macro and modulation system routes it to any block's parameters. A
/// block's CLAP form publishes the same sources over Signal's extension
/// (`com.fasttrackstudio.signal/1`), so no route depends on a block being
/// compiled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModSourceSpec {
    /// Stable id, what a route names.
    pub id: &'static str,
    pub name: &'static str,
    /// What its value means (gain reduction in dB, an envelope 0–1, …).
    pub unit: Unit,
}

/// A MIDI event for an instrument block, at a frame offset into the piece
/// handed to the next [`BlockProcessor::process`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Midi {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    Cc {
        channel: u8,
        cc: u8,
        value: u8,
    },
    /// −8192…8191.
    PitchBend {
        channel: u8,
        value: i16,
    },
}

/// What a block shows of itself, by its feeds' names: read by its panel.
pub type Feeds = alloc::sync::Arc<dyn Fn() -> alloc::vec::Vec<(String, alloc::vec::Vec<f64>)> + Send + Sync>;

/// One block, compiled in: the interface Signal's chain holds every block
/// through, and the one a block's own CLAP form wraps (nice-plug, in
/// `apps/plugins/*`), so both forms are the same processor.
///
/// - **Parameters** are addressed by their spec's stable `id`. The ids are
///   the same in the CLAP form, and every parameter is modulatable: Signal
///   modulates by computing the value itself ([`ParamSpec::modulated`]),
///   the CLAP form by `CLAP_EVENT_PARAM_MOD`, the same arithmetic.
/// - **Sample accuracy** is the caller's: it splits the block at each
///   parameter event and calls [`set_param`](Self::set_param) between
///   pieces, as nice-plug does with sample-accurate automation. A block
///   applies a value at once (no smoothing of its own outside the engine),
///   which is what lets the two forms null.
///
/// Built (and allocated) off the audio thread; everything below runs on it
/// and must not allocate, lock or block.
pub trait BlockProcessor: Send {
    /// Its parameters, in index order.
    fn params(&self) -> &'static [ParamSpec];

    /// Set parameter `index` to a plain value (already clamped to its spec;
    /// already modulated, when modulation is on).
    ///
    /// Idempotent: setting the value it already has changes nothing (no
    /// reset glide, no re-seeded smoother). A host may set a parameter
    /// more than once at a change point (a CLAP gets a value and a
    /// modulation event), and the null test holds a block to this.
    fn set_param(&mut self, index: usize, value: f32);

    /// Set parameter `index` to a plain value held as `f64`, for a block
    /// whose engine keeps its values in `f64` ([`takes_exact`]): what lets
    /// a value converted from an old one land on the engine's bits. Any
    /// other block takes it as [`set_param`] does, narrowed.
    ///
    /// [`takes_exact`]: BlockProcessor::takes_exact
    /// [`set_param`]: BlockProcessor::set_param
    fn set_param_exact(&mut self, index: usize, value: f64) {
        self.set_param(index, dsp_core::num::narrow(value));
    }

    /// Whether [`set_param_exact`](BlockProcessor::set_param_exact) keeps
    /// the `f64`. A caller holding an exact value gives it only to a block
    /// that says so; every other block gets what it always got.
    fn takes_exact(&self) -> bool {
        false
    }

    /// Which of an EQ's bands (the first is bit 0) were saved with the engine
    /// before and keep its curves ([`eq::StageEngine`]). Said when the block
    /// is built, before its values. Every other block has none.
    fn keep_old_curves(&mut self, bands: u32) {
        let _ = bands;
    }

    /// Clear its state (filters, tails, envelopes), keeping its parameters.
    fn reset(&mut self);

    /// Process one piece in place: at most the `max_block` it was built for.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);

    /// Frames of latency it adds.
    fn latency(&self) -> u32 {
        0
    }

    /// Of a block that is one fixed filter (a cabinet): its impulse
    /// response, and the rate it is played at. For whoever draws it, and off
    /// the audio thread only: it is a copy.
    fn impulse(&self) -> Option<(alloc::vec::Vec<f32>, f64)> {
        None
    }

    /// What it shows of itself while it plays, for its panel, beside the
    /// levels into and out of it. Called off the audio thread; whoever reads
    /// it keeps it measuring.
    fn feeds(&self) -> Option<Feeds> {
        None
    }

    /// A MIDI event at the start of the next piece (instrument blocks: the
    /// sampler). Effects ignore it.
    fn midi(&mut self, event: Midi) {
        let _ = event;
    }

    /// The key (sidechain) for the next piece: another channel the block
    /// listens to, as a drum gate keys from the piece's trigger mic rather
    /// than its own, bleeding one. Effects without a key ignore it.
    fn set_key(&mut self, left: &[f32], right: &[f32]) {
        let _ = (left, right);
    }

    /// This block is keyed by another lane, from now on (said once, when
    /// the graph is built): its key is what that lane gives it, audio or
    /// hits, and silence between, never its own input. A gate keyed by a
    /// trigger on another track stays shut until that trigger's first hit.
    fn keyed(&mut self) {}

    /// Whether the host has placed every hit of the piece that keys it
    /// (`true`), or they're found as they come (`false`, as built). With
    /// every hit known, a gap between them is the song's, not a dead
    /// trigger's: a gate keyed by them waits for the next one however long
    /// it takes, so what it plays at a song frame never depends on how long
    /// it has been running. Said between pieces, on the audio thread.
    fn hits_known(&mut self, known: bool) {
        let _ = known;
    }

    /// A drum hit in the next piece, `offset` frames in, at `velocity`
    /// (0–1): what a sample block plays. Effects ignore it.
    fn hit(&mut self, offset: u32, velocity: f32) {
        let _ = (offset, velocity);
    }

    /// How many named outputs it has beside the audio it processes in place
    /// (a multi-mic sampler's ports: `in`, `oh`, `room`). 0 for an effect:
    /// its one output is its in-place audio. When it has some, the in-place
    /// audio is still its first, so a chain is unchanged by them.
    fn output_count(&self) -> usize {
        0
    }

    /// Output `index`'s name, what a send by port names (`room`).
    fn output_name(&self, index: usize) -> Option<&str> {
        let _ = index;
        None
    }

    /// Output `index`'s audio over the last piece [`process`](Self::process)
    /// rendered (as long as that piece), at the block's own level: what a
    /// send by port copies to another lane. `None` past
    /// [`output_count`](Self::output_count). Built and filled without
    /// allocating.
    fn output(&self, index: usize) -> Option<(&[f32], &[f32])> {
        let _ = index;
        None
    }

    /// The modulation sources it exposes, in index order.
    fn mod_sources(&self) -> &'static [ModSourceSpec] {
        &[]
    }

    /// Source `index`'s value after the last piece.
    fn mod_source(&self, index: usize) -> f32 {
        let _ = index;
        0.0
    }
}

/// Why an effect couldn't be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildError(pub String);

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for BuildError {}

/// Every block family this build has, by name: what Signal's block kinds
/// are (`eq`, `reverb`, `delay`, `comp`, `drive`, `gate`, `gain`).
pub const NAMES: &[&str] = &[
    "gain",
    #[cfg(feature = "gate")]
    "gate",
    #[cfg(feature = "saturate")]
    "drive",
    #[cfg(feature = "eq")]
    "eq",
    #[cfg(feature = "eq")]
    "dyn_eq",
    #[cfg(feature = "comp")]
    "comp",
    #[cfg(feature = "delay")]
    "delay",
    #[cfg(feature = "reverb")]
    "reverb",
    #[cfg(feature = "transient")]
    "transient",
];

/// Family `name`'s block on its default algorithm, at the controls'
/// defaults. `None` for a family this build doesn't have.
///
/// # Errors
///
/// [`BuildError`] when the engine refuses the rate or block size.
#[cfg(feature = "std")]
pub fn build(name: &str, sample_rate: f32, max_block: usize) -> Option<Result<Box<dyn BlockProcessor>, BuildError>> {
    build_algorithm(name, None, sample_rate, max_block)
}

/// Family `name`'s block on algorithm `algorithm` (the default when
/// `None`).
///
/// # Errors
///
/// [`BuildError`] when the engine refuses the rate or block size.
#[cfg(feature = "std")]
pub fn build_algorithm(
    name: &str,
    algorithm: Option<&str>,
    sample_rate: f32,
    max_block: usize,
) -> Option<Result<Box<dyn BlockProcessor>, BuildError>> {
    algorithms::build(name, algorithm, sample_rate, max_block).map(|r| r.map(|b| Box::new(b) as Box<dyn BlockProcessor>))
}

/// Family `name`'s parameters on its default algorithm, without building
/// it.
#[cfg(feature = "std")]
#[must_use]
pub fn params_of(name: &str) -> Option<&'static [ParamSpec]> {
    algorithms::find(name, None).map(|a| a.controls)
}

/// Family `name`'s modulation sources (its engine's).
#[must_use]
pub fn sources_of(name: &str) -> &'static [ModSourceSpec] {
    match name {
        #[cfg(feature = "gate")]
        "gate" => gate::SOURCES,
        #[cfg(feature = "comp")]
        "comp" => comp::SOURCES,
        #[cfg(feature = "eq")]
        "dyn_eq" => dyn_eq::SOURCES,
        #[cfg(feature = "transient")]
        "transient" => transient::SOURCES,
        _ => &[],
    }
}

/// A count as `f32`.
#[must_use]
pub(crate) const fn util_f32(n: usize) -> f32 {
    dsp_core::num::count_to_f32(n)
}

/// Decibels to a linear gain.
#[must_use]
pub fn db_to_gain(db: f32) -> f32 {
    libm::powf(10.0, db / 20.0)
}

/// Level and pan.
pub struct Gain {
    gain: f32,
    pan: f32,
}

pub const GAIN_PARAMS: &[ParamSpec] = &[
    ParamSpec::new("gain", "Gain", Unit::Db, -60.0, 24.0, 0.0).about("Level after it."),
    ParamSpec::new("pan", "Pan", Unit::Plain(2), -1.0, 1.0, 0.0).about("Where it sits: -1 left, 1 right."),
];

impl Gain {
    #[must_use]
    pub const fn new() -> Self {
        Self { gain: 1.0, pan: 0.0 }
    }
}

impl Default for Gain {
    fn default() -> Self {
        Self::new()
    }
}

impl BlockProcessor for Gain {
    fn params(&self) -> &'static [ParamSpec] {
        GAIN_PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        match index {
            0 => self.gain = db_to_gain(value),
            1 => self.pan = value,
            _ => {}
        }
    }

    fn reset(&mut self) {}

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // Constant-power pan, unity at centre.
        let angle = (self.pan + 1.0) * core::f32::consts::FRAC_PI_4;
        let gl = self.gain * libm::cosf(angle) * core::f32::consts::SQRT_2;
        let gr = self.gain * libm::sinf(angle) * core::f32::consts::SQRT_2;
        left.iter_mut().for_each(|s| *s *= gl);
        right.iter_mut().for_each(|s| *s *= gr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_builds_and_passes_a_block() {
        for name in NAMES {
            let Some(Ok(mut p)) = build(name, 48_000.0, 256) else {
                panic!("{name} did not build");
            };
            let mut l = alloc::vec![0.25_f32; 256];
            let mut r = alloc::vec![-0.25_f32; 256];
            p.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|s| s.is_finite()), "{name} made a non-finite sample");
        }
        assert!(build("nope", 48_000.0, 256).is_none());
        for name in NAMES {
            let built = build(name, 48_000.0, 256).and_then(Result::ok);
            assert_eq!(built.map(|p| p.params()), params_of(name), "{name}");
        }
    }
}
