//! Audio engine — MIDI event processing and real-time sample rendering.
//!
//! # Design
//!
//! `SampleEngine` is a single playback instance for one sample library patch. It owns:
//! - the `PlayerPatch` (spec + sample index)
//! - a `SampleCache` for decoded WAV data
//! - a `VoicePool` of active voices
//! - `RrCounters` to cycle through round-robin slots
//!
//! One `SampleEngine` per MIDI track / instrument section is the expected usage.
//!
//! # CC1 dynamics
//!
//! Two voices are kept alive simultaneously for the current note:
//! - `SustainLo` — the softer adjacent layer
//! - `SustainHi` — the louder adjacent layer
//!
//! Their gains crossfade linearly as CC1 moves through the overlap region
//! between adjacent dynamic layers. Gain updates are ramped over a short
//! window to avoid zipper noise.
//!
//! # Legato
//!
//! When a second note arrives while a note is held, `SampleEngine` enters
//! `LegatoState::Pending` and counts down `frames_remaining` (derived from
//! the velocity-based pre-delay in the spec). When the countdown expires the
//! old sustain is faded out and the legato transition sample fires.

// The audio-file layer (RAM budget, sample cache + .signalpack access, FLAC
// seek index, chunked streaming, on-disk stream cache) lives in `fts-sample`
// (crates/audiocore/fts-sample). Re-exported here so every existing
// `crate::engine::cache::...` path keeps working unchanged.
pub(crate) use sample_stream::{budget, cache, stream};
/// Notes the audio thread dropped for want of a resident sample, process
/// wide. A live rig must be able to SEE this: the drop is deliberate (the
/// alternative is decoding on the audio thread) but a player pressing a key
/// and hearing nothing needs to show up as a number somewhere.
static NOTES_DROPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Record one dropped note (see [`NOTES_DROPPED`]).
pub fn note_dropped() {
    NOTES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Output frames that came out digitally silent while voices were sounding.
///
/// The streaming signature. A voice whose chunk has not arrived reads 0.0
/// and asks for it (`sample_stream`'s stream path returns silence for a
/// non-resident chunk rather than blocking the audio thread), so a starved
/// stream is not a dropout — it is a scatter of micro-gaps through otherwise
/// correct audio, and it sounds like vinyl crackle rather than a click.
/// Nothing measured this: `xruns` and `over_budget` both read zero while it
/// happens, because the callback is perfectly on time and rendering silence.
static GAP_FRAMES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Output frames whose sample jumped further in one step than audio can.
///
/// The discontinuity signature: a gap ENDING (the stream snapping back to
/// signal), a voice retired mid-waveform, or a gain applied per block instead
/// of ramped. Distinct from a gap, and a different fix.
static CLICK_FRAMES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Separate holes (not frames) — see [`OutputGlitches::gap_runs`].
static GAP_RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Longest single hole, frames.
static LONGEST_GAP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Non-finite output samples (NaN / inf). Always a bug, and audible as a
/// burst of noise, so it is counted separately rather than folded into clicks.
static NONFINITE_FRAMES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Largest one-sample jump seen, in millionths (an integer so it can live in
/// an atomic). Says how bad the worst discontinuity was, not just that one
/// happened.
static PEAK_SLEW_PPM: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Detects HOLES in an audio stream: runs of digital silence with real
/// signal on both sides.
///
/// The naive version of this — "silent while voices exist" — counted a note
/// that had not started yet. Every voice begins with `start_hold` /
/// `attack_delay` frames of legitimate silence, and a chord's worth of those
/// read as thousands of "gaps" that no listener could hear. It reported the
/// same 2116 on every run of the rig while the streamer's behaviour changed
/// underneath it, which is how it was caught: a real streaming artefact is
/// not bit-reproducible.
///
/// So silence only counts once signal RESUMES after it. Silence before the
/// first sample of a note is not a hole (nothing preceded it); silence after
/// the last is not a hole either (it may simply be the end). What is left is
/// audio that stopped and came back — which is what a starved stream, a
/// stranded voice or a mid-note retire actually does, and what a listener
/// hears as a click or a crackle.
#[derive(Clone, Copy, Debug, Default)]
pub struct HoleDetector {
    /// Signal has been seen, so a silence from here on is a candidate hole.
    armed: bool,
    /// Length of the silence currently being accumulated.
    run: usize,
}

impl HoleDetector {
    /// Feed one frame. Returns the length of a hole if this frame CLOSED one
    /// (i.e. signal resumed after silence), else `None`.
    ///
    /// Takes the frame's peak magnitude rather than a sample so the caller
    /// decides how to combine channels.
    #[inline]
    pub fn feed(&mut self, magnitude: f32) -> Option<usize> {
        if magnitude > 0.0 {
            let closed = (self.armed && self.run > 0).then_some(self.run);
            self.armed = true;
            self.run = 0;
            return closed;
        }
        if self.armed {
            self.run += 1;
        }
        None
    }

    /// Forget the run in progress without counting it — for a stream that has
    /// genuinely stopped (no voices), where trailing silence is not a hole.
    #[inline]
    pub fn reset(&mut self) {
        self.armed = false;
        self.run = 0;
    }
}

/// A one-sample jump larger than this is not audio.
///
/// A full-scale 1 kHz sine moves ~0.13 per sample at 48 kHz, and even a hard
/// piano attack stays well under this; a gap edge is a jump straight to or
/// from zero. Set high enough that ordinary transients do not register.
pub const CLICK_SLEW: f32 = 0.5;

/// What the audio output actually looked like — the artefacts a deadline
/// counter cannot see. See [`GAP_FRAMES`] and [`CLICK_FRAMES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputGlitches {
    /// Frames of silence inside a confirmed hole (see [`HoleDetector`]).
    pub gap_frames: usize,
    /// How many separate holes — the number a listener maps to "crackles",
    /// where `gap_frames` alone cannot distinguish one long dropout from a
    /// thousand tiny ones.
    pub gap_runs: usize,
    /// Longest single hole, frames.
    pub longest_gap: usize,
    pub click_frames: usize,
    pub nonfinite_frames: usize,
    /// Worst one-sample jump, in millionths of full scale.
    pub peak_slew_ppm: usize,
}

/// Record one block's worth of output analysis (see [`OutputGlitches`]).
pub fn record_output_glitches(g: OutputGlitches) {
    use std::sync::atomic::Ordering::Relaxed;
    if g.gap_frames > 0 {
        GAP_FRAMES.fetch_add(g.gap_frames, Relaxed);
    }
    if g.gap_runs > 0 {
        GAP_RUNS.fetch_add(g.gap_runs, Relaxed);
    }
    if g.longest_gap > 0 {
        LONGEST_GAP.fetch_max(g.longest_gap, Relaxed);
    }
    if g.click_frames > 0 {
        CLICK_FRAMES.fetch_add(g.click_frames, Relaxed);
    }
    if g.nonfinite_frames > 0 {
        NONFINITE_FRAMES.fetch_add(g.nonfinite_frames, Relaxed);
    }
    if g.peak_slew_ppm > 0 {
        PEAK_SLEW_PPM.fetch_max(g.peak_slew_ppm, Relaxed);
    }
}

/// Output artefacts since process start (or the last [`reset_output_glitches`]).
#[must_use]
pub fn output_glitches() -> OutputGlitches {
    use std::sync::atomic::Ordering::Relaxed;
    OutputGlitches {
        gap_frames: GAP_FRAMES.load(Relaxed),
        gap_runs: GAP_RUNS.load(Relaxed),
        longest_gap: LONGEST_GAP.load(Relaxed),
        click_frames: CLICK_FRAMES.load(Relaxed),
        nonfinite_frames: NONFINITE_FRAMES.load(Relaxed),
        peak_slew_ppm: PEAK_SLEW_PPM.load(Relaxed),
    }
}

/// Zero the artefact counters — so a measurement can cover a chosen window
/// rather than everything since the process started.
pub fn reset_output_glitches() {
    use std::sync::atomic::Ordering::Relaxed;
    GAP_FRAMES.store(0, Relaxed);
    GAP_RUNS.store(0, Relaxed);
    LONGEST_GAP.store(0, Relaxed);
    CLICK_FRAMES.store(0, Relaxed);
    NONFINITE_FRAMES.store(0, Relaxed);
    PEAK_SLEW_PPM.store(0, Relaxed);
}

/// Notes dropped for want of a resident sample since process start.
pub fn notes_dropped() -> usize {
    NOTES_DROPPED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The browser streamer queue (W13) — re-exported so the worklet crate
/// reaches it through the same `crate::engine::*` surface as the
/// rest of the sampler internals. Gated on the TARGET only: `engine-core`
/// is a feature of fts-sample (this crate always enables it), so testing it
/// here silently evaluated false and the re-export never existed.
#[cfg(target_arch = "wasm32")]
pub(crate) use sample_stream::stream_wasm;
mod dispatch;
pub mod filter;
mod fretboard;
mod helpers;
pub(crate) use helpers::kontakt_offset_frames;
pub mod inserts;
pub mod kontakt_ahdsr;
pub mod kontakt_compressor;
pub mod kontakt_flex;
mod kontakt_legato;
mod kontakt_limiter;
mod kontakt_marcato;
pub mod kontakt_saturation;
mod ksp_rand;
mod legato;
mod midi;
mod note_samples;
mod phrase;
pub mod pitch_shift;
mod players;
pub mod resample;
pub mod rr;
mod script_legato;
pub mod tm2;
pub mod trace;
mod turns;
pub mod voice;

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use crate::spec::{ArticulationKind, Cc1Layer};
use crate::{PlayerPatch, VoiceConfig};
pub use cache::InSteps;
use cache::{EvictStats, PreloadStats, SampleCache, SampleData};
pub use dispatch::KeyswitchState;
use filter::BiquadFilter;
pub use note_samples::NoteSamples;
use rr::RrCounters;

/// Where an engine's random draws (tuning, random round robins) start.
const TUNE_RNG_SEED: u64 = 0x9E37_79B9_7F4A_7C15;
pub use trace::{MissReason, RenderTrace, TraceEvent, TraceKind, VoiceSpawn as TraceVoiceSpawn};
pub use voice::ArticClass;
use voice::{DynLayer, FlexEnv, Voice, VoiceKind, VoicePool, VoiceStealPolicy};

// ── Constants ─────────────────────────────────────────────────────────────────

// The legato/articulation POLICY numbers that used to live here as constants
// (note-off and declick timings, CC lags, the transition swell / skip /
// portamento / AB-dip shape, retire crossfades, CC1 expression curve, legato sustain
// trim, output makeup, master tune, Overlap-Delay + `$1fvjk` start-offset
// curves, ENV_FLEX amp-envelope tables) are DATA now: see
// `crate::spec::{PerformanceSpec, VoiceTimingSpec, LegatoEngineSpec,
// TransitionShapeSpec, DynamicsSpec, Cc1ExpressionSpec, default_amp_env}`. Their defaults equal the historical
// hardcoded values, so specs that don't set them play identically; the
// engine keeps only the mechanism (zone resolution, scheduling,
// crossfading) and reads every number from `patch.spec`.
// r[impl signal.soundsource.declarative]

/// Debug switches, read ONCE.
///
/// `std::env::var_os` takes a process-wide lock and walks the environment
/// block. Both of these were being read from the audio thread — one per
/// legato decision, one per voice spawn — which is a blocking call on the
/// realtime path to answer a question whose answer cannot change. Clippy's
/// `disallowed_methods` found them; that is why the lint is denied for this
/// module.
// The one read is inside a `OnceLock`: it happens once for the process, and
// every call after it is an atomic load. This is the shape the lint exists to
// push code INTO, so the exception is the point rather than a hole in it.
#[allow(clippy::disallowed_methods, reason = "read once into a OnceLock")]
pub(crate) fn legato_debug() -> bool {
    // layout:allow(static) a debug env switch, read once and never changed
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SIGNAL_LEGATO_DEBUG").is_some())
}

#[allow(clippy::disallowed_methods, reason = "read once into a OnceLock")]
pub(crate) fn loop_debug() -> bool {
    // layout:allow(static) a debug env switch, read once and never changed
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SIGNAL_LOOP_DEBUG").is_some())
}

const RECENT_MISS_LIMIT: usize = 8;

// ── Legato state ──────────────────────────────────────────────────────────────

enum LegatoState {
    Idle,
    Pending {
        frames_remaining: usize,
        from_note: u8,
        to_note: u8,
        to_note_velocity: u8,
        /// Use Port samples (portamento glide) instead of Leg samples.
        portamento: bool,
        /// Inter-onset interval (ms) at the moment the transition was armed —
        /// carried through the countdown so the reactive fire can apply the
        /// CSS `$1fvjk` sample-start offset (`LegatoEngineSpec::start_offset_ms`).
        ioi_ms: f32,
    },
}

/// # The two scheduling paths — READ THIS before touching legato timing
///
/// There are exactly two ways notes reach the legato engine, and they must
/// never be conflated (they were a constant source of "why is the timing
/// different" confusion):
///
/// **LIVE / reactive** ([`StrictLive`](PlayMode::StrictLive)) — real-time
/// keyboard input. The next note is UNKNOWN, so a transition can only fire
/// AFTER the new note-on, delayed by its velocity zone. Entry:
/// `note_on` → (`live_divisi_note_on` |) `note_on_line`'s sounding-line arm
/// → `start_legato_transition` → a
/// `LegatoState::Pending` countdown drained by `render_split`.
/// `note_off` may synthesise a fallback transition. Every reactive fire
/// bumps `reactive_legato_fires`. **This path is what the deployed live rig
/// (CLAP no-schedule branch, strings-TUI keyboard) plays on — do not break
/// it.**
///
/// **DOCUMENT / prefire** ([`Lookahead`](PlayMode::Lookahead)) — the score is
/// known ahead (ARA-style: `render_offline_document` / `RealtimeScheduler`).
/// The scheduler PREFIRES each note so the sample starts BEFORE the beat and
/// the arrival lands ON it. Entry: the annotator emits `LegatoPrefire` →
/// `legato_prefire_line_lead` → `fire_legato_with_lead` **directly** — it
/// never touches `start_legato_transition`, never arms a countdown, never
/// bumps `reactive_legato_fires`. Invariant: **during a document render
/// `reactive_fallbacks` MUST be 0** — a non-zero count means a schedule edge
/// leaked to the reactive path (a bug), and the report flags it in red.
///
/// Current CSS-legato work happens ON THE DOCUMENT PATH ONLY; the live path
/// is kept as-is and revisited later.
///
/// Automatic play-mode policy (see `docs/plan/document-mode.md`, "Mode
/// policy: strict live low-latency by default"): if the engine can see the
/// future it plays beautifully; if it can't, it plays NOW.
///
/// - [`StrictLive`](PlayMode::StrictLive) (default) — zero added latency, no
///   exceptions: reactive legato uses the `low_latency` velocity→delay
///   tables regardless of what CC58 requested, shorts fire immediately
///   (there is no pre-delay concept outside a schedule), and
///   [`latency_frames`](SampleEngine::latency_frames) reports 0.
/// - [`Lookahead`](PlayMode::Lookahead) — the MIDI is known ahead of time
///   (document playback / offline render): full `expressive` legato,
///   transitions prefired by the scheduler. Also reports 0 latency — the
///   engine anticipates rather than delays.
///
/// Selection is automatic: the document scheduler forces `Lookahead` for the
/// duration of a render and restores `StrictLive` after; live dispatch never
/// leaves `StrictLive` unless explicitly overridden
/// ([`set_legato_mode`](SampleEngine::set_legato_mode) with
/// `expressive = true`, or [`set_play_mode`](SampleEngine::set_play_mode) —
/// the CSS-parity harnesses use this to reproduce Kontakt's expressive
/// latency reactively).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    #[default]
    StrictLive,
    Lookahead,
}

/// Identifies one monophonic legato line inside an engine.
///
/// Lines are first-class engine entities — they are NOT MIDI channels. Allocators sit
/// in front of the line pool and decide which line an incoming note belongs
/// to (see `docs/plan/document-mode.md`, "Auto-divisi"):
/// - the document scheduler currently maps channel N → line N (import path),
/// - lookahead auto-divisi (annotate-time) and live greedy auto-divisi are
///   future allocators over the same pool.
///
/// Live single-line play uses line 0 everywhere, which is bit-identical to
/// the pre-line engine.
pub type LineId = usize;

/// Size of the per-engine mono-line pool. Matches the 16 MIDI channels the
/// channel→line allocator can address; auto-divisi allocators never need
/// more simultaneous lines than a section has players.
pub const MAX_LINES: usize = 16;

/// The takes last played that are remembered, one a trigger, key and
/// velocity.
const RR_SLOTS_KEPT: usize = 1792;

/// Per-line monophonic legato state: the sounding note, key press order for
/// last-note-priority fallback, the pending reactive transition countdown,
/// and the line's CC1/CC2 dynamics (CC1 is per-channel in MIDI; a divisi
/// line's dynamics ride its own controller lane).
pub(crate) struct LegatoLine {
    /// The note currently sounding on this mono line (zoned legato mode).
    /// `None` when the line is silent. A new note transitions FROM this
    /// note; releasing it falls back to the most-recent still-held note.
    note: Option<u8>,
    /// Press order of held keys (most-recent last) for last-note-priority
    /// mono legato fall-back when the sounding note is released.
    order: Vec<u8>,
    /// Legato pre-delay countdown (reactive path).
    state: LegatoState,
    /// This line's CC1 value [0–127] — dynamic layer crossfade.
    cc1: u8,
    /// This line's CC2 value [0–127] — vibrato / non-vibrato crossfade.
    cc2: u8,
    /// The note that last ENDED this line (line went silent), for the live
    /// allocator's "just released" abutment gate.
    released_note: Option<u8>,
    /// Engine frame at which the line last went silent.
    last_release_frame: u64,
    /// Engine frame of the line's last allocation/trigger — LRU key for the
    /// live allocator's free-line search.
    last_activity: u64,
    /// Engine frame of this line's most recent note-on. The reactive legato
    /// path measures the inter-onset interval (IOI) as `now − last_onset_frame`
    /// to drive the Overlap-Delay (spec §2.1 — IOI-driven, not velocity).
    last_onset_frame: u64,
    /// The IOI (ms) of the CSS marcato transition that reached the sounding
    /// note — `None` for a phrase's first note. Its note-off fades by it.
    marcato_ioi: Option<f32>,
    /// Engine frame the last marcato transition's tick loop ends at (the
    /// script's crossfade loop, `MarcatoTransitionSpec::busy_tick_ms`); 0 =
    /// none running.
    marcato_loop_end: u64,
    /// The sounding note was reached by a legato connection (its release
    /// is a phrase end, not a lone first note).
    connected: bool,
}

impl Default for LegatoLine {
    fn default() -> Self {
        Self {
            note: None,
            // every key at once, built with the line (at load): a note-on
            // pushing onto it never grows it on the audio thread
            order: Vec::with_capacity(128),
            state: LegatoState::Idle,
            cc1: 64,
            cc2: 0,
            released_note: None,
            last_release_frame: 0,
            last_activity: 0,
            last_onset_frame: 0,
            marcato_ioi: None,
            marcato_loop_end: 0,
            connected: false,
        }
    }
}

/// One legato transition firing, recorded for tests / offline analysis when the fire log is enabled.
///
/// See [`SampleEngine::set_legato_fire_log_enabled`]. `frame` is the engine's running render
/// position ([`SampleEngine::frames_rendered`]) at the moment the transition voice spawned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegatoFireEvent {
    pub frame: u64,
    /// Mono line the transition fired on ([`LineId`], truncated to u8).
    pub line: u8,
    pub from_note: u8,
    pub to_note: u8,
    pub velocity: u8,
    pub portamento: bool,
    /// Predicted HEARD-ARRIVAL frame of the destination pitch, derived from
    /// the transition zone that actually spawned: the zone's measured
    /// `lead_in_ms` (the in-sample arrival marker — time from sample start
    /// until the pitch leaves the source; the loop region beyond it is the
    /// settled destination) minus the applied sample-start offset, converted
    /// to wall frames at the voice's playback rate, from `frame`. Equals
    /// `frame` for same-pitch re-bows (Legzero has no lead-in), legacy
    /// libraries without measured transitions, and non-zoned patches.
    /// Deterministic: no audio analysis involved — this is the schedule/zone
    /// metadata's own claim of when the note speaks.
    pub arrival: u64,
}

/// Cap on the fire log so an enabled log can never grow unbounded on the
/// audio thread (the Vec is pre-allocated to this capacity when enabled).
const LEGATO_FIRE_LOG_CAP: usize = 1024;

/// One PLAYBACK-EMITTED marker: the voice actually played through the zone's marker position at this output frame.
///
/// After every start-offset skip, start hold, and playback-rate scaling. Nothing is estimated; the
/// emitted time IS what was heard (r[signal.sampling.markers.arrival]).
/// Collected per block from the voice pool when the log is enabled; the
/// schedule-derived marker timeline remains available as the INTENDED
/// times for comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmittedMarker {
    /// Absolute engine output frame of the crossing.
    pub frame: u64,
    /// The note the emitting voice belongs to.
    pub note: u8,
    /// Mono line of the emitting voice.
    pub line: u8,
}

/// Cap on the emitted-marker log (pre-allocated on enable; the audio
/// thread never allocates, and excess emissions are dropped, not grown).
const EMITTED_MARKER_LOG_CAP: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoneTrigger {
    Attack,
    Release,
    PedalDown,
    PedalUp,
    Cc,
    Aftertouch,
}

// ── SampleEngine ──────────────────────────────────────────────────────────────────

/// Notes a sampler engine sounds at most unless a patch says otherwise: a
/// safety bound for live use (smashing the keyboard with the sustain pedal
/// down must not pile up unbounded voices). Kontakt/Keyscape pianos run a
/// few dozen notes; this leaves room for a pedalled wash.
pub const DEFAULT_MAX_NOTES: usize = 48;

/// Room for an articulation id in the engine's scratch strings: longer
/// ids grow them once, on their first note.
const ID_CAPACITY: usize = 128;

/// Real-time sample playback engine for one sample library section.
pub struct SampleEngine {
    /// Loop-analysis requests to the worker ([`loop_queue`]), made at load.
    loop_requests: rtrb::Producer<LoopRequest>,
    /// Behind an `Arc` (it never changes once loaded), so a note-on can
    /// borrow ids and paths from it while it changes the engine, with no
    /// copies on the audio thread.
    patch: std::sync::Arc<PlayerPatch>,
    /// Per key (0..128): the attack-trigger zones whose key range covers it,
    /// in zone order — what `find_layer_zone` looks through instead of every
    /// zone in the patch (thousands on a sampled piano, scanned per layer per
    /// note on the audio thread). Built once: the zones never change after
    /// the engine is made.
    zone_keys: Box<[Box<[u32]>]>,
    /// The same, for the release-trigger zones (a note-off's).
    release_keys: Box<[Box<[u32]>]>,
    /// Each zone's mic as its rank among the patch's mic names sorted — the
    /// order the zoned trigger path groups by (it used a `BTreeMap` keyed by
    /// the mic string, cloning each name per note).
    zone_mic_rank: Box<[u16]>,
    /// The mic names by rank.
    mic_rank_names: Box<[String]>,
    /// Reusable per-note buffers for the zoned trigger path: the matching
    /// `(mic rank, zone)` pairs, their zones flattened in group order, each
    /// group's `(rank, start, end)`, and the round-robin slots. Taken and put
    /// back, so they allocate only while growing, never in steady state.
    zoned_pairs: Vec<(u16, u32)>,
    zoned_idx: Vec<usize>,
    zoned_groups: Vec<(u16, u32, u32)>,
    rr_slots_scratch: Vec<u32>,
    cache: SampleCache,
    voices: VoicePool,
    /// Pitch-bend range in semitones (full wheel throw).
    bend_range_st: f32,
    /// Round-robin counters. Interior-mutable so voice resolution
    /// (`make_voice`) can run as `&self` — it only advances RR and records
    /// miss telemetry, letting note-on pass `&self.articulation`/`section`/`mic`
    /// without cloning.
    rr: RefCell<RrCounters>,

    /// Audio sample rate (Hz).
    pub sample_rate: u32,

    /// Active section ID (e.g. `"1v"`, `"Va"`, `"Ce"`).
    section: std::sync::Arc<str>,
    /// Active articulation ID (e.g. `"Vibsus"`, `"Staccato"`).
    articulation: Name,
    /// Active microphone position ID (e.g. `"Mix"`, `"Main"`).
    mic: std::sync::Arc<str>,
    /// Opt-in single-mic filter for multi-mic zone sets that declare no
    /// `mics` block (so `mic_index` folds everything to bus 0). When `Some`,
    /// only zones whose `mic` matches fire — otherwise every mic in the set
    /// sounds at once (Main + Mix doubling). `None` keeps the default
    /// play-all-mics behaviour used by multi-mic mixing + drum kits.
    solo_mic: Option<String>,
    /// MIDI note → index into `keyswitch.notes`: which incoming notes are
    /// velocity-sensitive keyswitches (selecting articulation / mode) rather
    /// than sounding. Built from the spec at construction.
    keyswitch_notes: HashMap<u8, usize>,
    /// Current legato transition direction (`"up"` / `"down"`) — selects the
    /// directional legato zone (CSS records a separate sample per direction).
    /// Defaults to `"up"`; updated per note from the interval played.
    play_direction: &'static str,
    /// Strings a note-on copies articulation ids into, made here with room
    /// for any id, so the audio thread reuses them and never allocates
    /// ([`trigger_zoned_sustain_inner`](Self::trigger_zoned_sustain_inner)).
    id_scratch: [String; 3],
    /// Pool of monophonic legato lines (see [`LineId`]). Line 0 is the
    /// default line used by the channel-less legacy API, so live single-line
    /// behavior is unchanged. The document scheduler (or a future
    /// auto-divisi allocator) addresses lines explicitly via the `_line`
    /// method variants.
    lines: Vec<LegatoLine>,
    /// The line the current dispatch is acting on. Set by
    /// [`set_active_line`](Self::set_active_line) at every public entry
    /// point; internal trigger helpers read it for voice tagging and
    /// line-state bookkeeping.
    cur_line: LineId,
    /// Count of REACTIVE legato-path triggers (countdown armed at note-on /
    /// note-off fallback) since the counter was last reset. Document playback
    /// must keep this at 0 — every transition arrives via
    /// [`legato_prefire_line`](Self::legato_prefire_line) instead.
    reactive_legato_fires: u64,
    /// Engine frame of the most recent LIVE note-on — the live allocator's
    /// chord-window ("simultaneity") gate clock.
    live_last_onset: Option<u64>,

    /// True when the source pack is a percussion / drum-kit library
    /// (`category` ~ "drum-kit", or a percussion `instrument`). Percussion
    /// engines always play zones at natural pitch — the incoming note is a
    /// trigger selector, never a transpose.
    percussion: bool,
    /// True when every zone shares a single `key_min` (single-articulation
    /// drum: kick, tom). Such an engine fires on *any* routed note, so the
    /// preset's `note_routing` is the sole authority for which note plays it.
    single_attack_key: bool,
    /// When set, this engine fires only zones whose `articulation` matches
    /// (case-insensitive), ignoring the incoming key. Lets one drum pack be
    /// addressed as several performance pieces (hats Closed vs Open, …).
    pinned_articulation: Option<String>,
    /// Per-trigger articulation override, set for the duration of a single
    /// `note_on_articulated` call so one shared engine can serve many routed
    /// notes (each route picks the articulation). Takes precedence over
    /// `pinned_articulation`; always cleared after the trigger.
    trigger_articulation: Option<String>,
    /// Engine-wide choke group (pre-hashed). When set, voices join this group
    /// so they can be silenced by a later choking hit. `None` = polyphonic
    /// (kick/snare/toms ring freely).
    engine_choke_group: Option<u64>,
    /// Which articulations actually *trigger* the choke (silence the group).
    /// Empty + a set group = monophonic: every hit chokes (hi-hats — any hit,
    /// incl. pedal, cuts the ringing hat). Non-empty = only these articulations
    /// choke (cymbals: only "Choke" stops the ringing crash; crashes overlap).
    /// Lowercased for case-insensitive matching.
    engine_choke_on: Vec<String>,

    /// The ACTIVE line's CC1 value [0–127] — a mirror of
    /// `lines[cur_line].cc1`, refreshed by `set_active_line` so the many
    /// internal readers stay line-correct without threading a line id
    /// through every helper. Writes go through both (see `cc_line`).
    cc1: u8,
    /// The ACTIVE line's CC2 value — same mirror discipline as `cc1`.
    cc2: u8,
    /// Current CC58 value, selects articulation / legato mode.
    cc58: u8,
    /// Pending CC58 keyswitch GROUP (index into `spec.keyswitch.notes`) whose
    /// concrete articulation is resolved by NOTE velocity at note-on — for CC58
    /// bands that name a velocity-split group rather than one articulation
    /// (Trills → HTrills/WTrills, Marcato overlay variants → Marcato). `None`
    /// when the last CC58 selected a single articulation directly. Mirrors how
    /// the velocity-sensitive keyswitch NOTES resolve (`try_keyswitch`), giving
    /// CC58 the same per-note-velocity behaviour as playing the KS note.
    pending_cc58_group: Option<usize>,
    /// Latched-CC articulation selector, resolved once from the spec
    /// (`selector uacc` → CC number + code → articulation-id map). The CC's
    /// latched VALUE selects the articulation for subsequent notes, exactly
    /// like a keyswitch latch. `None` = not configured (default) — behaviour
    /// is bit-identical to before the selector existed.
    // r[impl signal.sampling.articulation.select]
    latched_cc_selector: Option<crate::spec::LatchedCcSelector>,
    /// Master output volume [0.0, 1.0] from CC11 (CSS "Volume"). 1.0 = full.
    cc11_volume: f32,
    /// Where the last block left it: the next glides from here.
    cc11_heard: f32,
    /// Portamento glide volume [0.0, 1.0] from CC5 (CSS "Portamento Volume").
    cc5_porta_volume: f32,
    cc_values: [u8; 128],
    /// Each (articulation, dynamic) layer's group insert chain (spec
    /// `group_fx`), built once for the patch.
    insert_plans: Vec<(String, String, std::sync::Arc<inserts::InsertPlan>)>,
    channel_aftertouch: u8,
    poly_aftertouch: [u8; 128],
    /// CC64 (sustain pedal) held state.
    cc64_held: bool,
    /// Raw CC64 value. 1..63 is treated as half-pedal damping, >=64 as full hold.
    cc64_value: u8,
    /// Lightly-smoothed recent note-on velocity — a proxy for how hard the
    /// player is currently playing. Drives velocity-scaling of note-independent
    /// ambience (pedal / mechanical noise) so soft passages get soft noise.
    recent_velocity: u8,
    /// Per-note strike (note-on) velocity, kept until the note releases. The
    /// release tail's dynamic + gain follow this, NOT the note-off velocity —
    /// controllers routinely send 0/64 "no info" on note-off, and a soft note
    /// must get a soft release or the key-up/mechanical noise drowns it out.
    note_strike_vel: [u8; 128],
    /// Release/key-up-noise level *relative to the note body* that played
    /// (linear; default -10 dB, matching Keyscape). Applied to the body's
    /// measured peak at note-off so the release always sits under the note.
    release_gain: f32,
    /// Level of every key-up release voice this engine spawns (linear; 1 =
    /// as mapped, 0 = none) — an Omnisphere layer's soundsource Release
    /// Volume (`relVol`).
    release_level: f32,
    /// Scale each key-up release by how far the note's body has decayed
    /// (an Omnisphere soundsource's release follows the note it ends).
    release_follows_body: bool,
    /// Polyphony in NOTES (a patch's voice count); `None` = the pool's own
    /// voice cap only.
    max_notes: Option<usize>,
    /// Mechanical pedal-noise level (linear; default -20 dB). Absolute, scaled
    /// by recent playing velocity.
    mech_noise_gain: f32,
    /// Felt / sustain pedal-noise level (linear; default -20 dB).
    pedal_noise_gain: f32,
    /// While the sustain pedal is held, libraries with distinct pedal-down
    /// body samples (e.g. Keyscape `lacrped`) swap `articulation` to the
    /// pedal variant. The original (no-pedal) ID lives here so we can snap
    /// back on pedal-up. `None` when the active articulation isn't a pedal
    /// swap — i.e. normal play.
    no_pedal_articulation: Option<Name>,
    /// Whether Con Sordino mode is active. When true, `articulation` holds the
    /// sordino artic ID (e.g. `"SordVibsus"`); switching modes remaps it.
    con_sordino: bool,
    /// Whether legato processing is enabled. When false, every note-on triggers
    /// a fresh sustain even if notes are held (equivalent to "Legato Off" in CSS).
    legato_enabled: bool,
    /// True = expressive mode (3 zones, 333/250/100ms), false = low-latency (2 zones, 100/150ms).
    /// What CC58 / keyswitches REQUESTED; [`PlayMode`] decides whether the
    /// request is honored — `StrictLive` plays low-latency no matter what.
    legato_expressive: bool,
    /// Automatic mode policy — see [`PlayMode`]. Default: `StrictLive`.
    play_mode: PlayMode,
    /// The patch's live version ([`crate::spec::LiveSpec`]) plays what
    /// `StrictLive` gets: a legato transition fires at the key, entered its
    /// live length before its arrival, with no velocity delay; fresh
    /// attacks trimmed. Off (the default): the historical reactive path.
    /// A player whose live input never sees the future turns it on
    /// ([`set_live_profile`](SampleEngine::set_live_profile)).
    live_profile: bool,
    /// The instance's own word on the live version, over the patch's
    /// ([`set_live_override`](SampleEngine::set_live_override)).
    live_override: crate::spec::LiveOverride,
    /// Offline (no deadline): a sample not yet resident is decoded where the
    /// note needs it, instead of the note dropped while it warms
    /// ([`set_decode_on_miss`](SampleEngine::set_decode_on_miss)).
    decode_on_miss: bool,

    /// CSS "Releases on/off" (`$4p5kj`, spec §6). Default **off** — a released
    /// held note fades naturally with no recorded release-tail sample. When
    /// enabled the sustain articulation's `release_artic` fires on note-off.
    releases_enabled: bool,
    /// When `Some((delay_frames, fade_frames))`, sustain-layer voices spawned
    /// during this dispatch start muted and fade in underneath — the CSS
    /// legato handoff (spec §2.1 step 7 / `CSS_W`). Set for the duration of the
    /// legato sustain spawn and cleared immediately after. `None` = normal
    /// attack (first note / polyphonic sustain).
    /// CSS two-stage destination swell params `(delay, stage1_run, stage1_denom,
    /// stage2)` in frames (KSP §3). A single-stage fade is `(delay, f, f, 0)`.
    sustain_fade_in: Option<(usize, usize, usize, usize)>,
    /// Per dynamic layer overrides of `sustain_fade_in` for the voices
    /// being spawned (`KontaktTransitionSpec::body_handoff`).
    /// The last field: the layer's entry offset (frames,
    /// `BodyHandoffSpec::offset_ms`), added to `spawn_extra_start`.
    sustain_fade_in_by_dyn: Vec<(String, String, (usize, usize, usize, usize), usize)>,
    /// When true, sustain-layer voices spawned during this dispatch carry the
    /// −6 dB `$3tsb0` legato makeup (`LegatoEngineSpec::sustain_trim_db`) — the KSP
    /// `change_vol(%grhcg,$3tsb0*100)` on the held legato tone. Set only around
    /// the `trigger_zoned_sustain` inside a legato handoff so a legato-connected
    /// note ends up ~6 dB below a fresh first note. `false` = first note /
    /// polyphonic sustain (full `PerformanceSpec::sustain_makeup_db`).
    legato_sustain: bool,
    /// The `$3tsb0` −6 dB connected-sustain TRIM (+ its bloom) is CONDITIONAL:
    /// CSS applies it only to connected notes in velocity zones 1-2, and EXEMPTS
    /// zone-3 hard attacks (`$x0jlu`=0) and the first note of a phrase (KSP §7.2).
    /// Set alongside `legato_sustain` but only when the attack velocity is in
    /// zone 1-2; the crossfade-fill still applies to every connected note.
    legato_trim: bool,
    /// The NI-piano Color / Dynamic Range controls, when this engine is
    /// hosting one of those libraries. `None` for everything else, which is
    /// most things — see [`crate::piano_voice`].
    piano_voice: Option<crate::piano_voice::PianoVoice>,
    /// Per key: the velocity it was last struck at (after the piano voice's
    /// Color shift) and that note's piano trim — the NI release law's
    /// inputs, still needed after note-off has cleared `held_notes`.
    strike: [(u8, f32); 128],
    /// The NI piano's per-key tuning (cents), from its note-on law —
    /// every voice of the key (body and release) carries it.
    piano_key_cents: [f32; 128],
    /// Gain trim (dB) the piano controls computed for the note currently being
    /// dispatched, folded into the voice gain at spawn.
    ///
    /// A field rather than a parameter because `note_on` reaches `spawn_zone_voice`
    /// through several layers (divisi, legato, line dispatch) that have no
    /// business knowing about it, and the whole path is synchronous within one
    /// `note_on` call — it is set immediately before dispatch and consumed
    /// during it.
    piano_trim_db: f32,
    /// `$1z3x0` — the AB-volume offset `change_vol`'d onto the connected body
    /// (see [`Engine::css_ab_dip_db`]). Applied on its own, NOT gated on
    /// `legato_trim`: in the script the `$3tsb0` chord trim and this dip are
    /// separate writes to the same variable in separate branches.
    legato_attack_dip_db: f32,
    /// `$0nind` — the anchor the AB dip measures `elapsed` from. Set to the
    /// note time at a phrase start (script 17528, under the `%f4tl5[$cztyy]=0
    /// and $4pcsa<2` gate), then pushed to `now - $xu41m` by any note that
    /// lands outside the window.
    ab_anchor_frame: u64,
    /// Portamento micro-glide `(start_cents, frames)` for the incoming legato
    /// voices (CSS `$ma0b1`/`$1mwwo`/`$ruv02`, KSP §3.2) — the arriving note
    /// starts detuned toward the departed note and scoops to true pitch. Set
    /// around the legato spawn, applied in `spawn_zone_voice_at`.
    legato_glide: Option<(f32, usize)>,
    /// Gain envelopes (`flex`, `flex2`) for the sustain layers spawned next —
    /// a CSS marcato transition's CC-driven body envelopes.
    sustain_flex: Option<(Option<voice::FlexEnv>, Option<voice::FlexEnv>)>,
    /// `group_curve_gain` ignores CC2 tables while set (see its use).
    curves_cc1_only: bool,
    /// `PerformanceSpec::trill_pair`: the first key waiting for its partner
    /// `(note, velocity, frame)`, and the trill note due `(frame, note,
    /// velocity, articulation)`.
    pub(crate) trill_first: Option<(u8, u8, u64)>,
    pub(crate) trill_due: Option<(u64, u8, u8, Name)>,
    /// The release is the player's own, not the pack's.
    pub(crate) own_release: bool,
    pub(crate) trill_bypass: bool,
    /// The running `ArticulationSpec::phrase` (see `phrase.rs`), and the
    /// first RR the last phrase played.
    pub(crate) phrase: Option<phrase::PhraseRun>,
    pub(crate) phrase_last_first: u8,
    /// The 0-based RR index the next short plays (a phrase hit).
    pub(crate) phrase_rr: Option<usize>,
    /// Keys a trill pair absorbed without sounding them (their key-up is a
    /// no-op; the trill note is the lower key's).
    pub(crate) trill_silent: [bool; 128],
    /// Keys whose line a later note took while they sounded: their voices
    /// are on a line that isn't theirs.
    pub(crate) stolen: [bool; 128],
    /// Being told where a controller is ([`told_cc`](Self::told_cc)).
    pub(crate) told: bool,
    /// The marcato overlay switch (CC58 "with overlay" / "no overlay"; the
    /// shipped default is on), and whether the last marcato transition was
    /// hard (`$kbqnb`, which picks the overlay type).
    pub(crate) marcato_overlay: bool,
    pub(crate) marcato_kbqnb: bool,
    /// Skip the random short detune (the overlay plays untuned).
    pub(crate) suppress_random_tune: bool,
    /// CSS `%jcxqm` two-stage transition fade-in `(stage1_run, stage1_denom,
    /// stage2)` in frames — the transition voice EMERGES via the swell, not a
    /// 25 ms declick (the `NVLeg` sample has no silent head; it starts ~-16 dB, so
    /// a fast declick reads as an artificial onset). Set around the transition
    /// spawn; the `start_hold` provides the silent pre-roll before it.
    transition_fade: Option<(usize, usize, usize)>,
    /// Frames the next voice's amp envelopes start along their timeline:
    /// a live transition's skipped lead-in (set around its spawn only).
    spawn_env_skip: usize,

    /// Notes currently held down: MIDI note → velocity. Shared across lines
    /// (keys are physical); per-line press order lives in `LegatoLine::order`.
    held_notes: HashMap<u8, u8>,
    /// Per-note onset frame (engine time) — drives the decoded release-sample
    /// held-time gain curve (`%ru5pa`, §11: −6 dB at 10 ms held → 0 dB ≥ 1 s).
    note_on_frame: HashMap<u8, u64>,
    /// Notes for which `trigger_short`'s body voice actually spawned
    /// (i.e. the body sample was decoded and resolve succeeded). Used to
    /// gate the release-tail voice on note-off: if the body never sounded
    /// we don't want to play just the mechanical release click in
    /// isolation, which sounds buggy.
    body_voiced: std::collections::HashSet<u8>,
    /// Note-off velocities captured while the sustain pedal is held.
    deferred_note_off_velocities: HashMap<u8, u8>,

    /// Running render position in frames since construction — advanced by
    /// every `render`/`render_multi` call. Document-mode schedulers and the
    /// legato fire log use it as a stable per-engine clock.
    frames_rendered: u64,
    /// When true, every legato transition firing is appended to
    /// `legato_fire_log` (up to `LEGATO_FIRE_LOG_CAP`). Off by default —
    /// enabled by tests and offline document renders only.
    legato_fire_log_enabled: bool,
    /// Playback-emitted marker log (see [`EmittedMarker`]); enabled by
    /// offline document renders / tests, drained per rendered block.
    emitted_marker_log_enabled: bool,
    emitted_markers: Vec<EmittedMarker>,
    /// Recorded legato transition firings (see [`LegatoFireEvent`]).
    legato_fire_log: Vec<LegatoFireEvent>,
    /// Predicted heard-arrival frame of the most recent transition spawn
    /// (see [`LegatoFireEvent::arrival`]); written by
    /// `spawn_transition_voice`, harvested by `fire_legato_with_lead` into
    /// the fire log entry.
    last_arrival_prediction: u64,
    /// When true, every voice spawn / note-off / transition is appended to
    /// `trace` — the structured render trace (see [`trace`]). Off by default.
    trace_enabled: bool,
    /// Pure sample-playback mode: strips the naturalism layers so a held note
    /// is ONE looped sample at a straight gain (no CC1 multi-layer dynamic
    /// crossfade, no `ENV_FLEX` amp envelope, no legato −6 dB sustain trim +
    /// slow bloom). CC1 still SELECTS the dynamic layer. A clean
    /// Kontakt-CSS-correct baseline to build naturalism back onto. Off by
    /// default (the full engine behaviour).
    pure_playback: bool,
    /// Structured render trace: which files played, when, loop points, gains,
    /// transitions. Populated only while `trace_enabled`. Behind a `RefCell`
    /// so the `&self` voice-resolution path can record spawns/misses.
    trace: RefCell<RenderTrace>,
    /// Monotonic voice id source for trace correlation.
    next_voice_id: Cell<u64>,
    /// Trace ids of voices whose `VoiceSpawn` was recorded and whose `VoiceEnd`
    /// hasn't fired yet (the per-block end sweep drains this).
    traced_alive: RefCell<std::collections::BTreeSet<u64>>,
    /// Scratch for the end sweep (avoids per-block allocation).
    trace_alive_scratch: RefCell<Vec<u64>>,

    /// Con Sordino bus-level filter (placeholder lowpass — see filter.rs).
    sord_filter: BiquadFilter,

    /// Fade duration (frames) applied to old sustain when legato fires.
    legato_fade_frames: usize,
    /// Ramp length (frames) for CC1 gain updates.
    cc1_ramp_frames: usize,
    /// One-shot ramp override for the NEXT `update_sustain_gains` — set by the
    /// CC handlers so a CC2 change re-levels over its decoded 1000 ms lag while
    /// CC1 keeps the 120 ms lag. `None` = the CC1 default.
    next_cc_ramp: Option<usize>,
    /// Velocity of the most recent note-on — drives the fresh-sustain attack
    /// scaling (velocity zone × CC1, param-test S13 calibration).
    last_velocity: u8,
    /// Default release duration (frames) for sustain voices.
    release_frames: usize,
    /// Attack envelope (frames) ramped in on sustain onset. 0 = the sample's
    /// natural attack (CSS attack parameter; user-adjustable).
    attack_frames: usize,
    /// Decay (frames) and sustain level (0..=1) of the zone voices' ADSR —
    /// see `Voice::with_decay`. `(0, 1.0)` = none, the sample as recorded.
    decay_frames: usize,
    sustain_level: f32,
    /// Zone voices' breakpoint amplitude envelope (an Omnisphere layer's
    /// AENV) — see `Voice::with_amp_points`. `None`: the ADSR above.
    amp_points: Option<std::sync::Arc<crate::native::breakpoints::Breakpoints>>,
    /// Omnisphere's amp velocity law on zone voices, `1 − s + s·v²` with
    /// `v = vel/127`; `None` leaves velocity to pick the layer only.
    velocity_sens: Option<f32>,
    /// Pick zones as if played at this velocity — one dynamic layer of a
    /// multi-dynamic source (an Omnisphere "Choir Men Ohs - mf").
    zone_velocity: Option<u8>,
    /// Harmonia: extra voices at `(interval semitones, level, pan)` on top of
    /// the played one — an Omnisphere sample layer's (up to four).
    harmonia: Vec<(f32, f32, f32)>,
    /// Transpose zones by playback rate (resampling, as Omnisphere and
    /// Keyscape do) instead of the time-preserving shifter.
    resample_transpose: bool,
    /// Timbre Shift (semitones): zones are picked for `note − shift` and
    /// played at `note`, so a positive shift plays a lower key pitched up.
    timbre_shift: i32,
    /// Zone voices' filter envelope: `(ADSR, amount, cutoff Hz)`. `None` or
    /// amount 0 = no per-voice filter (and no cost).
    filter_env: Option<(crate::native::AdsrParams, f32, f32)>,
    /// The voice filter's resonance and key tracking (0..1 each). Key
    /// tracking alone also switches the voice filter on.
    filter_res: f32,
    filter_keytrack: f32,
    /// Vibrato for zone voices; depth 0 = none.
    vibrato: voice::Vibrato,
    /// The pitch wheel's factor and the transpose/fine-tune ratio, applied
    /// together as the voices' bend.
    wheel_bend: f64,
    tune_ratio: f64,
    /// Modulation on top: a pitch offset (semitones) and the voice filter's
    /// cutoff offset (octaves), written per block by the mod engine.
    pitch_mod_st: f32,
    cutoff_mod_oct: f32,
    /// Unison playback: `(voices, detune cents, stereo width)`. Every zone
    /// trigger spawns `voices` copies spread symmetrically across ±detune/2
    /// cents and panned by `width`, level-compensated 1/√n. `(1, _, _)` = off.
    unison: (u8, f32, f32),

    /// Round-robin counter for zone mode. Increments on every zoned note-on
    /// regardless of (note, velocity) so RR cycling within a matching zone set
    /// behaves as expected when the same key is repeatedly struck.
    zone_rr_counter: usize,
    /// The sustain bodies' round-robin counter (no per-note classes), apart
    /// from the shorts' `zone_rr_counter`.
    sustain_rr_counter: usize,
    /// `LegatoEngineSpec::first_note_variants` counter (KSP `$2ekvq`).
    pub(crate) variant_counter: usize,
    /// Velocity whose `ZoneSpec::variant_starts` entry the sustain body being
    /// spawned right now starts at (set only around a loud first note).
    pub(crate) spawn_variant: Option<u8>,
    /// Inside a Kontakt-model legato transition: the body being spawned is the
    /// DESTINATION body, not a first note (no first-note variant/mute logic).
    pub(crate) in_transition: bool,
    /// Per-note-class round-robin counters (`ArticulationSpec::rr_per_note`),
    /// keyed by zone root key.
    pub(crate) note_rr: [u8; 128],
    /// Per-note-class RR counters of the `rr_per_note` shorts (CSS Sfz,
    /// Bartok pizz: KSP `%nkhtz[%dtnvu[note]]`), reset by CC59.
    pub(crate) short_key_rr: [u8; 128],
    /// The fretboard stage's memory (`fretboard.rs`).
    pub(crate) fret: fretboard::FretState,
    /// `ArticulationSpec::rr_sequence` state: the counter per (articulation,
    /// velocity band) and the last RR per (articulation, band, note-class).
    pub(crate) seq_rr_counter: HashMap<(String, usize), usize>,
    pub(crate) seq_rr_last: HashMap<(String, usize, u8), u8>,
    /// Engine frame each key last struck a short (random-tune gate).
    pub(crate) short_key_frame: [Option<u64>; 128],
    /// Random-tune draws to use instead of the generator, in order (tests
    /// replaying a reference render's draws).
    pub(crate) forced_tunes: VecDeque<i8>,
    /// Random pitch-envelope draws `(cents, decay_ms)` to use instead of the
    /// generator, in order (`RandomPitchEnvSpec`; null-test replay).
    pub(crate) forced_pitch_envs: VecDeque<(f32, f32)>,
    /// The current random pitch-envelope draw: `(note, frame)` of the strike
    /// that drew it (the layers of one strike share it) and `(cents,
    /// decay_ms)`, kept for strikes the gate skips.
    pub(crate) pitch_env_draw: Option<((u8, u64), (f32, f32))>,
    /// Engine frame each key last drew a random pitch envelope (its gate).
    pub(crate) pitch_env_key_frame: [Option<u64>; 128],
    /// The detune (cents) of the body being spawned
    /// (`ArticulationSpec::held_random_tune_cents`); 0 outside a spawn.
    pub(crate) body_tune_cents: f32,
    /// Legato zone-2 body-variant draws to use instead of the generator.
    pub(crate) forced_variants: VecDeque<u8>,
    /// Forced loud first-note attack draws (index into the zone's range).
    pub(crate) forced_attacks: VecDeque<u8>,
    /// `MarcatoTransitionSpec::body_offset_random_ms` draws (ms) to replay.
    pub(crate) forced_offsets: VecDeque<u16>,
    /// Forced random short RR draws (0-based, wrapped to the RR count).
    pub(crate) forced_rrs: VecDeque<u8>,
    /// `ArticulationSpec::rr_random_avoid_last` history: the RRs each key
    /// last played, newest first (`u8::MAX` = none).
    pub(crate) short_rr_hist: [[u8; 4]; 128],
    pub(crate) tune_rng: u64,
    /// The short sequence counters' start (`CC59 mod 16`).
    pub(crate) seq_rr_base: usize,
    /// Gain for the release sample being spawned right now, replacing the
    /// held-time law (the in-phrase release's flat level).
    pub(crate) release_gain_override: Option<f32>,
    /// The release context a connection sets around its `spawn_release`
    /// (`ReleaseByHeldSpec`); `None` = decided at note-off.
    pub(crate) release_context: Option<crate::spec::ReleaseContext>,
    /// Frames a release spawned now waits beyond `release_delay_ms` (the
    /// transition's in-phrase release delay).
    pub(crate) release_extra_hold: usize,
    /// Extra file frames the sustain body being spawned right now is entered
    /// at (the >1-octave transition body's 75 ms offset).
    pub(crate) spawn_extra_start: usize,
    /// The next spawns' time stretch (1.0 = none) and linear fade-in
    /// frames (0 = none): a script's `ENGINE_PAR_SPEED` and `fade_in`.
    pub(crate) spawn_stretch: f64,
    pub(crate) spawn_fade_in: usize,
    /// A script's monophonic legato (`script_legato.rs`).
    pub(crate) script_leg: script_legato::ScriptLegState,
    /// Which controllers have been sent (else a spec's shipped value holds).
    pub(crate) cc_sent: [bool; 128],
    /// Kontakt's KSP `random()` state when a render pins the script's
    /// draws (`set_script_seed`); `None` draws from the engine's own.
    pub(crate) ksp_state: Option<u32>,
    /// The last random round robin (`rr_random_global`).
    pub(crate) rr_global_last: u8,
    /// A script's ensemble of players (`PlayersSpec`, `players.rs`).
    pub(crate) players: players::PlayersState,
    /// What the player whose voice is being spawned adds (`players.rs`).
    pub(crate) spawn_player: Option<players::PlayerMods>,
    /// The latched release type once a type key set it (`ReleaseTypesSpec`;
    /// else the shipped one), and a one-shot override for the next release.
    pub(crate) release_type_latched: Option<u8>,
    pub(crate) release_override: Option<u8>,
    /// The next spawns' `(hold, fade)` script fade (`Voice::with_delayed_fade`).
    pub(crate) spawn_delayed_fade: Option<(usize, usize)>,
    /// The articulation of the last note played (`artic_change_fade_ms`).
    pub(crate) last_note_artic: Option<Name>,
    /// Which keys are down, whatever they play (`KeynoiseSpec::force_key`).
    pub(crate) keys_down: [bool; 128],
    /// The host's tempo, µs per quarter note (`set_host_tempo`).
    pub(crate) quarter_us: u32,
    /// Per key, what each of its sounding note-ons played, for a script
    /// release sample (`ArticulationSpec::release_sample`): (articulation,
    /// dynamic, velocity). A key's note-off releases every one of them
    /// (KONTRA running MOJO 2's script: a key struck again while held plays
    /// two release samples at the first note-off, none at the second).
    pub(crate) release_sample_notes: Vec<ReleaseRecords>,
    /// Per key, the strike of its latest note-on: the one body a MOJO-style
    /// script tracks per key (`%gbku1[10·note]`), which every release of
    /// that key fades; earlier bodies of a re-struck key end with their
    /// envelope instead.
    pub(crate) release_body_strike: Vec<Option<u32>>,
    zone_rr_random_state: u64,
    /// Last-used RR slot per (trigger, note, velocity), keyed by a packed
    /// integer so note-on allocates nothing (was a `format!`-built String key).
    zone_rr_last_slots: HashMap<u64, u32>,
    /// Test/render override: when `Some(slot)`, every RR-bearing trigger (shorts,
    /// legato transitions, releases) is pinned to this slot instead of cycling /
    /// randomising. Used by the A/B null harness to sweep round-robins and align
    /// our RR ordering with a deterministic CSS render (CC59 cycle). `None` =
    /// normal CC59 / cycle / random behaviour.
    forced_rr: Option<u32>,
    /// The turn of the note being played now (`turns.rs`).
    turn: Option<::midi::Turn>,
    /// The next note-on's.
    next_turn: Option<::midi::Turn>,
    /// Each key's last strike's, for its key-up.
    key_turns: Vec<Option<::midi::Turn>>,
    /// How hard a short is played for its note, in percent: 100, unless it
    /// is an overlay.
    overlay_scale: u8,
    /// Document-scheduler arrival alignment for the CURRENT dispatch: wall
    /// frames from now to the note's grid tick (the schedule's pre-roll
    /// lead). While `Some`, every attack voice spawned is held back by
    /// `lead − its zone's measured heard-arrival` (see
    /// `ZoneSpec::arrival_ms`) so the heard arrival lands exactly ON the
    /// tick — per round-robin, per mic, per dynamic layer. `None` = live /
    /// legacy dispatch (voices start immediately).
    spawn_align_lead: Option<u64>,
    /// Extra frames every voice spawned right now is held back (the release
    /// sample's `release_delay_ms`); 0 otherwise.
    pub(crate) spawn_extra_hold: usize,
    /// The next spawn's `start_offset` is a script `play_note` offset: no
    /// declick beyond the voice's own envelope (`fretboard.rs`).
    pub(crate) spawn_script_offset: bool,
    /// The fretboard's current step already waited its onset delay.
    pub(crate) fret_no_hold: bool,
    /// A linear fade-in for the next spawn (frames), Kontakt's `fade_in`
    /// as the fretboard stage plays it (`fretboard.rs`): the voice's attack
    /// is this long. 0 = none. Apart from `spawn_fade_in`, a script
    /// legato's `fade_in`, which ramps the voice's gain under its attack:
    /// each is matched to its own Kontakt references.
    pub(crate) spawn_fade_attack: usize,
    /// The next spawn's pan instead of its zone's (`fretboard.rs` tracks).
    pub(crate) spawn_pan: Option<f32>,
    /// Cents added to the next spawn's tune (`fretboard.rs`).
    pub(crate) spawn_tune_cents: f32,
    /// Transition-spawn arrival override (ms of sample time) for the
    /// diagnostic semantics sweep — set by `spawn_transition_voice` so the
    /// alignment hold uses the SAME re-interpreted arrival the prefire lead
    /// was computed from. `None` in normal operation.
    spawn_arrival_override_ms: Option<f32>,

    /// Reusable scratch for the zoned trigger path so note-on doesn't allocate.
    /// Drained/refilled each note-on via `mem::take` + restore.
    zone_choked_scratch: Vec<u64>,
    zone_capped_scratch: Vec<(u64, usize)>,

    /// Mic ids in spec declaration order. Empty when the library has no
    /// `mics` array. Used to map a zone's `mic` string to a stable index
    /// the renderer can splay across per-mic buffers.
    mic_ids: Vec<String>,

    // Miss telemetry — interior-mutable so `make_voice`/`record_*` are `&self`.
    cache_misses: Cell<usize>,
    sample_misses: Cell<usize>,
    recent_cache_misses: RefCell<VecDeque<Miss>>,
    recent_sample_misses: RefCell<VecDeque<Miss>>,
}

impl SampleEngine {
    /// Create a new engine for the given patch, sample rate, section, and mic.
    ///
    /// `section_id` — one of the spec's `[[section]]` IDs (e.g. `"1v"`).
    /// `mic_id`     — one of the spec's `[[mic]]` IDs (e.g. `"Mix"`).
    pub fn new(patch: PlayerPatch, sample_rate: u32, section_id: impl Into<String>, mic_id: impl Into<String>) -> Self {
        // The loop regions' lock taken once here, on the loading thread:
        // where std's mutex is a pthread one (macOS) it's made on its first
        // lock, which must not be the audio thread's `try_lock`.
        #[allow(clippy::disallowed_methods, reason = "loading, not the audio thread")]
        drop(LOOP_REGIONS.lock());
        let section = section_id.into();
        let mic = mic_id.into();
        let variant_init = usize::from(patch.spec.legato_cfg().first_note_variant_init);
        // An NI Essential Piano pack plays through its instrument's script
        // (Color / Dynamic Range offsets) from load, whichever path built it
        // — a keys layer or the bank. Anything else plays flat.
        let piano_voice = if patch.spec.vendor.to_ascii_lowercase().contains("native") {
            crate::piano_voice::PianoOffsets::for_library(&patch.spec.name).map(crate::piano_voice::PianoVoice::new)
        } else {
            None
        };

        // Default to a playable articulation. Sustain is preferred; if the
        // spec has no Sustain (e.g. Keyscape Rhodes — all samples are
        // OneShot strikes plus Release tails), fall back to any kind that
        // can be triggered directly by note-on. Release/Legato are NOT
        // triggered by note-on (they fire on note-off / from another voice),
        // so picking one of those as the default produces silence.
        // Skip articulations whose IDs name mechanical-action / key-release
        // layers — those are companions, not the playable body. Without
        // this, Keyscape Classic ships `clrmchr03` (mechanical) alphabetically
        // before `clrr10` (the actual Rhodes body) and the picker locks onto
        // the mechanical noise.
        let articulation = default_articulation(&patch.spec).unwrap_or_default();

        let legato_fade_frames = ms_to_frames(patch.spec.legato_cfg().transition_fade_ms, sample_rate);
        let cc1_ramp_frames = ms_to_frames(patch.spec.performance.voice_timing.cc1_lag_ms, sample_rate);
        // Library-authored defaults (CSS: 198 ms arco-attack bloom / 400 ms
        // note-off overlap) — callers can still override via
        // `set_attack_frames` / `set_release_frames`.
        let sord = patch.spec.performance.sordino_filter.clone();
        let release_frames = ms_to_frames(
            patch
                .spec
                .performance
                .release_ms
                .unwrap_or(patch.spec.performance.voice_timing.noteoff_fade_ms),
            sample_rate,
        );
        let spec_attack_frames = patch.spec.performance.attack_ms.map_or(0, |ms| ms_to_frames(ms, sample_rate));
        let cache = match (patch.shared_cache.clone(), patch.pack.clone()) {
            (Some(shared), _) => shared,
            (None, Some(pack)) => SampleCache::with_pack(pack),
            (None, None) => {
                // The prepared-cache dir is a native (on-disk) concept —
                // `engine-native` only. Wasm patches always carry a pack.
                #[cfg(not(target_arch = "wasm32"))]
                {
                    SampleCache::with_prepared(patch.prepared_cache_dir.as_deref())
                }
                #[cfg(target_arch = "wasm32")]
                {
                    SampleCache::new()
                }
            }
        };

        let mic_ids: Vec<String> = patch.spec.mics.iter().map(|m| m.id.clone()).collect();

        let percussion = spec_is_percussion(&patch.spec);
        // Single-articulation drum: every zone sits on one key (kick, tom).
        // Such a pack should fire on whatever note the preset routes to it.
        let single_attack_key = {
            let mut iter = patch.spec.zones.iter().map(|z| z.key_min);
            match iter.next() {
                Some(first) => iter.all(|k| k == first),
                None => false,
            }
        };

        // Resolve keyswitch note names → MIDI numbers once (C0 = 12).
        let keyswitch_notes: HashMap<u8, usize> = patch
            .spec
            .keyswitch
            .as_ref()
            .map(|ks| {
                ks.notes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, kn)| crate::midi::note_name_to_midi(&kn.note).ok().map(|n| (n, i)))
                    .collect()
            })
            .unwrap_or_default();

        // Resolve the latched-CC articulation selector once (control-path
        // lookups stay allocation-free at runtime).
        let latched_cc_selector = patch.spec.latched_cc_selector();
        let zone_keys = zone_key_index(&patch.spec.zones, ZoneTrigger::Attack);
        let release_keys = zone_key_index(&patch.spec.zones, ZoneTrigger::Release);
        let (zone_mic_rank, mic_rank_names) = zone_mic_ranks(&patch.spec.zones);

        let mut engine = Self {
            zone_keys,
            release_keys,
            zone_mic_rank,
            mic_rank_names,
            zoned_pairs: Vec::with_capacity(64),
            zoned_idx: Vec::with_capacity(64),
            zoned_groups: Vec::with_capacity(16),
            rr_slots_scratch: Vec::with_capacity(32),
            patch: std::sync::Arc::new(patch),
            loop_requests: loop_queue(),
            cache,
            voices: VoicePool::new(),
            bend_range_st: 2.0,
            rr: RefCell::new(RrCounters::new()),
            sample_rate,
            section: section.into(),
            articulation: name(&articulation),
            mic: mic.into(),
            solo_mic: None,
            keyswitch_notes,
            play_direction: "up",
            id_scratch: core::array::from_fn(|_| String::with_capacity(ID_CAPACITY)),
            lines: (0..MAX_LINES).map(|_| LegatoLine::default()).collect(),
            cur_line: 0,
            reactive_legato_fires: 0,
            live_last_onset: None,
            percussion,
            single_attack_key,
            pinned_articulation: None,
            trigger_articulation: None,
            engine_choke_group: None,
            engine_choke_on: Vec::new(),
            cc1: 64,
            cc2: 0,
            cc58: 0,
            pending_cc58_group: None,
            latched_cc_selector,
            cc11_volume: 1.0,
            cc11_heard: 1.0,
            cc5_porta_volume: 1.0,
            cc_values: [0; 128],
            channel_aftertouch: 0,
            poly_aftertouch: [0; 128],
            cc64_held: false,
            cc64_value: 0,
            recent_velocity: 90,
            note_strike_vel: [0; 128],
            // Keyscape defaults: release -10 dB, mechanical -20 dB, pedal -20 dB.
            release_gain: db_to_gain(-10.0),
            release_level: 1.0,
            release_follows_body: false,
            max_notes: Some(DEFAULT_MAX_NOTES),
            mech_noise_gain: db_to_gain(-20.0),
            pedal_noise_gain: db_to_gain(-20.0),
            no_pedal_articulation: None,
            con_sordino: false,
            legato_enabled: true,
            legato_expressive: false, // default: low-latency mode
            play_mode: PlayMode::StrictLive,
            live_profile: false,
            live_override: crate::spec::LiveOverride::default(),
            decode_on_miss: false,
            // CSS "Releases" — REAL persistent value `$4p5kj = 1` (ON). The
            // recorded release tail plays on note-off (spec §6 quoted the
            // compiled default 0; the shipped preset ships it enabled).
            releases_enabled: true,
            sustain_fade_in: None,
            sustain_fade_in_by_dyn: Vec::new(),
            legato_sustain: false,
            legato_trim: false,
            piano_voice,
            strike: [(0, 0.0); 128],
            piano_key_cents: piano_voice.map_or([0.0; 128], |pv| {
                let law = crate::piano_note_law::NoteOnLaw::of(pv.offsets.piano, crate::piano_release::Snapshot::Factory);
                std::array::from_fn(|k| law.tune_cents(k as u8))
            }),
            piano_trim_db: 0.0,
            legato_attack_dip_db: 0.0,
            ab_anchor_frame: 0,
            legato_glide: None,
            sustain_flex: None,
            curves_cc1_only: false,
            trill_first: None,
            trill_due: None,
            own_release: false,
            trill_bypass: false,
            phrase: None,
            phrase_last_first: 0,
            phrase_rr: None,
            trill_silent: [false; 128],
            stolen: [false; 128],
            told: false,
            marcato_overlay: true,
            marcato_kbqnb: false,
            suppress_random_tune: false,
            transition_fade: None,
            spawn_env_skip: 0,
            sord_filter: BiquadFilter::lowpass(sord.cutoff_hz, sord.q, sample_rate),
            // Pre-size note-keyed maps to the full MIDI range so note-on never
            // reallocates them on the audio thread.
            held_notes: HashMap::with_capacity(128),
            note_on_frame: HashMap::with_capacity(128),
            body_voiced: std::collections::HashSet::with_capacity(128),
            deferred_note_off_velocities: HashMap::with_capacity(128),
            frames_rendered: 0,
            legato_fire_log_enabled: false,
            emitted_marker_log_enabled: false,
            emitted_markers: Vec::new(),
            legato_fire_log: Vec::new(),
            last_arrival_prediction: 0,
            trace_enabled: false,
            pure_playback: false,
            trace: RefCell::new(RenderTrace::default()),
            next_voice_id: Cell::new(0),
            traced_alive: RefCell::new(std::collections::BTreeSet::new()),
            trace_alive_scratch: RefCell::new(Vec::new()),
            legato_fade_frames,
            cc1_ramp_frames,
            next_cc_ramp: None,
            last_velocity: 90,
            release_frames,
            attack_frames: spec_attack_frames,
            decay_frames: 0,
            sustain_level: 1.0,
            amp_points: None,
            velocity_sens: None,
            zone_velocity: None,
            harmonia: Vec::new(),
            resample_transpose: false,
            timbre_shift: 0,
            filter_env: None,
            filter_res: 0.0,
            filter_keytrack: 0.0,
            vibrato: voice::Vibrato {
                rate_hz: 5.0,
                cents: 0.0,
                delay_frames: 0,
                sample_rate: sample_rate as f32,
            },
            wheel_bend: 1.0,
            tune_ratio: 1.0,
            pitch_mod_st: 0.0,
            cutoff_mod_oct: 0.0,
            unison: (1, 0.0, 0.0),
            zone_rr_counter: 0,
            sustain_rr_counter: 0,
            variant_counter: variant_init,
            spawn_variant: None,
            in_transition: false,
            note_rr: [0; 128],
            short_key_rr: [0; 128],
            fret: fretboard::FretState::default(),
            seq_rr_counter: HashMap::new(),
            seq_rr_last: HashMap::new(),
            short_key_frame: [None; 128],
            forced_tunes: VecDeque::new(),
            forced_pitch_envs: VecDeque::new(),
            pitch_env_draw: None,
            pitch_env_key_frame: [None; 128],
            body_tune_cents: 0.0,
            forced_variants: VecDeque::new(),
            forced_attacks: VecDeque::new(),
            forced_offsets: VecDeque::new(),
            forced_rrs: VecDeque::new(),
            short_rr_hist: [[u8::MAX; 4]; 128],
            tune_rng: TUNE_RNG_SEED,
            seq_rr_base: 0,
            release_gain_override: None,
            release_context: None,
            release_extra_hold: 0,
            spawn_extra_start: 0,
            spawn_stretch: 1.0,
            spawn_fade_in: 0,
            script_leg: script_legato::ScriptLegState::default(),
            cc_sent: [false; 128],
            ksp_state: None,
            rr_global_last: 0,
            players: players::PlayersState::default(),
            spawn_player: None,
            release_type_latched: None,
            release_override: None,
            spawn_delayed_fade: None,
            last_note_artic: None,
            quarter_us: 500_000,
            keys_down: [false; 128],
            release_sample_notes: vec![ReleaseRecords::new(); 128],
            release_body_strike: vec![None; 128],
            zone_rr_random_state: TUNE_RNG_SEED,
            zone_rr_last_slots: HashMap::with_capacity(RR_SLOTS_KEPT),
            forced_rr: None,
            turn: None,
            next_turn: None,
            key_turns: vec![None; 128],
            overlay_scale: 100,
            spawn_align_lead: None,
            spawn_extra_hold: 0,
            spawn_script_offset: false,
            fret_no_hold: false,
            spawn_fade_attack: 0,
            spawn_pan: None,
            spawn_tune_cents: 0.0,
            spawn_arrival_override_ms: None,
            zone_choked_scratch: Vec::with_capacity(16),
            zone_capped_scratch: Vec::with_capacity(16),
            mic_ids,
            insert_plans: Vec::new(),
            cache_misses: Cell::new(0),
            sample_misses: Cell::new(0),
            recent_cache_misses: RefCell::new(VecDeque::with_capacity(RECENT_MISS_LIMIT)),
            recent_sample_misses: RefCell::new(VecDeque::with_capacity(RECENT_MISS_LIMIT)),
        };
        engine
            .voices
            .set_interp(resample::Interp::parse(&engine.patch.spec.performance.interpolation));
        // the defaults the legato engine reads on the audio thread, built here
        let _ = crate::spec::default_overlap_delay(); // built for its side effect: the static is filled
        let _ = engine.patch.spec.legato_cfg(); // likewise
        // ids and labels the audio thread copies must fit a `Name` whole
        if !names_fit(&engine.patch.spec) {
            tracing::warn!(library = %engine.patch.spec.name, "an articulation id or layer label is longer than 64 bytes: it is cut on the audio thread");
        }
        // A library that transposes through the pitch shifter takes its
        // shifters from a pool built here, never on the audio thread.
        if engine.shifts_pitch() {
            engine.voices.reserve_pitch_shifters(SHIFTER_PAIRS);
        }
        // High / Ultra read through tables built once, here, off the audio thread
        let sinc = std::iter::once(engine.patch.spec.performance.interpolation.as_str())
            .chain(engine.patch.spec.articulations.iter().map(|a| a.interpolation.as_str()))
            .any(|s| resample::Interp::parse(s).is_sinc());
        if sinc {
            resample::warm_sinc_tables();
        }
        // controllers that start at a saved value (`performance.start_ccs`)
        for f in engine.patch.spec.performance.start_ccs.clone() {
            if let Some(slot) = engine.cc_values.get_mut(usize::from(f.cc)) {
                *slot = f.value;
            }
        }
        engine.apply_fixed_ccs();
        // The ensemble's humanize tables are the instrument's own draws at
        // load, apart from any stream a render pins (`PlayersState::new`).
        if let Some(p) = engine.patch.spec.performance.players.as_ref() {
            engine.players = players::PlayersState::new(p, 0x9E37_79B9_7F4A_7C15);
        }
        engine.insert_plans = engine
            .patch
            .spec
            .articulations
            .iter()
            .flat_map(|a| {
                a.group_fx.iter().filter_map(move |fx| {
                    let plan = inserts::InsertPlan::new(fx, sample_rate as f32)?;
                    Some((a.id.clone(), fx.dynamic.clone(), plan))
                })
            })
            .collect();
        engine
    }

    /// The group insert chain of zone `idx`'s layer, if its articulation
    /// declares one (`group_fx`).
    pub(crate) fn insert_plan(&self, idx: usize) -> Option<std::sync::Arc<inserts::InsertPlan>> {
        if self.insert_plans.is_empty() {
            return None;
        }
        let z = self.patch.spec.zones.get(idx)?;
        self.insert_plans
            .iter()
            .find(|(a, d, _)| {
                // an empty `dynamic` serves every layer
                a.eq_ignore_ascii_case(&z.articulation) && (d.is_empty() || d.eq_ignore_ascii_case(&z.dynamic))
            })
            .map(|(_, _, p)| std::sync::Arc::clone(p))
    }

    /// Whether voices may shift their pitch through the shifter: a CS-family
    /// library that doesn't resample its transposes, or an articulation
    /// that transposes (the harmonics).
    fn shifts_pitch(&self) -> bool {
        (self.cs_family() && !self.patch.spec.performance.resample_transpose)
            || self.patch.spec.articulations.iter().any(|a| a.transpose != 0)
    }

    /// Controller `cc` as line `line` hears it: CC1/CC2 are per line, the
    /// rest engine-wide.
    pub(crate) fn line_cc(&self, line: usize, cc: u8) -> u8 {
        line_cc(&self.lines, &self.cc_values, line, cc)
    }

    /// The key-up of `note` on the current line: its voices' envelopes read
    /// their release routes again, as Kontakt's AHDSR does at the release
    /// event, before the release starts.
    fn reread_release_times(&mut self, note: u8) {
        let line = self.cur_line;
        let (lines, ccs) = (&self.lines, &self.cc_values);
        self.voices
            .reread_release_times(line as u8, note, |cc| line_cc(lines, ccs, line, cc));
    }

    /// Hand every insert chain the controllers' current values (once per
    /// render part; each chain smooths them with its routes' lag).
    fn feed_insert_ccs(&mut self) {
        if self.insert_plans.is_empty() {
            return;
        }
        let (lines, ccs) = (&self.lines, &self.cc_values);
        for v in self.voices.voices_mut() {
            if v.has_inserts() {
                let l = usize::from(v.line);
                v.set_insert_ccs(|cc| line_cc(lines, ccs, l, cc));
            }
        }
    }

    /// Hold the library's fixed controllers (`dynamics.fixed_ccs`) at their
    /// values: a script that ignores a CC and sets it itself (CSB: CC2 :=
    /// `$takdp`) leaves the group curves reading that value only.
    pub(crate) fn apply_fixed_ccs(&mut self) {
        for f in self.patch.spec.dynamics.fixed_ccs.clone() {
            if let Some(slot) = self.cc_values.get_mut(usize::from(f.cc)) {
                *slot = f.value;
            }
            match f.cc {
                1 => {
                    self.cc1 = f.value;
                    self.lines.iter_mut().for_each(|l| l.cc1 = f.value);
                }
                2 => {
                    self.cc2 = f.value;
                    self.lines.iter_mut().for_each(|l| l.cc2 = f.value);
                }
                _ => {}
            }
        }
    }

    /// Mic ids in declaration order, parallel to the multi-buffer slice
    /// expected by `render_multi`. Empty when the library has no `mics`.
    pub fn mic_ids(&self) -> &[String] {
        &self.mic_ids
    }

    /// Resolve a mic id (string) to its index in `mic_ids()`.
    /// `""` or `"default"` resolves to 0 when at least one mic exists.
    pub fn mic_index_for(&self, mic_id: &str) -> Option<u8> {
        if self.mic_ids.is_empty() {
            return None;
        }
        if mic_id.is_empty() || mic_id == "default" {
            return Some(0);
        }
        self.mic_ids.iter().position(|m| m == mic_id).map(|i| i as u8)
    }

    /// Cheap clone of the underlying sample cache. Hand this to a
    /// background thread to populate the cache without blocking the
    /// audio thread.
    pub fn cache_handle(&self) -> SampleCache {
        self.cache.clone_handle()
    }

    /// Owned copy of every sample path the patch references — lets a
    /// background-preloader thread iterate without borrowing the engine.
    pub fn sample_paths_owned(&self) -> Vec<std::path::PathBuf> {
        self.patch.sample_paths().cloned().collect()
    }

    /// Sample paths ordered for "middle-out" preload — closest to
    /// `center` (middle C if you pass 60) first, extremes last. Grooves +
    /// wavetables are appended at the end. Use this when feeding the
    /// background preloader so the most-played range becomes audible first.
    pub fn sample_paths_centered(&self, center: u8) -> Vec<std::path::PathBuf> {
        self.patch.sample_paths_centered(center)
    }

    /// Coverage-first preload order — see
    /// [`PlayerPatch::sample_paths_playable`].
    pub fn sample_paths_playable(&self, center: u8) -> Vec<std::path::PathBuf> {
        self.patch.sample_paths_playable(center)
    }

    /// How many of `total_samples()` are currently decoded into the cache.
    pub fn loaded_sample_count(&self) -> usize {
        self.cache.len()
    }

    pub fn loaded_sample_bytes(&self) -> usize {
        self.cache.bytes()
    }

    pub fn evict_cache_until_under_budget(&self, budget_bytes: usize) -> EvictStats {
        self.cache.evict_until_under_budget(budget_bytes)
    }

    /// Total number of samples the patch references (loaded or not).
    pub fn total_sample_count(&self) -> usize {
        self.patch.total_samples()
    }

    /// Read-only access to the engine's underlying [`PlayerPatch`] — used
    /// by callers that need to inspect the loaded library spec (tags,
    /// instrument, sections) for things like preload prioritization.
    pub fn patch(&self) -> &crate::PlayerPatch {
        &self.patch
    }

    /// Decode all indexed samples into the cache before live playback.
    pub fn preload_samples(&mut self) -> PreloadStats {
        // `Instant::now` panics on wasm32-unknown-unknown — the browser rig
        // runs this synchronously inside the worklet on lane reloads, and
        // the timing is a native diagnostic anyway.
        #[cfg(not(target_arch = "wasm32"))]
        let start = std::time::Instant::now();
        let total = self.patch.total_samples();
        // On wasm this runs on the AUDIO THREAD (the worklet's message
        // handler is the render thread), and opening a zone is FAR more
        // expensive here than natively: an External pack (bytes on the JS
        // heap, W6) cannot be mmapped, so opening an entry copies its whole
        // compressed span into wasm memory — measured ~1 MB per zone, not
        // the ~48 KB a decoded head costs. At 192 zones × 9 lanes that was
        // 1.5 GB and seconds of stall; the number below is small because
        // each unit is big.
        //
        // It is this small (6) because instrument building runs on the AUDIO
        // THREAD and cannot be moved off it: `KeysRig` is `!Send` on wasm
        // (it holds a vox `SinkSlot`, which vox makes single-threaded
        // there), so no control worker can own it. Every zone past this
        // handful is opened on demand instead — the W12 decoder worker
        // decodes it off-thread, and the W13 streamer threads fill its
        // chunks — which is the path that scales to a library in every
        // slot anyway. Unbounded, a nine-lane rig spent SECONDS here and
        // consumed the entire decoded-PCM budget before a note was played.
        // Bound it to a coverage-first set around the middle of the
        // keyboard — instantly playable — and let the rest open on demand
        // through the warm path, off-thread. This is the one door every
        // caller comes through, which is why the cap lives here rather than
        // at each call site.
        #[cfg(target_arch = "wasm32")]
        let stats = {
            const WASM_EAGER_ZONES: usize = 2;
            let paths = self.patch.sample_paths_playable(60);
            self.cache.preload(paths.iter().take(WASM_EAGER_ZONES).map(|p| p.as_path()))
        };
        // A soloed mic plays its own zones only: the others' samples are
        // never heard, so they aren't decoded (Cinematic Studio Strings'
        // five mics were 4 GB a patch, four of them silent).
        #[cfg(not(target_arch = "wasm32"))]
        let stats = match self.solo_mic.as_deref().filter(|_| self.patch.is_zoned()) {
            Some(solo) => {
                let zones = &self.patch.spec.zones;
                let heard = self
                    .patch
                    .zone_paths
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| zones.get(*i).is_none_or(|z| z.mic.is_empty() || z.mic.eq_ignore_ascii_case(solo)))
                    .map(|(_, path)| path.as_path());
                let rest = self
                    .patch
                    .groove_paths
                    .iter()
                    .chain(self.patch.wavetable_paths.iter())
                    .map(std::path::PathBuf::as_path);
                self.cache.preload(heard.chain(rest))
            }
            None => self.cache.preload(self.patch.sample_paths().map(std::path::PathBuf::as_path)),
        };
        // Time Machine II zones get their pitch marks with their samples.
        #[cfg(not(target_arch = "wasm32"))]
        for i in 0..self.patch.spec.zones.len() {
            if self.patch.spec.zones[i].tm2_block == 0 {
                continue;
            }
            if let Some(data) = self.patch.zone_paths.get(i).and_then(|p| self.cache.get_loaded(p)) {
                self.analyse_tm2(i, &data);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        tracing::info!(
            "signal-sampler: preloaded {}/{} samples ({:.1} MiB PCM) in {:.2}s",
            self.cache.len(),
            total,
            stats.bytes as f64 / 1024.0 / 1024.0,
            start.elapsed().as_secs_f64()
        );
        #[cfg(target_arch = "wasm32")]
        tracing::info!(
            "signal-sampler: preloaded {}/{} samples ({:.1} MiB PCM)",
            self.cache.len(),
            total,
            stats.bytes as f64 / 1024.0 / 1024.0,
        );
        stats
    }

    /// The sample path a note-on for `note`/`velocity` would need (rr 0) —
    /// the resolve half of [`warm_note_samples`](Self::warm_note_samples),
    /// with no decode. Cheap: an in-memory zone/map lookup.
    /// EVERY sample a note-on for `note`/`velocity` might use — all the
    /// round-robin alternatives. Warming must cover all of them: playback
    /// advances an rr counter, so opening only the rr-0 zone leaves most
    /// presses asking for a sample nobody opened (the piano's "wrong
    /// sample / no attack" bug).
    pub fn resolve_note_sample_paths(&self, note: u8, velocity: u8) -> Vec<std::path::PathBuf> {
        if self.patch.is_zoned() {
            let all = self.patch.resolve_zone_candidates(note, velocity);
            if !all.is_empty() {
                return all;
            }
        }
        self.resolve_note_sample_path(note, velocity).into_iter().collect()
    }

    pub fn resolve_note_sample_path(&self, note: u8, velocity: u8) -> Option<std::path::PathBuf> {
        if self.patch.is_zoned() {
            self.patch.resolve_zone(note, velocity, 0).map(|z| z.path)
        } else {
            let dynamic = self.short_note_dynamic(velocity);
            self.patch
                .resolve(&crate::sample_map::SampleQuery {
                    section_id: &self.section,
                    articulation_id: &self.articulation,
                    mic_id: &self.mic,
                    dynamic: &dynamic,
                    target_note: note,
                    direction: "",
                    rr: 0,
                })
                .map(|(path, _)| path)
        }
    }

    /// Whether `path` can be played with NO decoding at all.
    ///
    /// A STREAMED entry does not count: it holds only a ~1 s head plus an
    /// index, and every frame past that head decodes an ogg chunk on
    /// whatever thread reads it. That is fine natively (a streamer thread
    /// pool fills chunks behind the audio thread) but fatal in an
    /// `AudioWorklet`, where the reader IS the audio thread — so on wasm the
    /// browser rig treats streamed samples as "not resident" and has its
    /// decoder worker replace them with fully decoded PCM.
    pub fn is_sample_resident(&self, path: &std::path::Path) -> bool {
        match self.cache.get_loaded(path) {
            Some(data) => !(cfg!(target_arch = "wasm32") && data.is_streamed()),
            None => false,
        }
    }

    /// Whether this engine's cache can resolve `path` at all (pack entry /
    /// prepared entry / already loaded) — the routing test for a decoded
    /// sample arriving from an out-of-process decoder.
    pub fn knows_sample_path(&self, path: &std::path::Path) -> bool {
        self.cache.knows_path(path)
    }

    /// Insert PCM decoded elsewhere as if this engine had decoded it.
    /// `charge_past_ceiling: false` REFUSES the insert when it would push
    /// the process-wide decoded-PCM budget over its limit (background
    /// coverage fill must stop at the ceiling); `true` inserts regardless
    /// (a note the player is holding beats the ceiling — the caller sheds
    /// afterwards, exactly like the warm path).
    pub fn insert_decoded_sample(&self, path: &std::path::Path, data: Arc<SampleData>, charge_past_ceiling: bool) -> bool {
        // Already fully resident? Nothing to do. A STREAMED entry is NOT
        // "already there" — replacing it with decoded PCM is the whole
        // point (see `is_sample_resident`), so it falls through.
        if let Some(existing) = self.cache.get_loaded(path)
            && !existing.is_streamed()
        {
            return true;
        }
        if !charge_past_ceiling {
            let limit = crate::engine::budget::limit_bytes();
            let used = crate::engine::budget::used_bytes();
            if limit != u64::MAX && used.saturating_add(data.decoded_bytes() as u64) > limit {
                return false;
            }
        }
        self.cache.insert_decoded(path.to_owned(), data);
        true
    }

    /// Decode `path` on the calling thread and REMOVE it from this cache
    /// (budget released) — the decoder-worker seam: the PCM's one long-term
    /// home is the audio-side engine it gets shipped to, so the decoding
    /// instance stays memory-flat.
    ///
    /// # Errors
    ///
    /// Returns an error if the sample at `path` cannot be decoded.
    pub fn decode_sample_take(&self, path: &std::path::Path) -> Result<Arc<SampleData>, sample_stream::SamplerError> {
        let data = self.cache.get(path)?;
        let _ = self.cache.take_loaded(path);
        Ok(data)
    }

    /// Decode the primary sample needed for a pending note-on on the caller's
    /// thread. This keeps the audio callback non-blocking while avoiding the
    /// "first note is silent until background preload reaches it" failure mode.
    pub fn warm_note_samples(&self, note: u8, velocity: u8) -> PreloadStats {
        let path = self.resolve_note_sample_path(note, velocity);
        let Some(path) = path else {
            return PreloadStats {
                failed: 1,
                ..PreloadStats::default()
            };
        };
        if self.cache.get_loaded(&path).is_some() {
            return PreloadStats::default();
        }
        match self.cache.get(&path) {
            Ok(data) => PreloadStats {
                loaded: 1,
                bytes: data.decoded_bytes(),
                failed: 0,
                skipped: 0,
            },
            Err(_) => PreloadStats {
                failed: 1,
                ..PreloadStats::default()
            },
        }
    }

    // ── Configuration ─────────────────────────────────────────────────────────

    /// Switch to a different section. Resets RR counters.
    pub fn set_section(&mut self, section_id: impl Into<String>) {
        self.section = section_id.into().into();
        self.rr.borrow_mut().reset();
        self.zone_rr_counter = 0;
        self.sustain_rr_counter = 0;
        self.zone_rr_last_slots.clear();
    }

    /// Switch to a different microphone position.
    pub fn set_mic(&mut self, mic_id: impl Into<String>) {
        self.mic = mic_id.into().into();
    }

    /// Restrict zoned playback to a single mic. `Some("Mix")` makes only zones
    /// tagged with that mic fire — the fix for multi-mic libraries (like CSS)
    /// that ship every mic in one zone set but declare no `mics` block, so
    /// without this every mic folds to bus 0 and sounds at once. `None` (the
    /// default) keeps the play-all-mics behaviour for multi-mic mixing.
    pub fn set_solo_mic(&mut self, mic_id: Option<String>) {
        self.solo_mic = mic_id.filter(|m| !m.is_empty());
    }

    /// Whether this engine's zones record a mic named `name` (any case).
    #[must_use]
    pub fn has_mic(&self, name: &str) -> bool {
        self.mic_rank_names.iter().any(|m| m.eq_ignore_ascii_case(name))
    }

    /// Attack envelope length in frames for sustained notes (CSS attack
    /// parameter). 0 = the sample's natural attack.
    pub fn set_attack_frames(&mut self, frames: usize) {
        self.attack_frames = frames;
    }

    /// Decay length in frames for zone voices: after the attack they fall to
    /// the sustain level over this long. Applies to notes started after it.
    pub fn set_decay_frames(&mut self, frames: usize) {
        self.decay_frames = frames;
    }

    /// Sustain level (0..=1) zone voices decay to and hold at until note-off.
    /// 1.0 = no decay stage.
    pub fn set_sustain_level(&mut self, level: f32) {
        self.sustain_level = level.clamp(0.0, 1.0);
    }

    /// A breakpoint amplitude envelope for zone voices (notes started
    /// after), in place of the attack/decay/sustain/release; `None` clears.
    pub fn set_amp_points(&mut self, bp: Option<crate::native::breakpoints::Breakpoints>) {
        self.amp_points = bp.map(std::sync::Arc::new);
    }

    /// Scale zone voices by `1 − s + s·(vel/127)²` (Omnisphere's amp
    /// velocity law); `None`: velocity only picks the sampled layer.
    pub fn set_velocity_sens(&mut self, s: Option<f32>) {
        self.velocity_sens = s.map(|s| s.clamp(0.0, 1.0));
    }

    /// Transpose zones by resampling (pitch and speed together) instead of
    /// the time-preserving shifter — how Spectrasonics instruments play.
    pub fn set_resample_transpose(&mut self, on: bool) {
        self.resample_transpose = on;
    }

    /// Harmonia voices `(interval semitones, level, pan)`, up to four.
    pub fn set_harmonia(&mut self, voices: Vec<(f32, f32, f32)>) {
        self.harmonia = voices.into_iter().take(4).collect();
    }

    /// The voice stack a note plays: itself, then its Harmonia voices.
    pub(crate) fn harmonia_stack(&self) -> ([(f32, f32, f32); 5], usize) {
        let mut out = [(0.0, 1.0, 0.0); 5];
        for (slot, v) in out[1..].iter_mut().zip(&self.harmonia) {
            *slot = *v;
        }
        (out, 1 + self.harmonia.len())
    }

    /// Timbre Shift in semitones (see the field); 0 is off.
    pub fn set_timbre_shift(&mut self, semis: i32) {
        self.timbre_shift = semis.clamp(-48, 48);
    }

    /// Pin zone selection to one velocity (one dynamic layer); `None`: the
    /// played velocity.
    pub fn set_zone_velocity(&mut self, v: Option<u8>) {
        self.zone_velocity = v.map(|v| v.clamp(1, 127));
    }

    /// The zone voices' filter envelope: each new note gets its own ADSR and
    /// lowpass (see `voice::VoiceFilter`), `amount` in -1..=1 against the
    /// layer's cutoff `cutoff_hz`. Notes already held follow a new cutoff and
    /// amount at once; the ADSR applies to notes started after. `amount == 0`
    /// switches it off.
    pub fn set_filter_env(&mut self, params: crate::native::AdsrParams, amount: f32, cutoff_hz: f32) {
        self.set_voice_filter(params, amount, cutoff_hz, self.filter_res, self.filter_keytrack);
    }

    /// The zone voices' own filter, in full: its envelope and amount, the
    /// cutoff it works under, resonance and key tracking. It is on when the
    /// amount or the key tracking is — then it is the layer's filter (the
    /// caller opens the module's shared one) — and off (no cost) otherwise.
    /// Held notes follow the cutoff, amount and resonance at once.
    pub fn set_voice_filter(&mut self, params: crate::native::AdsrParams, amount: f32, cutoff_hz: f32, resonance: f32, keytrack: f32) {
        let amount = amount.clamp(-1.0, 1.0);
        self.filter_res = resonance.clamp(0.0, 1.0);
        self.filter_keytrack = keytrack.clamp(0.0, 1.0);
        self.filter_env = (amount != 0.0 || self.filter_keytrack > 0.0).then_some((params, amount, cutoff_hz));
        let (res, base) = (self.filter_res, cutoff_hz * self.cutoff_mod_oct.exp2());
        for v in self.voices.voices_mut() {
            v.set_filter_base(base, amount, res);
        }
    }

    /// Whether zone voices carry their own filter (see `set_voice_filter`).
    #[must_use]
    pub fn voice_filter_on(&self) -> bool {
        self.filter_env.is_some()
    }

    fn new_voice_filter(&self, note: u8) -> Option<voice::VoiceFilter> {
        self.filter_env.map(|(params, amount, hz)| {
            let hz = hz * self.cutoff_mod_oct.exp2();
            voice::VoiceFilter::new(self.sample_rate as f32, params, amount, hz)
                .with_resonance(self.filter_res)
                .with_keytrack(self.filter_keytrack, note)
        })
    }

    /// Vibrato on zone voices: `rate_hz`, `depth` 0..1 (up to 50 cents),
    /// starting `delay_ms` after each note. Held notes take the new rate and
    /// depth at once.
    pub fn set_vibrato(&mut self, rate_hz: f32, depth: f32, delay_ms: f32) {
        self.vibrato = voice::Vibrato {
            rate_hz: rate_hz.clamp(0.05, 20.0),
            cents: depth.clamp(0.0, 1.0) * 50.0,
            delay_frames: (delay_ms.max(0.0) / 1000.0 * self.sample_rate as f32) as u32,
            sample_rate: self.sample_rate as f32,
        };
        let vib = self.vibrato;
        for v in self.voices.voices_mut() {
            v.set_vibrato(vib);
        }
    }

    /// Transpose (semitones) plus fine tune (cents) for every voice, sounding
    /// and new, on top of the pitch wheel.
    pub fn set_tune(&mut self, semitones: f32, cents: f32) {
        self.tune_ratio = 2f64.powf(f64::from(semitones * 100.0 + cents) / 1200.0);
        self.apply_bend();
    }

    /// A modulation pitch offset in semitones (an LFO or Mod Env routed to
    /// pitch), on every voice.
    pub fn set_pitch_mod(&mut self, semitones: f32) {
        if (semitones - self.pitch_mod_st).abs() > 1e-5 {
            self.pitch_mod_st = semitones;
            self.apply_bend();
        }
    }

    /// A modulation offset in octaves on the voices' own filter cutoff.
    pub fn set_cutoff_mod(&mut self, octaves: f32) {
        if (octaves - self.cutoff_mod_oct).abs() > 1e-5 {
            self.cutoff_mod_oct = octaves;
            if let Some((_, amount, hz)) = self.filter_env {
                let (res, base) = (self.filter_res, hz * octaves.exp2());
                for v in self.voices.voices_mut() {
                    v.set_filter_base(base, amount, res);
                }
            }
        }
    }

    fn apply_bend(&mut self) {
        let m = 2f64.powf(f64::from(self.pitch_mod_st) / 12.0);
        self.voices.set_bend(self.wheel_bend * self.tune_ratio * m);
    }

    /// Release fade length in frames on note-off (CSS release parameter); the
    /// recorded release sample plays underneath.
    pub fn set_release_frames(&mut self, frames: usize) {
        self.release_frames = frames;
    }

    /// Whether the release set is the player's own: a key-up takes it as it
    /// is, however short, over what the pack says.
    pub fn set_own_release(&mut self, own: bool) {
        self.own_release = own;
    }

    /// Unison playback for zone triggers: `voices` copies per note, spread
    /// symmetrically across ±`detune_cents`/2 and panned by `width` (0..1),
    /// level-compensated 1/√n. `voices <= 1` disables.
    /// Live pitch wheel (14-bit raw, 8192 = center): every sounding pitched
    /// voice takes the new playback rate immediately, new voices spawn with
    /// it. Percussion engines ignore bend (a drum plays at natural pitch).
    pub fn pitch_bend(&mut self, raw: u16) {
        if self.percussion {
            return;
        }
        let norm = ((raw as f64 - 8192.0) / 8192.0).clamp(-1.0, 1.0);
        let factor = 2f64.powf(norm * self.bend_range_st as f64 / 12.0);
        self.wheel_bend = factor;
        self.apply_bend();
    }

    /// Pitch-bend range in semitones (full wheel throw; default 2).
    pub fn set_bend_range(&mut self, semitones: f32) {
        self.bend_range_st = semitones.clamp(0.0, 24.0);
    }

    /// Install (or clear) the NI-piano Color / Dynamic Range controls.
    ///
    /// Pass the offsets for the library this engine is playing —
    /// [`PianoOffsets::for_library`](crate::piano_voice::PianoOffsets::for_library)
    /// derives them from a pack name. `None` restores plain behaviour.
    pub fn set_piano_voice(&mut self, voice: Option<crate::piano_voice::PianoVoice>) {
        self.piano_voice = voice;
        self.piano_key_cents = voice.map_or([0.0; 128], |pv| {
            let law = crate::piano_note_law::NoteOnLaw::of(pv.offsets.piano, crate::piano_release::Snapshot::Factory);
            std::array::from_fn(|k| law.tune_cents(k as u8))
        });
    }

    /// Polyphony in notes (≥ 1); a new note past it steals the stalest.
    pub fn set_max_notes(&mut self, n: Option<usize>) {
        self.max_notes = n.map(|n| n.max(1));
    }

    /// Shed voices under CPU pressure — see [`VoicePool::shed`].
    pub fn shed_voices(&mut self, level: u8) {
        self.voices.shed(level);
    }

    /// Give every voice started from now on `shape` (see
    /// [`voice::StrikeShape`]). Real-time safe.
    pub fn shape_strikes(&mut self, shape: Option<voice::StrikeShape>) {
        self.voices.shape_strikes(shape);
    }

    /// Everything still sounding goes to silence over `frames`. Real-time safe.
    pub fn fade_sounding(&mut self, frames: usize) {
        self.voices.fade_sounding(frames);
    }

    /// Keep up to `capacity` finished voices for
    /// [`take_finished_voices`](Self::take_finished_voices) instead of
    /// freeing them on the audio thread. Control side.
    pub fn keep_finished_voices(&mut self, capacity: usize) {
        self.voices.keep_finished(capacity);
    }

    /// Hand the finished voices kept since the last call to `give`, to be
    /// freed on another thread. Real-time safe.
    pub fn take_finished_voices(&mut self, give: &mut impl FnMut(voice::Voice)) {
        self.voices.take_finished(give);
    }

    /// Play the NI piano with a saved snapshot of its controls (a gig's —
    /// see [`crate::piano_release::Snapshot`]); nothing for another engine.
    pub fn set_piano_snapshot(&mut self, snapshot: crate::piano_release::Snapshot) {
        if let Some(pv) = self.piano_voice.as_mut() {
            pv.snapshot = snapshot;
        }
    }

    /// The piano controls in force, if any.
    pub fn piano_voice(&self) -> Option<crate::piano_voice::PianoVoice> {
        self.piano_voice
    }

    pub fn set_unison(&mut self, voices: u8, detune_cents: f32, width: f32) {
        self.unison = (voices.clamp(1, 8), detune_cents.max(0.0), width.clamp(0.0, 1.0));
    }

    /// Test/render override: pin every RR-bearing trigger (shorts, legato,
    /// releases) to a specific round-robin slot, or `None` to restore normal
    /// CC59 / cycle / random behaviour. The A/B null harness uses this to sweep
    /// round-robins and align our RR ordering with a deterministic CSS render.
    /// Use these random-tune draws (cents) in order before the generator —
    /// replaying a reference render's draws for a null test.
    pub fn force_random_tunes(&mut self, cents: &[i8]) {
        self.forced_tunes = cents.iter().copied().collect();
    }

    /// Draw the script's random numbers as Kontakt's KSP `random()` from
    /// this seed (`ksp_rand.rs`): the state the KSP Seed CLAP pins in a
    /// Kontakt render and `KONTRA_KSP_SEED` in KONTRA, so all three draw
    /// the same numbers in the same order. (The pin is at transport start:
    /// draws a script makes in `init`, MOJO 2's humanize seeds, come
    /// before it and take nothing from a render's draws.)
    pub fn set_script_seed(&mut self, seed: u32) {
        self.ksp_state = Some(seed);
    }

    /// The host's tempo (a script's `$DURATION_QUARTER`, µs per quarter,
    /// rounded as KONTRA rounds it).
    pub fn set_host_tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.quarter_us = (60_000_000.0 / bpm).round() as u32;
        }
    }

    /// Discard `n` script draws (a reference render whose script drew them
    /// before its first note, after the seed was pinned).
    pub fn skip_script_draws(&mut self, n: u32) {
        for _ in 0..n {
            self.script_draw(0, 1);
        }
    }

    /// A script's stretch speed in percent as the voice's speed ratio
    /// (`PerformanceSpec::stretch_speed_ep`).
    pub(crate) fn stretch_ratio(&self, pct: i32) -> f64 {
        match self.patch.spec.performance.stretch_speed_ep.get(usize::try_from(pct).unwrap_or(0)) {
            Some(&ep) => {
                let u = 2.0 * (ep as f32 / 1_000_000.0) - 1.0;
                f64::from(((7.0f32.powf(u * u * u + 1.0) - 1.0) / 6.0).clamp(0.0, 8.0))
            }
            None => f64::from(pct) / 100.0,
        }
    }

    /// One script draw, `lo..=hi`.
    pub(crate) fn script_draw(&mut self, lo: i32, hi: i32) -> i32 {
        match self.ksp_state.as_mut() {
            Some(state) => ksp_rand::ksp_random(state, lo, hi),
            None => {
                let span = (i64::from(hi) - i64::from(lo) + 1).max(1) as usize;
                lo + (next_zone_random(&mut self.tune_rng) % span) as i32
            }
        }
    }

    /// Seed Kontakt's KSP `random()` for the fretboard stage's script draws
    /// (`ksp_rand.rs`): the state a reference render pins at transport start
    /// (the KSP Seed CLAP, KONTRA's `KONTRA_KSP_SEED`). Default 1.
    pub fn set_ksp_seed(&mut self, seed: u32) {
        self.fret.set_ksp_seed(seed);
    }

    /// Use these random pitch-envelope draws `(cents, decay_ms)` in order
    /// before the generator (`RandomPitchEnvSpec`).
    pub fn force_random_pitch_envs(&mut self, draws: &[(f32, f32)]) {
        self.forced_pitch_envs = draws.iter().copied().collect();
    }

    /// Use these loud first-note attack draws in order: an index into the
    /// velocity zone's attack range (`FirstNoteAttackSpec`).
    pub fn force_random_attacks(&mut self, draws: &[u8]) {
        self.forced_attacks = draws.iter().copied().collect();
    }

    /// Use these random marcato body-offset draws (ms) in order
    /// (`MarcatoTransitionSpec::body_offset_random_ms`).
    pub fn force_random_offsets(&mut self, draws: &[u16]) {
        self.forced_offsets = draws.iter().copied().collect();
    }

    /// Use these random short RR draws (0-based) in order
    /// (`ArticulationSpec::rr_random_avoid_last`).
    pub fn force_random_rrs(&mut self, draws: &[u8]) {
        self.forced_rrs = draws.iter().copied().collect();
    }

    /// Use these legato zone-2 body-variant draws (2..=4) in order.
    pub fn force_random_variants(&mut self, variants: &[u8]) {
        self.forced_variants = variants.iter().copied().collect();
    }

    /// The next uniform draw in `lo..=hi` from the engine's generator.
    pub(crate) fn draw_uniform(&mut self, lo: u8, hi: u8) -> u8 {
        let mut x = self.tune_rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.tune_rng = x;
        lo + (x % u64::from(hi - lo + 1)) as u8
    }

    pub fn set_forced_rr(&mut self, slot: Option<u32>) {
        self.forced_rr = slot;
    }

    /// Explicitly set the legato mode (document mode forces
    /// `enabled = true, expressive = true` — the full-authenticity mode —
    /// regardless of the CC58 stream, per the document-mode design).
    ///
    /// As the explicit HOST-level override, this also sets the [`PlayMode`]
    /// policy: `expressive = true` ⇒ Lookahead (the caller vouches that
    /// latency is acceptable — document renders and the CSS-parity
    /// harnesses), `false` ⇒ `StrictLive`. CC58 / keyswitch "expressive"
    /// requests do NOT reach here — they only set the preference flag, which
    /// `StrictLive` ignores.
    pub fn set_legato_mode(&mut self, enabled: bool, expressive: bool) {
        self.legato_enabled = enabled;
        self.legato_expressive = expressive;
        self.play_mode = if expressive { PlayMode::Lookahead } else { PlayMode::StrictLive };
    }

    /// Explicitly set the play-mode policy — see [`PlayMode`].
    pub fn set_play_mode(&mut self, mode: PlayMode) {
        self.play_mode = mode;
    }

    /// Current play-mode policy.
    pub fn play_mode(&self) -> PlayMode {
        self.play_mode
    }

    /// Play `StrictLive` input with the patch's live version
    /// ([`crate::spec::LiveSpec`]): quick, zero-latency transitions and
    /// trimmed attacks. Timeline (`Lookahead`) playback is untouched.
    pub fn set_live_profile(&mut self, on: bool) {
        self.live_profile = on;
    }

    /// The live version of `artic`, when live input is playing with it
    /// (`StrictLive` and the live profile on).
    pub(crate) fn live_policy<'a>(&'a self, artic: &str) -> Option<crate::spec::LivePolicy<'a>> {
        (self.live_profile && self.play_mode == PlayMode::StrictLive).then(|| self.live_version(artic))
    }

    /// The live version of `artic`, the instance's override over the
    /// patch's, whether or not live input plays it now.
    pub(crate) fn live_version<'a>(&'a self, artic: &str) -> crate::spec::LivePolicy<'a> {
        self.patch.spec.live_policy(Some(artic)).overridden(self.live_override)
    }

    /// The instance's own word on the live version: its fields win over
    /// the patch's and its articulations'. Allocates nothing.
    pub fn set_live_override(&mut self, over: crate::spec::LiveOverride) {
        self.live_override = over;
    }

    /// Offline renders only: a note whose sample isn't resident yet decodes
    /// it on the calling thread and sounds, rather than drop silently while
    /// it warms. Live it stays off (decoding blocks; the audio thread has a
    /// deadline).
    pub fn set_decode_on_miss(&mut self, on: bool) {
        self.decode_on_miss = on;
    }

    /// The sample at `path`: resident, or (with decode-on-miss) decoded now.
    pub(crate) fn sample_for(&self, path: &std::path::Path) -> Option<Arc<SampleData>> {
        self.cache.get_loaded(path).or_else(|| {
            if self.decode_on_miss || sample_stream::stream::is_offline() {
                self.cache.get(path).ok()
            } else {
                None
            }
        })
    }

    /// CSS "Releases on/off" (`$4p5kj`, spec §6). Default **off**. When on, a
    /// released held note plays its articulation's recorded release tail.
    pub fn set_releases_enabled(&mut self, enabled: bool) {
        self.releases_enabled = enabled;
    }

    /// Whether the recorded release tail fires on note-off (see
    /// [`set_releases_enabled`](Self::set_releases_enabled)).
    pub fn releases_enabled(&self) -> bool {
        self.releases_enabled
    }

    /// Added latency this engine imposes, in frames: 0 in BOTH modes.
    /// `StrictLive` plays now; Lookahead anticipates (transitions are prefired
    /// from the schedule) rather than delaying — the tradeoff moves from
    /// latency to transition authenticity, per the design doc.
    pub fn latency_frames(&self) -> usize {
        0
    }

    /// Enable/disable the legato transition fire log (tests / offline
    /// document renders). Enabling clears any previous entries and
    /// pre-allocates the capped log so the audio thread never allocates.
    /// Enabling also resets [`reactive_legato_fires`](Self::reactive_legato_fires)
    /// so a document render observes only its own playback.
    pub fn set_legato_fire_log_enabled(&mut self, enabled: bool) {
        self.legato_fire_log_enabled = enabled;
        self.legato_fire_log.clear();
        if enabled {
            self.legato_fire_log.reserve(LEGATO_FIRE_LOG_CAP);
            self.reactive_legato_fires = 0;
        } else {
            self.legato_fire_log.shrink_to_fit();
        }
    }

    /// Recorded legato transition firings since the log was enabled.
    pub fn legato_fire_log(&self) -> &[LegatoFireEvent] {
        &self.legato_fire_log
    }

    /// Enable/disable the playback-emitted marker log. Enabling clears and
    /// pre-allocates the capped buffer (the audio thread never allocates).
    pub fn set_emitted_marker_log_enabled(&mut self, enabled: bool) {
        self.emitted_marker_log_enabled = enabled;
        self.emitted_markers.clear();
        if enabled {
            self.emitted_markers.reserve(EMITTED_MARKER_LOG_CAP);
        } else {
            self.emitted_markers.shrink_to_fit();
        }
    }

    /// Markers EMITTED BY PLAYBACK since the log was enabled — each one a
    /// real playhead crossing at a real output frame.
    pub fn emitted_markers(&self) -> &[EmittedMarker] {
        &self.emitted_markers
    }

    /// Drain per-voice emissions into the log (called after each rendered
    /// block; one Option read per voice, capped push, no alloc).
    fn drain_emitted_markers(&mut self) {
        if !self.emitted_marker_log_enabled {
            return;
        }
        for v in self.voices.voices_mut() {
            if let Some(frame) = v.take_emitted_arrival()
                && self.emitted_markers.len() < EMITTED_MARKER_LOG_CAP
            {
                self.emitted_markers.push(EmittedMarker {
                    frame,
                    note: v.note,
                    line: v.line,
                });
            }
        }
    }

    /// Enable/disable the structured render trace ([`RenderTrace`]) — which
    /// files play, when, loop points, gains, transitions. Clears on enable.
    /// Per-note solo filter for offline analysis renders — only voices whose
    /// `note` is in the set are audible; muted voices still advance so legato
    /// timing is identical. `None` = full mix.
    pub fn set_solo_notes(&mut self, notes: Option<std::collections::BTreeSet<u8>>) {
        self.voices.set_solo_notes(notes);
    }

    /// Enable/disable pure sample-playback mode (see `pure_playback`).
    pub fn set_pure_playback(&mut self, on: bool) {
        self.pure_playback = on;
    }

    pub fn set_trace_enabled(&mut self, enabled: bool) {
        self.trace_enabled = enabled;
        let mut trace = self.trace.borrow_mut();
        trace.events.clear();
        if !enabled {
            trace.events.shrink_to_fit();
        }
    }

    /// The render trace recorded since it was enabled.
    pub fn render_trace(&self) -> RenderTrace {
        self.trace.borrow().clone()
    }

    /// Release/key-up-noise level relative to the note body, in dB (0 = as loud
    /// as the note; Keyscape default -10). Clamped to a sane range.
    pub fn set_release_gain_db(&mut self, db: f32) {
        self.release_gain = db_to_gain(db.clamp(-60.0, 0.0));
    }
    /// Level of the key-up release voices, dB (`None` = no releases at all):
    /// an Omnisphere layer's soundsource Release Volume.
    pub fn set_release_level_db(&mut self, db: Option<f32>) {
        self.release_level = db.map_or(0.0, db_to_gain);
        // Omnisphere's release follows the body it ends: measured on the
        // gig's Hammered Dolceola, a key-up after a 2 s hold (body ~15 dB
        // down) releases ~15 dB quieter than one after 0.5 s.
        self.release_follows_body = true;
    }

    /// Mechanical pedal-noise level, dB (Keyscape default -20).
    pub fn set_mech_noise_gain_db(&mut self, db: f32) {
        self.mech_noise_gain = db_to_gain(db.clamp(-60.0, 6.0));
    }
    /// Felt / sustain pedal-noise level, dB (Keyscape default -20).
    pub fn set_pedal_noise_gain_db(&mut self, db: f32) {
        self.pedal_noise_gain = db_to_gain(db.clamp(-60.0, 6.0));
    }
    /// Current noise levels as dB (release-relative, mechanical, pedal).
    pub fn noise_gains_db(&self) -> (f32, f32, f32) {
        (
            gain_to_db(self.release_gain),
            gain_to_db(self.mech_noise_gain),
            gain_to_db(self.pedal_noise_gain),
        )
    }

    /// Record one trace event on the active line (no-op unless tracing is on).
    /// Takes `&self` — the trace sits behind a `RefCell` so the `&self`
    /// voice-resolution path (`make_voice`) can record spawns and misses.
    fn trace_push(&self, kind: TraceKind) {
        if self.trace_enabled {
            if let TraceKind::VoiceSpawn(v) = &kind {
                self.traced_alive.borrow_mut().insert(v.voice_id);
            }
            self.trace.borrow_mut().events.push(TraceEvent {
                frame: self.frames_rendered,
                line: self.cur_line as u8,
                kind,
            });
        }
    }

    /// Per-block sweep: emit `TraceKind::VoiceEnd` for every traced voice
    /// that is no longer alive in the pool (played out, faded, or stolen).
    /// Block-accurate timestamps; no-op unless tracing is on.
    fn sweep_traced_voice_ends(&self) {
        if !self.trace_enabled || self.traced_alive.borrow().is_empty() {
            return;
        }
        let mut scratch = self.trace_alive_scratch.borrow_mut();
        self.voices.alive_trace_ids_into(&mut scratch);
        let ended: Vec<u64> = self
            .traced_alive
            .borrow()
            .iter()
            .copied()
            .filter(|id| !scratch.contains(id))
            .collect();
        if ended.is_empty() {
            return;
        }
        let mut alive = self.traced_alive.borrow_mut();
        for id in ended {
            alive.remove(&id);
            self.trace.borrow_mut().events.push(TraceEvent {
                frame: self.frames_rendered,
                line: self.cur_line as u8,
                kind: TraceKind::VoiceEnd { voice_id: id },
            });
        }
    }

    /// Next monotonic voice id for the trace (wraps the `Cell` so `&self` paths
    /// can allocate ids).
    fn next_trace_voice_id(&self) -> u64 {
        let id = self.next_voice_id.get();
        self.next_voice_id.set(id + 1);
        id
    }

    /// How many REACTIVE legato-path triggers (note-on countdown / note-off
    /// fallback) occurred since the fire log was last enabled. Document
    /// playback schedules every transition via prefire, so this must read 0
    /// after a document render — any other value means the annotator missed
    /// an edge and the engine degraded to live-mode timing for it.
    pub fn reactive_legato_fires(&self) -> u64 {
        self.reactive_legato_fires
    }

    // ── Render ────────────────────────────────────────────────────────────────

    /// Mix all active voices into `output` (interleaved stereo, += accumulates).
    ///
    /// Also advances the legato countdown and fires legato samples when due.
    pub fn render(&mut self, output: &mut [f32]) {
        let block_frames = output.len() / 2;
        self.render_split(block_frames, |voices, start, n| {
            voices.render(&mut output[start * 2..(start + n) * 2]);
        });
        self.drain_emitted_markers();
        self.sweep_traced_voice_ends();

        // CSS "Volume" (CC11) — master output level.
        let from = core::mem::replace(&mut self.cc11_heard, self.cc11_volume);
        glide_level(output, from, self.cc11_volume);

        // Apply Con Sordino placeholder filter to the entire output bus.
        if self.con_sordino {
            self.sord_filter.process(output);
        }
    }

    /// Render voices into per-mic stereo buffers. `outputs.len()` should
    /// match `mic_ids().len()` (or be 1 for libraries without an explicit
    /// mics array). Voices route to their `mic_index`. Buffers are NOT
    /// zeroed here — the caller owns clearing if accumulation isn't
    /// desired. No allocation occurs.
    pub fn render_multi(&mut self, outputs: &mut [Vec<f32>]) {
        let block_frames = outputs.first().map_or(0, |b| b.len() / 2);
        self.render_split(block_frames, |voices, start, n| {
            voices.render_multi_range(outputs, start, n);
        });
        self.drain_emitted_markers();
        self.sweep_traced_voice_ends();

        // CSS "Volume" (CC11) — master output level, all mic buses.
        let from = core::mem::replace(&mut self.cc11_heard, self.cc11_volume);
        for buf in outputs.iter_mut() {
            glide_level(buf, from, self.cc11_volume);
        }

        // Con Sordino filter: apply only to mic 0 (sord is a section/bus
        // effect, not a per-mic effect). Multi-mic libraries rarely use
        // sord, but keep behavior stable for the single-mic case.
        if self.con_sordino
            && let Some(buf) = outputs.first_mut()
        {
            self.sord_filter.process(buf);
        }
    }

    /// [`render_multi`](Self::render_multi), split by articulation class into
    /// a flat (bus × mic) matrix: `outputs[bus * nmics + mic]`
    /// (`route_longs`/`route_shorts` are bus indices). Voice iteration order
    /// is identical, so routing both classes to the SAME bus reproduces
    /// `render_multi`'s buffers bit for bit — the default `all → main`
    /// mapping is a no-op by construction.
    ///
    /// CC11 volume scales every buffer (as in `render_multi`). The Con
    /// Sordino filter (stateful, bus-level) is applied to the Longs bus's
    /// mic 0 — sordino shapes sustained string bodies; split rendering with
    /// sordino engaged is therefore only sum-exact while shorts are silent.
    pub fn render_matrix(&mut self, outputs: &mut [Vec<f32>], nmics: usize, route_longs: usize, route_shorts: usize) {
        let block_frames = outputs.first().map_or(0, |b| b.len() / 2);
        self.render_split(block_frames, |voices, start, n| {
            voices.render_matrix_range(outputs, nmics, [route_longs, route_shorts], start, n);
        });

        let from = core::mem::replace(&mut self.cc11_heard, self.cc11_volume);
        for buf in outputs.iter_mut() {
            glide_level(buf, from, self.cc11_volume);
        }
        if self.con_sordino
            && let Some(buf) = outputs.get_mut(route_longs * nmics)
        {
            self.sord_filter.process(buf);
        }
    }

    /// Render `block_frames` through `part(voices, start, n)` in pieces, firing
    /// each reactive legato countdown on the EXACT frame it elapses (the block
    /// is split there). Firing at the head of the block put transitions up to
    /// one block early — 1.3 ms at 64 frames, which a null test against
    /// Kontakt hears as a phase error on every voice of the transition.
    fn render_split(&mut self, block_frames: usize, mut part: impl FnMut(&mut VoicePool, usize, usize)) {
        let mut done = 0;
        self.fire_due_legato();
        while done < block_frames {
            self.feed_insert_ccs();
            let trill = self.trill_due.as_ref().map(|t| t.0.saturating_sub(self.frames_rendered) as usize);
            let next = self
                .lines
                .iter()
                .filter_map(|l| match l.state {
                    LegatoState::Pending { frames_remaining, .. } => Some(frames_remaining),
                    LegatoState::Idle => None,
                })
                .chain(trill)
                .chain(self.phrase_due_in())
                .chain(self.script_leg_due_in())
                .chain(self.divisi_due_in())
                .chain(self.fret_due_in())
                .min()
                .map_or(block_frames - done, |f| f.clamp(1, block_frames - done));
            self.voices.set_now(self.frames_rendered);
            part(&mut self.voices, done, next);
            self.frames_rendered += next as u64;
            self.voices.set_now(self.frames_rendered);
            for l in &mut self.lines {
                if let LegatoState::Pending { frames_remaining, .. } = &mut l.state {
                    *frames_remaining = frames_remaining.saturating_sub(next);
                }
            }
            done += next;
            self.fire_due_legato();
        }
    }

    /// Fire every countdown that has reached zero. Lines are visited in
    /// ascending [`LineId`] order — deterministic when several fire together.
    fn fire_due_legato(&mut self) {
        self.fire_phrase();
        self.fire_script_legato();
        self.fire_divisi();
        self.fire_fret_due();
        if self.trill_due.as_ref().is_some_and(|t| t.0 <= self.frames_rendered)
            && let Some((_, note, velocity, artic)) = self.trill_due.take()
        {
            // The trill's own articulation stays selected: its note-off
            // plays that trill's release (WTrel for a whole-tone trill).
            self.articulation = name(&artic);
            self.trill_bypass = true;
            self.note_on(note, velocity);
            self.trill_bypass = false;
        }
        for li in 0..self.lines.len() {
            let fire = matches!(self.lines[li].state, LegatoState::Pending { frames_remaining: 0, .. });
            if fire
                && let LegatoState::Pending {
                    from_note,
                    to_note,
                    to_note_velocity,
                    portamento,
                    ioi_ms,
                    ..
                } = std::mem::replace(&mut self.lines[li].state, LegatoState::Idle)
            {
                self.set_active_line(li);
                self.fire_legato(from_note, to_note, to_note_velocity, portamento, ioi_ms);
                // Its key came up while it was on its way: it ends too.
                if self.play_mode != PlayMode::Lookahead && !self.lines[li].order.contains(&to_note) {
                    self.note_off_line(li, to_note);
                }
            }
        }
    }
}

// ── VoicePool extension ───────────────────────────────────────────────────────

impl VoicePool {
    /// Ramp all four sustain voice kinds to their new gains over `ramp_frames`.
    ///
    /// Called whenever CC1 or CC2 changes so the dynamic/vibrato blend updates
    /// smoothly without zipper noise.
    pub fn update_sustain_blend(&mut self, line: u8, nv_lo: f32, nv_hi: f32, vib_lo: f32, vib_hi: f32, ramp_frames: usize) {
        for v in self.voices_mut() {
            if v.line != line {
                continue;
            }
            match v.kind {
                VoiceKind::SustainNVLo | VoiceKind::SustainLo => v.ramp_gain(nv_lo, ramp_frames),
                VoiceKind::SustainNVHi | VoiceKind::SustainHi => v.ramp_gain(nv_hi, ramp_frames),
                VoiceKind::SustainVibLo => v.ramp_gain(vib_lo, ramp_frames),
                VoiceKind::SustainVibHi => v.ramp_gain(vib_hi, ramp_frames),
                _ => {}
            }
        }
    }
}

// ── Utilities ─────────────────────────────────────────────────────────────────

/// Gain for dynamic layer `index` in an N-layer CC1 crossfade: the active pair
/// `(lo, hi)` carry the equal-power gains, every other layer is silent.
#[inline]
/// Scale `buf` (interleaved stereo) by a level on its way across it, `from`
/// one block's to this one's: a pedal swept steps once a block otherwise.
fn glide_level(buf: &mut [f32], from: f32, to: f32) {
    if from == to {
        if to != 1.0 {
            buf.iter_mut().for_each(|sample| *sample *= to);
        }
        return;
    }
    let step = (to - from) / (buf.len() / 2).max(1) as f32;
    for (at, frame) in buf.chunks_mut(2).enumerate() {
        let level = step.mul_add((at + 1) as f32, from);
        frame.iter_mut().for_each(|sample| *sample *= level);
    }
}

fn layer_gain(index: usize, lo: usize, hi: usize, lo_g: f32, hi_g: f32) -> f32 {
    if index == lo {
        lo_g
    } else if index == hi {
        hi_g
    } else {
        0.0
    }
}

/// Convert milliseconds to audio frames at the given sample rate.
#[inline]
#[must_use]
pub fn ms_to_frames(ms: u32, sample_rate: u32) -> usize {
    (ms as f64 * sample_rate as f64 / 1000.0).round() as usize
}

/// Decibels → linear amplitude gain (`10^(dB/20)`). Used for the data-derived
/// CSS `change_vol` makeup constants (`$3tsb0`/`$xfnyt`/`$kuqqb`).
#[inline]
#[must_use]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Linear amplitude gain → decibels. Inverse of [`db_to_gain`]; `-inf` for 0.
#[inline]
#[must_use]
pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 0.0 { f32::NEG_INFINITY } else { 20.0 * gain.log10() }
}

/// Per-articulation base `change_vol` makeup (dB) for CSS SHORT articulations,
/// traced from `script_1.ksp` (the note-id arrays are shared across branches;
/// the makeup is per-branch). The ONLY non-zero short makeup in CSS 1st Violins
/// is Staccatissimo: `change_vol(%grhcg[...],$xfnyt*100+$arhiq,1)` (~line 15911)
/// with persistent `$xfnyt=−95` → −9.5 dB. Every other short (spiccato,
/// staccato, sfz, marcato, pizz, col legno, bartók) routes through branches
/// whose makeup source ($vxi3e←%2ng55, $pbahy, $3ahzi) ships 0 dB — only the
/// per-event velocity term `$arhiq` applies, which is the sample's own dynamic
/// selection, not a fixed makeup. (Measured Tremolo's −14 dB `$kuqqb` is a
/// distinct KSP-scripted articulation, not the sampled `Tremolo`.)
fn css_short_makeup_db(_artic_id: &str) -> f32 {
    // The decoded `$xfnyt` −9.5 dB on Staccatissimo is not what Kontakt
    // plays: its staccatissimo notes sit at the zone level like every other
    // short (null test, 2026-11-12: ours exactly 9.5 dB under).
    0.0
}

/// An articulation id or a layer label held by value on the audio thread:
/// a fixed-capacity copy of the spec's string, never a heap allocation.
pub(crate) type Name = arrayvec::ArrayString<NAME_CAPACITY>;

/// The longest name [`name`] holds whole, bytes.
pub(crate) const NAME_CAPACITY: usize = 64;

/// `s` as a [`Name`]: whole when it fits (every id and label a library
/// uses; the load-time check `names_fit` says so), else cut at a character
/// boundary.
#[must_use]
pub(crate) fn name(s: &str) -> Name {
    let mut end = s.len().min(NAME_CAPACITY);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    Name::from(&s[..end]).expect("cut to the capacity")
}

/// Whether every articulation id and dynamic label of `spec` fits a [`Name`].
pub(crate) fn names_fit(spec: &crate::spec::LibrarySpec) -> bool {
    let fits = |s: &str| s.len() <= NAME_CAPACITY;
    spec.articulations.iter().all(|a| fits(&a.id) && a.dynamics.iter().all(|d| fits(d)))
        && spec.zones.iter().all(|z| fits(&z.dynamic) && fits(&z.articulation) && fits(&z.mic))
}

/// The release samples a held key will play at its key-up: (articulation,
/// dynamic, velocity), fixed capacity (a key holds a handful).
pub(crate) type ReleaseRecords = arrayvec::ArrayVec<(Name, Name, u8), RELEASE_RECORDS>;

/// Most zones a short layers at one key beside the one it picked.
pub(crate) const MAX_LAYERED_ZONES: usize = 32;

/// Most release records one key keeps; a record past it is not kept.
pub(crate) const RELEASE_RECORDS: usize = 16;

/// Pitch-shifter pairs a transposing library keeps ready: enough for the
/// voices that shift at once (128 KB a pair).
const SHIFTER_PAIRS: usize = 32;

// ── Amp envelopes ────────────────────────────────────────────────────────────
//
// Per-voice ENV_FLEX amp envelopes are POLICY read from the spec: an
// articulation's `amp_env` segments when authored, else the family defaults
// in `crate::spec::default_amp_env` (the decoded CSS GroupList tables, kept
// as defaults so legacy libraries play unchanged). The engine only maps a
// `VoiceKind` to a role and builds the `FlexEnv` mechanism.
// r[impl signal.soundsource.declarative]

/// What an envelope time route reads at a note's start: its velocity and
/// the controllers as its line hears them.
pub(crate) struct TimeRouteSources<'a> {
    pub velocity: u8,
    pub cc: &'a dyn Fn(u8) -> u8,
}

impl TimeRouteSources<'_> {
    /// The source of `route`: the note's velocity, or its controller.
    fn of(&self, route: &crate::spec::EnvTimeRouteSpec) -> kontakt_ahdsr::TimeSource {
        if route.source.eq_ignore_ascii_case("velocity") {
            kontakt_ahdsr::TimeSource::Velocity(f32::from(self.velocity.min(127)) / 127.0)
        } else {
            kontakt_ahdsr::TimeSource::Cc(route.cc)
        }
    }

    /// The value of `source` now, 0..=1.
    fn read(&self, source: kontakt_ahdsr::TimeSource) -> f32 {
        match source {
            kontakt_ahdsr::TimeSource::Velocity(x) => x,
            kontakt_ahdsr::TimeSource::Cc(n) => f32::from((self.cc)(n).min(127)) / 127.0,
        }
    }
}

/// `settings` with the attack and release scaled by their time routes as
/// they read at the note's start, in order (`kontakt_ahdsr::routed_steps`).
fn routed_settings(
    mut settings: kontakt_ahdsr::Settings,
    routes: &[crate::spec::EnvTimeRouteSpec],
    sources: &TimeRouteSources<'_>,
    sample_rate: u32,
) -> kontakt_ahdsr::Settings {
    for r in routes {
        let (steps, knob) = if r.stage.eq_ignore_ascii_case("attack") {
            (&mut settings.attack, kontakt_ahdsr::ATTACK_KNOB)
        } else if r.stage.eq_ignore_ascii_case("release") {
            (&mut settings.release, kontakt_ahdsr::RELEASE_KNOB)
        } else {
            continue;
        };
        *steps = kontakt_ahdsr::routed_steps(*steps, sources.read(sources.of(r)), r.intensity, knob, sample_rate);
    }
    settings
}

/// Select the amp envelope for a voice: the zone articulation's authored
/// `amp_env` first, else the spec-layer family default. `None` = flat unity.
fn amp_env_for(
    spec: &crate::spec::LibrarySpec,
    artic_id: &str,
    dynamic: &str,
    kind: &VoiceKind,
    is_sustain_layer: bool,
    sample_rate: u32,
    sources: &TimeRouteSources<'_>,
) -> Option<FlexEnv> {
    use crate::spec::AmpEnvRole;
    let role = if matches!(kind, VoiceKind::Release) {
        AmpEnvRole::Release
    } else if matches!(kind, VoiceKind::Short) {
        AmpEnvRole::Short
    } else if matches!(kind, VoiceKind::Legato) {
        AmpEnvRole::Legato
    } else if is_sustain_layer {
        AmpEnvRole::SustainLayer
    } else {
        AmpEnvRole::Other
    };
    let artic = spec.articulations.iter().find(|a| a.id.eq_ignore_ascii_case(artic_id));
    let depth_of = |a: &crate::spec::ArticulationSpec| {
        a.amp_env_depths
            .iter()
            .find(|d| d.dynamic.eq_ignore_ascii_case(dynamic))
            .map(|d| d.depth)
            .or(a.amp_env_depth)
    };
    // Kontakt's AHDSR, when the spec gives it, replaces the segments.
    if let Some((a, k)) = artic.and_then(|a| a.amp_ahdsr.as_ref().map(|k| (a, k))) {
        let settings = kontakt_ahdsr::Settings::from_ms(
            [k.attack_ms, k.hold_ms, k.decay_ms, k.release_ms],
            k.sustain,
            k.curve,
            k.ahd_only,
            sample_rate,
        );
        let release_routes = kontakt_ahdsr::ReleaseRoutes::new(
            k.routes
                .iter()
                .filter(|r| r.stage.eq_ignore_ascii_case("release"))
                .map(|r| (sources.of(r), r.intensity)),
            settings.release,
            sample_rate,
        );
        let settings = routed_settings(settings, &k.routes, sources, sample_rate);
        let mut e = FlexEnv::kontakt_ahdsr(settings).with_release_routes(release_routes);
        // a flex envelope beside it (Kontakt runs both on the volume, the
        // product ramped once): the articulation's amp_env by the stage law
        if a.amp_env_law.eq_ignore_ascii_case("kontakt") && !a.amp_env.is_empty() {
            let release = a.amp_env_release.map(|r| r as usize);
            let hold = a.amp_env_hold.unwrap_or(true);
            let sustain = kontakt_flex_sustain(&a.amp_env, hold, release);
            if let Some(table) = kontakt_flex_table(&a.amp_env, sustain, &a.amp_env_points, sources, sample_rate) {
                e = e.with_flex_beside(kontakt_flex::Flex::new(table), a.amp_env_beside.unwrap_or(1.0));
            }
        }
        return Some(match depth_of(a) {
            Some(d) => e.with_depth_and_stop(d),
            None => e,
        });
    }
    // Authored per-articulation envelope wins.
    let authored = spec
        .articulations
        .iter()
        .find(|a| a.id.eq_ignore_ascii_case(artic_id))
        .filter(|a| !a.amp_env.is_empty());
    let (segs, hold): (&[crate::spec::EnvSegmentSpec], bool) = match authored {
        Some(a) => (a.amp_env.as_slice(), a.amp_env_hold.unwrap_or(role == AmpEnvRole::SustainLayer)),
        None => crate::spec::default_amp_env(artic_id, role)?,
    };
    let release = spec
        .articulations
        .iter()
        .find(|a| a.id.eq_ignore_ascii_case(artic_id))
        .and_then(|a| a.amp_env_release)
        .map(|r| r as usize)
        .or((role == AmpEnvRole::Short).then_some(2));
    let depth = spec
        .articulations
        .iter()
        .find(|a| a.id.eq_ignore_ascii_case(artic_id))
        .and_then(|a| {
            a.amp_env_depths
                .iter()
                .find(|d| d.dynamic.eq_ignore_ascii_case(dynamic))
                .map(|d| d.depth)
                .or(a.amp_env_depth)
        });
    if let Some(a) = authored.filter(|a| a.amp_env_law.eq_ignore_ascii_case("kontakt")) {
        let sustain = kontakt_flex_sustain(segs, hold, release);
        let table = kontakt_flex_table(segs, sustain, &a.amp_env_points, sources, sample_rate)?;
        let e = FlexEnv::kontakt_flex(kontakt_flex::Flex::new(table));
        return Some(match depth {
            Some(d) => e.with_depth_and_stop(d),
            None => e,
        });
    }
    let tuples: voice::Segments<(f32, f32, f32)> = segs.iter().map(|s| (s.time_ms, s.level, s.curve)).collect();
    FlexEnv::from_segments(&tuples, 0.0, sample_rate, hold).map(|e| {
        let e = e.with_release_segment(release);
        match depth {
            Some(d) => e.with_depth_and_stop(d),
            None => e,
        }
    })
}

/// The stage a Kontakt flex envelope holds at while the key is down: the
/// one before its release segment, else (held) the last that does not
/// decay to silence; `None` plays it through.
fn kontakt_flex_sustain(segs: &[crate::spec::EnvSegmentSpec], hold: bool, release: Option<usize>) -> Option<usize> {
    match release {
        Some(r) => r.checked_sub(1),
        None if hold => segs.iter().rposition(|s| s.level > 0.01),
        None => None,
    }
}

/// A Kontakt flex envelope's stage table from its segments, its point
/// routes (`fm7_levelN`, `fm7_timeN`) read at the note's start.
fn kontakt_flex_table(
    segs: &[crate::spec::EnvSegmentSpec],
    sustain: Option<usize>,
    routes: &[crate::spec::FlexPointRouteSpec],
    sources: &TimeRouteSources<'_>,
    sample_rate: u32,
) -> Option<kontakt_flex::Table> {
    let points: voice::Segments<(f32, f32, f32)> = segs.iter().map(|s| (s.time_ms, s.level, s.curve)).collect();
    let mut table = kontakt_flex::Table::new(&points, sustain, None, sample_rate)?;
    for r in routes {
        let param = if r.param.eq_ignore_ascii_case("time") {
            kontakt_flex::PointParam::Time
        } else {
            kontakt_flex::PointParam::Level
        };
        let raw = if r.source.eq_ignore_ascii_case("velocity") {
            f32::from(sources.velocity.min(127)) / 127.0
        } else {
            f32::from((sources.cc)(r.cc).min(127)) / 127.0
        };
        let x = if r.points.is_empty() {
            raw
        } else {
            crate::spec::kontakt_table_value(&r.points, raw)
        };
        let n = usize::from(r.point.saturating_sub(1));
        table.move_point(n, param, kontakt_flex::point_factor(x, r.intensity));
    }
    Some(table)
}

/// Fractional milliseconds → frames (rounded) — for sub-ms spec values.
#[must_use]
pub fn ms_to_frames_f(ms: f32, sample_rate: u32) -> usize {
    (f64::from(ms.max(0.0)) * f64::from(sample_rate) / 1000.0).round() as usize
}

/// Frames → milliseconds (the inverse of [`ms_to_frames`]).
#[must_use]
pub fn frames_to_ms(frames: u64, sample_rate: u32) -> f32 {
    if sample_rate == 0 {
        return 0.0;
    }
    frames as f32 * 1000.0 / sample_rate as f32
}

/// Cached loop-plateau analyses, keyed by (sample identity, search window).
///
/// [`steady_loop_region`] reads EVERY frame of its search range — for a
/// sustain that is ~73% of a multi-second sample. Running it per note-on, on
/// the audio thread, meant hundreds of thousands of sample reads per voice
/// (and, for a streamed sample, a guarded chunk lookup for each of them plus
/// a request for every chunk in the file). Measured: ~250 ms of callback time
/// per chord against a 5.33 ms budget — the keys rig's glitch.
///
/// The answer depends only on the sample and the window, so it is computed
/// ONCE, on a worker, and published here. Read with a single arc-swap load
/// and a hash lookup per note-on.
type LoopKey = (usize, usize, usize, usize);

/// What we know about one (sample, window).
#[derive(Clone, Copy)]
enum LoopScan {
    Done(Option<(usize, usize)>),
}

// layout:allow(static) the loop-analysis results shared by every engine; ported as it was
static LOOP_REGIONS: std::sync::Mutex<Option<HashMap<LoopKey, LoopScan>>> = std::sync::Mutex::new(None);

/// A request for the loop-analysis worker: the sample and its window.
pub(crate) type LoopRequest = (LoopKey, Arc<SampleData>);

/// Requests one engine can have waiting for the worker; a request past it is
/// dropped (asked again at the sample's next note).
const LOOP_REQUESTS: usize = 256;

/// The loop-analysis worker: one thread for the process, started when the
/// first engine loads, reading every engine's request ring.
#[cfg(not(target_arch = "wasm32"))]
struct LoopWorker {
    queues: std::sync::Mutex<Vec<rtrb::Consumer<LoopRequest>>>,
    thread: std::thread::Thread,
}

#[cfg(not(target_arch = "wasm32"))]
// layout:allow(static) the loop-analysis worker and its engines' rings, one per process; started at load
static LOOP_WORKER: std::sync::OnceLock<LoopWorker> = std::sync::OnceLock::new();

/// A new engine's ring to the loop worker, made at load (the worker starts
/// with the first): the audio thread only pushes onto it.
pub(crate) fn loop_queue() -> rtrb::Producer<LoopRequest> {
    let (tx, rx) = rtrb::RingBuffer::new(LOOP_REQUESTS);
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Load time, not the audio thread: the registry's lock may wait.
        #[allow(clippy::disallowed_methods, reason = "engine load, not the audio thread")]
        if let Ok(mut queues) = loop_worker().queues.lock() {
            queues.push(rx);
        }
    }
    #[cfg(target_arch = "wasm32")]
    drop(rx); // no worker without threads: requests are never answered
    tx
}

#[cfg(not(target_arch = "wasm32"))]
fn loop_worker() -> &'static LoopWorker {
    LOOP_WORKER.get_or_init(|| {
        let handle = std::thread::Builder::new()
            .name("signal-loopscan".into())
            .spawn(run_loop_worker)
            .expect("the loop-analysis worker starts");
        LoopWorker {
            queues: std::sync::Mutex::new(Vec::new()),
            thread: handle.thread().clone(),
        }
    })
}

/// The worker: wakes when an engine asks (or every 50 ms), analyses each new
/// request once and publishes it; an engine gone takes its ring with it.
#[cfg(not(target_arch = "wasm32"))]
fn run_loop_worker() {
    let mut todo: Vec<LoopRequest> = Vec::new();
    loop {
        std::thread::park_timeout(std::time::Duration::from_millis(50));
        let Some(worker) = LOOP_WORKER.get() else { continue };
        // Worker thread, not the audio thread: blocking on these is correct.
        #[allow(clippy::disallowed_methods, reason = "analysis worker, not the audio thread")]
        if let Ok(mut queues) = worker.queues.lock() {
            queues.retain(|q| !(q.is_abandoned() && q.is_empty()));
            for q in queues.iter_mut() {
                while let Ok(request) = q.pop() {
                    todo.push(request);
                }
            }
        }
        for (key, data) in todo.drain(..) {
            #[allow(clippy::disallowed_methods, reason = "analysis worker, not the audio thread")]
            let known = LOOP_REGIONS
                .lock()
                .is_ok_and(|map| map.as_ref().is_some_and(|m| m.contains_key(&key)));
            if known {
                continue;
            }
            let (_, lo, hi, min_len) = key;
            let found = steady_loop_region(&data, lo, hi, min_len);
            #[allow(clippy::disallowed_methods, reason = "analysis worker, not the audio thread")]
            if let Ok(mut map) = LOOP_REGIONS.lock() {
                map.get_or_insert_with(HashMap::new).insert(key, LoopScan::Done(found));
            }
        }
    }
}

/// Ask the worker to analyse `request` (the audio thread: a push and a wake,
/// neither allocating nor waiting).
fn queue_loop_analysis(requests: &mut rtrb::Producer<LoopRequest>, request: LoopRequest) {
    // a full ring drops the request: the sample's next note asks again
    let _ = requests.push(request);
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(worker) = LOOP_WORKER.get() {
        worker.thread.unpark();
    }
}

/// The steady loop region for `data`, if it has already been analysed.
///
/// **Audio-thread safe**: never scans. A miss queues the analysis and returns
/// `None`, so the caller takes its documented fractional fallback for now and
/// the real plateau is used from the next note on.
pub(crate) fn steady_loop_region_cached(
    data: &Arc<SampleData>,
    lo: usize,
    hi: usize,
    min_len: usize,
    requests: &mut rtrb::Producer<LoopRequest>,
) -> Option<(usize, usize)> {
    // Identity by pointer: stable while the sample is resident, and a reload
    // at a new address costs one re-analysis, never a wrong answer.
    let key = (Arc::as_ptr(data) as usize, lo, hi, min_len);
    // `try_lock`, never `lock`: this runs on the audio thread, and losing the
    // race to the worker costs one fallback note, not a dropout. The worker
    // holds it only long enough to insert. Lanes render on several threads,
    // so a sibling lane may hold it for its own lookup — a few retries ride
    // that out rather than give its note the fallback.
    let mut guard = None;
    for _ in 0..64 {
        if let Ok(g) = LOOP_REGIONS.try_lock() {
            guard = Some(g);
            break;
        }
        std::hint::spin_loop();
    }
    let guard = guard?;
    // read only: the worker alone inserts, so the map never grows here
    let known = guard.as_ref().and_then(|map| map.get(&key).copied());
    drop(guard);
    match known {
        Some(LoopScan::Done(found)) => found,
        None => {
            queue_loop_analysis(requests, (key, Arc::clone(data)));
            None
        }
    }
}

/// Locate the steady-state sustain **plateau** of a decoded sample so a hold
/// loop sits on flat tone. CSS-style sustains bloom in (a slow swell), hold,
/// then swell/decay out; looping through the bloom pulses (each wrap drops
/// back to the still-rising level — the artifact heard when "holding a note")
/// and looping the tail drifts quieter. This scans a short-term RMS envelope
/// across `[lo, hi)` and returns the longest contiguous run whose level stays
/// within a threshold of the sample's peak, trimmed one hop inside each edge so
/// the loop — and the crossfade material just before `loop_start` — are all on
/// the plateau. `None` when no run at least `min_len` frames long exists (the
/// caller then falls back to fractional loop points).
fn steady_loop_region(data: &SampleData, lo: usize, hi: usize, min_len: usize) -> Option<(usize, usize)> {
    const HOP: usize = 1024;
    let hi = hi.min(data.num_frames);
    if hi <= lo + min_len + 4 * HOP {
        return None;
    }
    // Fine short-term RMS envelope (mid channel) over the search range.
    let mut fine: Vec<f32> = Vec::new();
    let mut f = lo;
    while f + HOP <= hi {
        let mut sum = 0.0f64;
        for i in f..f + HOP {
            let (l, r) = data.frame(i);
            let m = 0.5 * (l as f64 + r as f64);
            sum += m * m;
        }
        fine.push((sum / HOP as f64).sqrt() as f32);
        f += HOP;
    }
    let n = fine.len();
    if n < 4 {
        return None;
    }
    // Smooth to a macro-envelope so bow vibrato / tremolo ripple (~6 Hz) and
    // fine bow noise are averaged out — otherwise the plateau is chopped into
    // sub-cycle fragments. Window ≈ 250 ms (a few vibrato periods).
    let win = ((data.sample_rate as usize * 250 / 1000 / HOP).max(1)).min(n / 2 + 1);
    let mut sm = vec![0.0f32; n];
    for (i, out) in sm.iter_mut().enumerate().take(n) {
        let a = i.saturating_sub(win);
        let b = (i + win + 1).min(n);
        let slice = &fine[a..b];
        *out = slice.iter().copied().sum::<f32>() / slice.len() as f32;
    }
    // Take the WIDEST steady body — the longest contiguous run of the smoothed
    // envelope at/above a fraction of its peak. A LONG loop is the key to not
    // sounding "loopy": a short window repeats ~1–2×/s and the ear locks onto
    // it as a pulse, whereas a multi-second loop reads as natural bow evolution
    // (one seam every few seconds, hidden by the crossfade). The threshold is
    // loose (on the vibrato-averaged macro-envelope) so the run spans the whole
    // body between the attack bloom and the end decay, not a narrow plateau.
    let peak = sm.iter().copied().fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return None;
    }
    let thr = 0.55 * peak;
    let (mut best_start, mut best_len) = (0usize, 0usize);
    let (mut run_start, mut run_len, mut in_run) = (0usize, 0usize, false);
    for (i, &v) in sm.iter().enumerate() {
        if v >= thr {
            if !in_run {
                in_run = true;
                run_start = i;
                run_len = 0;
            }
            run_len += 1;
            if run_len > best_len {
                best_len = run_len;
                best_start = run_start;
            }
        } else {
            in_run = false;
        }
    }
    if best_len == 0 {
        return None;
    }
    // Pull one smoothing window inside each edge so the loop — and the crossfade
    // material just before `loop_start` — stay off the ramp shoulders.
    let a = best_start + win;
    let b = (best_start + best_len).saturating_sub(win);
    if b <= a {
        return None;
    }
    let start_f = lo + a * HOP;
    let end_f = lo + b * HOP;
    (end_f > start_f + min_len).then_some((start_f, end_f))
}

/// MIDI velocity → linear gain. Standard square-curve mapping
/// (`(v/127)^2`), which approximates the perceptual MIDI velocity curve
/// without needing a per-library response table.
#[inline]
#[must_use]
pub fn velocity_gain(velocity: u8) -> f32 {
    let v = (velocity as f32 / 127.0).clamp(0.0, 1.0);
    v * v
}

/// A miss in words, cut short to a length kept in place.
type Miss = arrayvec::ArrayString<160>;

/// `value` last in `recent`, of at most `limit`. Allocates nothing in a ring
/// made with that room: a miss is told on the audio thread.
fn push_recent(recent: &mut VecDeque<Miss>, value: std::fmt::Arguments<'_>, limit: usize) {
    let mut words = Cut(Miss::new());
    let _ = std::fmt::Write::write_fmt(&mut words, value);
    let value = words.0;
    if recent.back() == Some(&value) {
        return;
    }
    if recent.len() >= limit {
        recent.pop_front();
    }
    recent.push_back(value);
}

fn zone_choke_group(zone: &crate::spec::ZoneSpec) -> Option<u64> {
    if !zone.choke_group.is_empty() {
        Some(stable_group_hash(&zone.choke_group))
    } else if !zone.group.is_empty() {
        Some(stable_group_hash(&zone.group))
    } else {
        None
    }
}

fn stable_group_hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn push_unique_u64(values: &mut Vec<u64>, value: u64) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn push_unique_group_limit(values: &mut Vec<(u64, usize)>, group: u64, limit: usize) {
    if let Some((_, existing)) = values.iter_mut().find(|(existing, _)| *existing == group) {
        *existing = (*existing).min(limit);
    } else {
        values.push((group, limit));
    }
}

/// Whether `s`, trimmed, is one of `keys` ignoring ASCII case — the zone
/// labels' matching, without lowercasing into a new string: these run per
/// zone per note on the audio thread, where an allocation is a spike.
fn is_one_of(s: &str, keys: &[&str]) -> bool {
    let t = s.trim();
    keys.iter().any(|k| t.eq_ignore_ascii_case(k))
}

fn zone_is_one_shot(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(&zone.trigger_mode, &["one-shot", "one_shot", "oneshot"])
}

fn zone_is_release_trigger(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(&zone.trigger_mode, &["release", "note-release", "note_release", "key-up", "key_up"])
}

fn zone_is_pedal_down_trigger(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(
        &zone.trigger_mode,
        &["pedal-down", "pedal_down", "pedaldown", "sustain-down", "sustain_down"],
    )
}

fn zone_is_pedal_up_trigger(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(&zone.trigger_mode, &["pedal-up", "pedal_up", "pedalup", "sustain-up", "sustain_up"])
}

fn zone_is_cc_trigger(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(&zone.trigger_mode, &["cc", "cc-threshold", "cc_threshold", "controller"])
}

fn zone_is_aftertouch_trigger(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(
        &zone.trigger_mode,
        &[
            "aftertouch",
            "channel-aftertouch",
            "channel_aftertouch",
            "poly-aftertouch",
            "poly_aftertouch",
            "pressure",
        ],
    )
}

fn trigger_value_range(zone: &crate::spec::ZoneSpec) -> std::ops::RangeInclusive<u8> {
    let min = if zone.trigger_value_min == 0 { 64 } else { zone.trigger_value_min };
    let max = if zone.trigger_value_max == 0 { 127 } else { zone.trigger_value_max };
    min..=max
}

fn zone_cc_trigger_crossed(zone: &crate::spec::ZoneSpec, controller: u8, old_value: u8, value: u8) -> bool {
    if !zone_is_cc_trigger(zone) || zone.trigger_cc != controller {
        return false;
    }
    let range = trigger_value_range(zone);
    !range.contains(&old_value) && range.contains(&value)
}

fn zone_aftertouch_trigger_crossed(zone: &crate::spec::ZoneSpec, note: Option<u8>, old_value: u8, value: u8) -> bool {
    if !zone_is_aftertouch_trigger(zone) {
        return false;
    }
    if let Some(note) = note
        && !(zone.key_min..=zone.key_max).contains(&note)
    {
        return false;
    }
    let range = trigger_value_range(zone);
    !range.contains(&old_value) && range.contains(&value)
}

/// Whether a library is a percussion / drum-kit (plays at natural pitch).
/// Driven by the retag-derived `category` / `instrument` so no per-pack flag
/// is needed; sampled instruments (default empty/melodic) stay pitched.
fn spec_is_percussion(spec: &crate::spec::LibrarySpec) -> bool {
    let cat = spec.category.to_ascii_lowercase();
    if cat.contains("drum") || cat.contains("percussion") {
        return true;
    }
    let inst = spec.instrument.to_ascii_lowercase();
    const PERC: &[&str] = &[
        "kick", "snare", "tom", "hat", "ride", "crash", "china", "splash", "cymbal", "clap", "cowbell", "perc", "drum",
    ];
    PERC.iter().any(|p| inst.contains(p))
}

/// Each zone's mic rank among the sorted distinct mic names, and the names
/// (see `SampleEngine::zone_mic_rank`).
fn zone_mic_ranks(zones: &[crate::spec::ZoneSpec]) -> (Box<[u16]>, Box<[String]>) {
    let mut names: Vec<String> = zones.iter().map(|z| z.mic.clone()).collect();
    names.sort();
    names.dedup();
    let ranks = zones.iter().map(|z| names.binary_search(&z.mic).map_or(0, |i| i as u16)).collect();
    (ranks, names.into_boxed_slice())
}

/// For each key, the `trigger` zones covering it, in zone order (see
/// `SampleEngine::zone_keys`).
fn zone_key_index(zones: &[crate::spec::ZoneSpec], trigger: ZoneTrigger) -> Box<[Box<[u32]>]> {
    let mut keys: Vec<Vec<u32>> = vec![Vec::new(); 128];
    for (i, z) in zones.iter().enumerate() {
        if !zone_trigger_matches(z, trigger) {
            continue;
        }
        for k in z.key_min..=z.key_max.min(127) {
            keys[k as usize].push(i as u32);
        }
    }
    keys.into_iter().map(Vec::into_boxed_slice).collect()
}

fn zone_trigger_matches(zone: &crate::spec::ZoneSpec, trigger: ZoneTrigger) -> bool {
    if zone.disabled {
        return false;
    }
    match trigger {
        ZoneTrigger::Attack => {
            !zone_is_release_trigger(zone)
                && !zone_is_pedal_down_trigger(zone)
                && !zone_is_pedal_up_trigger(zone)
                && !zone_is_cc_trigger(zone)
                && !zone_is_aftertouch_trigger(zone)
        }
        ZoneTrigger::Release => zone_is_release_trigger(zone),
        ZoneTrigger::PedalDown => zone_is_pedal_down_trigger(zone),
        ZoneTrigger::PedalUp => zone_is_pedal_up_trigger(zone),
        ZoneTrigger::Cc => zone_is_cc_trigger(zone),
        ZoneTrigger::Aftertouch => zone_is_aftertouch_trigger(zone),
    }
}

fn zone_is_alternating_loop(zone: &crate::spec::ZoneSpec) -> bool {
    is_one_of(&zone.playback_mode, &["alternate", "alternating", "ping-pong", "ping_pong"])
}

fn dynamic_label_for_velocity(dynamics: &[String], velocity: u8) -> Option<&str> {
    if dynamics.is_empty() {
        return None;
    }

    // numeric labels (velocities): the nearest; parsed in place, no list
    if dynamics.iter().all(|label| label.parse::<u8>().is_ok()) {
        let label = dynamics
            .iter()
            .min_by_key(|label| label.parse::<u8>().map_or(u8::MAX, |value| value.abs_diff(velocity)))?;
        return Some(label.as_str());
    }

    let n = dynamics.len();
    let idx = (velocity as usize * n / 128).min(n - 1);
    Some(dynamics[idx].as_str())
}

fn select_zone_rr_slot(
    zones: &[crate::spec::ZoneSpec],
    indices: &[usize],
    rr_counter: usize,
    last_slot: Option<u32>,
    random_state: &mut u64,
    forced: Option<impl Fn(usize) -> usize>,
    rr_slots: &mut Vec<u32>,
) -> u32 {
    debug_assert!(!indices.is_empty());
    // A reused buffer: this runs per note on the audio thread.
    rr_slots.clear();
    rr_slots.extend(indices.iter().map(|&idx| zones[idx].rr_index));
    rr_slots.sort_unstable();
    rr_slots.dedup();
    if rr_slots.len() == 1 {
        return rr_slots[0];
    }
    // Which of so many, said by the note's turn or a render's pin: of the
    // slots there are, not a raw rr_index value, which may be sparse.
    if let Some(forced) = forced {
        return rr_slots[forced(rr_slots.len())];
    }

    // Matched without lowercasing into a new string: this runs per note.
    let raw = zones[indices[0]].rr_mode.trim();
    let mode = ["random", "no-repeat-random", "no_repeat_random", "norepeat", "no-repeat"]
        .into_iter()
        .find(|k| raw.eq_ignore_ascii_case(k))
        .unwrap_or("");
    match mode {
        "random" => rr_slots[next_zone_random(random_state) % rr_slots.len()],
        "no-repeat-random" | "no_repeat_random" | "norepeat" | "no-repeat" => {
            let mut slot = rr_slots[next_zone_random(random_state) % rr_slots.len()];
            if Some(slot) == last_slot {
                let pos = rr_slots.iter().position(|candidate| *candidate == slot).unwrap_or(0);
                slot = rr_slots[(pos + 1) % rr_slots.len()];
            }
            slot
        }
        _ => rr_slots[rr_counter % rr_slots.len()],
    }
}

fn select_zone_rr_index_by_slot(zones: &[crate::spec::ZoneSpec], indices: &[usize], selected: u32) -> usize {
    debug_assert!(!indices.is_empty());
    indices
        .iter()
        .copied()
        .find(|&idx| zones[idx].rr_index == selected)
        .unwrap_or(indices[0])
}

fn next_zone_random(state: &mut u64) -> usize {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    ((x.wrapping_mul(0x2545_f491_4f6c_dd1d)) >> 32) as usize
}

fn half_pedal_release_frames(base_frames: usize, cc64_value: u8, curve: &str, max_multiplier: f32) -> usize {
    if cc64_value == 0 || cc64_value >= 64 {
        return base_frames;
    }
    let position = (cc64_value as f32 / 63.0).clamp(0.0, 1.0);
    // No copy of the name: this runs in the audio callback.
    let is = |names: [&str; 3]| names.iter().any(|name| curve.trim().eq_ignore_ascii_case(name));
    let shaped = if is(["squared", "square", "pow2"]) {
        position * position
    } else if is(["sqrt", "square-root", "square_root"]) {
        position.sqrt()
    } else {
        position
    };
    let max_multiplier = max_multiplier.max(1.0);
    let multiplier = 1.0 + (max_multiplier - 1.0) * shaped;
    ((base_frames as f32) * multiplier).round() as usize
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;

/// Pick the articulation a patch should start on: a *playable* body layer.
///
/// Rules, in order — Sustain first, then anything note-on can trigger
/// (Release/Legato fire from note-off or another voice, so defaulting to one
/// is silence), skipping mechanical / pedal companion layers, and — the part
/// that matters most — only ever choosing an articulation that HAS ZONES.
/// Specs ship declared-but-empty articulations (Keyscape's C7 lists
/// `grndpnopdl` with zero zones); starting there means every note sounds as
/// a release click with no body.
#[must_use]
pub fn default_articulation(spec: &crate::spec::LibrarySpec) -> Option<String> {
    // `pdl` is Keyscape's pedal spelling — "ped" alone misses `grndpnopdl`.
    let is_aux = |id: &str| {
        let l = id.to_ascii_lowercase();
        l.contains("mch") || l.contains("mech") || l.contains("ped") || l.contains("pdl")
    };
    let playable = |a: &crate::spec::ArticulationSpec| !matches!(a.kind, ArticulationKind::Release | ArticulationKind::Legato);
    // Convention-mode packs (Keyscape's) declare articulations with NO zones
    // — the mapping comes from filenames at load. Zone counts are therefore
    // only a *preference*, never a requirement: rank zoned candidates first,
    // then the same filters without the zone test.
    let has_zones = |id: &str| spec.zones.iter().any(|z| z.articulation == id);
    let pick = |want_zones: bool| -> Option<&crate::spec::ArticulationSpec> {
        let zoned = |a: &crate::spec::ArticulationSpec| !want_zones || has_zones(&a.id);
        spec.articulations
            .iter()
            .find(|a| a.kind == ArticulationKind::Sustain && !is_aux(&a.id) && zoned(a))
            .or_else(|| spec.articulations.iter().find(|a| playable(a) && !is_aux(&a.id) && zoned(a)))
            .or_else(|| spec.articulations.iter().find(|a| playable(a) && zoned(a)))
    };
    pick(true)
        .or_else(|| pick(false))
        // Nothing playable at all: take the first declared articulation so a
        // caller still has an id to work with.
        .or_else(|| spec.articulations.first())
        .map(|a| a.id.clone())
}

/// Controller `cc` as line `line` hears it (see [`SampleEngine::line_cc`]).
fn line_cc(lines: &[LegatoLine], ccs: &[u8; 128], line: usize, cc: u8) -> u8 {
    let global = ccs.get(usize::from(cc)).copied().unwrap_or(0);
    match (cc, lines.get(line)) {
        (1, Some(l)) => l.cc1,
        (2, Some(l)) => l.cc2,
        _ => global,
    }
}

#[cfg(test)]
mod hole_detector_tests {
    use super::HoleDetector;

    /// Feed a pattern of magnitudes, return (holes, total silent frames).
    fn run(pattern: &[f32]) -> (usize, usize) {
        let mut d = HoleDetector::default();
        let (mut holes, mut frames) = (0, 0);
        for &m in pattern {
            if let Some(run) = d.feed(m) {
                holes += 1;
                frames += run;
            }
        }
        (holes, frames)
    }

    /// **The bug this detector replaced.** A note begins with legitimate
    /// silence — `start_hold`, `attack_delay`, a velocity crossfade at zero —
    /// and the previous metric counted every frame of it. A chord's worth
    /// made thousands of phantom "gaps" and sent us chasing the streamer.
    #[test]
    fn silence_before_the_first_signal_is_not_a_hole() {
        assert_eq!(run(&[0.0, 0.0, 0.0, 0.0, 0.5, 0.5]), (0, 0));
    }

    /// Silence after the last signal is not a hole either: the note may
    /// simply have ended, and nothing has resumed to prove otherwise.
    #[test]
    fn trailing_silence_is_not_a_hole() {
        assert_eq!(run(&[0.5, 0.5, 0.0, 0.0, 0.0]), (0, 0));
    }

    /// Signal, silence, signal — audio that stopped and came back. That is a
    /// hole, and it is what a listener hears as a click.
    #[test]
    fn silence_between_signal_is_a_hole() {
        assert_eq!(run(&[0.5, 0.0, 0.0, 0.0, 0.5]), (1, 3));
    }

    /// Several separate dropouts are several holes, not one long one — the
    /// distinction between a single glitch and continuous crackle.
    #[test]
    fn each_dropout_counts_once() {
        assert_eq!(run(&[0.5, 0.0, 0.5, 0.0, 0.0, 0.5]), (2, 3));
    }

    /// Continuous signal has no holes at all, however quiet, as long as it
    /// is not exactly zero.
    #[test]
    fn quiet_but_present_signal_is_not_a_hole() {
        assert_eq!(run(&[1.0e-7, 1.0e-7, 1.0e-7]), (0, 0));
    }

    /// `reset` drops the run in progress — used when every voice has gone,
    /// so the next note cannot close a "hole" spanning the silence between
    /// two phrases.
    #[test]
    fn reset_forgets_the_run_in_progress() {
        let mut d = HoleDetector::default();
        assert_eq!(d.feed(0.5), None);
        assert_eq!(d.feed(0.0), None);
        d.reset();
        assert_eq!(d.feed(0.5), None, "the silence across a reset is not a hole");
    }
}

/// What fits of what is written.
struct Cut(Miss);

impl std::fmt::Write for Cut {
    fn write_str(&mut self, more: &str) -> std::fmt::Result {
        for c in more.chars() {
            self.0.try_push(c).map_err(|_| std::fmt::Error)?;
        }
        Ok(())
    }
}
