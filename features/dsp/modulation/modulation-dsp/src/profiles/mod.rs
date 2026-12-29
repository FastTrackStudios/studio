//! How a modulation profile reaches the DSP: the panel's [`Controls`], the
//! one [`apply`] that points the four chains at a profile, and the
//! [`shape`] a face draws from the engines themselves.
//!
//! What a profile *is* — its circuit, its voicing, its knobs, the rail it
//! sits on — is data, and lives in the `modulation` contract
//! (`modulation::profiles`), moved there from here so a face needs no DSP.
//!
//! Pure arithmetic over the chains — no GUI, no framework deps.

use modulation::profiles::{ANALOG_STYLES, Character, Circuit, Knob, Profile, WAH_SHAPES};
use modulation::{AnalogStyle, TremMode, WahMode, WahSource};

use crate::chorus::chain::ChorusChain;
use crate::phaser::PhaserChain;
use crate::trem::chain::TremChain;
use crate::wah::chain::WahChain;

// ── The mapping ──────────────────────────────────────────────────────────

/// The panel's knobs, normalised the way the parameters are.
///
/// **0.5 is the circuit as designed** on the four circuit knobs, exactly as
/// the saturator's are: a panel at noon is the voicing above and nothing
/// else. `rate`, `depth` and `mix` are absolute, because they mean the same
/// thing on every modulator ever built.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Controls {
    /// Normalised rate — see [`rate_hz_from`] for the taper. What the
    /// modulator runs at while [`Self::clock`] is [`Clock::Free`].
    pub rate: f32,
    pub depth: f32,
    pub mix: f32,
    pub knobs: [f32; 4],
    /// Free in Hz, or locked to the host's tempo.
    pub clock: Clock,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            rate: 0.5,
            depth: 0.5,
            mix: 0.5,
            knobs: [0.5; 4],
            clock: Clock::Free,
        }
    }
}

/// What a modulator's cycle is timed by.
///
/// A choice, not a default: a synced modulator is locked to the host's bar
/// line and stands still while the transport does, which is right for a
/// tremolo on a track and wrong for one on a stage with no transport at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Clock {
    /// Its own clock, at the Rate knob's Hz.
    #[default]
    Free,
    /// One cycle per note value, phase-locked to the transport.
    Synced(dsp_core::time::MusicalTime),
}

impl Clock {
    /// One cycle per the note value the contract's `rate_div` has at `at`.
    #[must_use]
    pub fn to_note(at: f64) -> Self {
        Self::Synced(dsp_core::time::MusicalTime::from_param(at.round() as i32))
    }

    /// How many quarter notes a cycle lasts, when a note value times it.
    #[must_use]
    pub fn quarters(self) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Synced(note) => Some(note.quarter_notes()),
        }
    }
}

/// The rate knob's range.
///
/// Modulation rate is heard logarithmically — the step from 0.1 to 0.2 Hz is as
/// big a musical move as 5 to 10 — so the knob is exponential and a linear one
/// would spend most of its travel above the useful range.
pub const RATE_MIN_HZ: f32 = 0.05;
pub const RATE_MAX_HZ: f32 = 20.0;

/// Normalised knob → Hz.
#[must_use]
pub fn rate_hz_from(knob: f32) -> f32 {
    let k = knob.clamp(0.0, 1.0);
    // Clamped rather than trusted: the round trip through log/exp lands a
    // few ulps past the top, and a rate that is 20.000002 Hz would fail its
    // own range check.
    (RATE_MIN_HZ * exp2(k * log2(RATE_MAX_HZ / RATE_MIN_HZ))).clamp(RATE_MIN_HZ, RATE_MAX_HZ)
}

/// Hz → normalised knob, so a profile's resting rate can be shown on the
/// same control the user turns.
#[must_use]
pub fn rate_knob_from(hz: f32) -> f32 {
    let hz = hz.clamp(RATE_MIN_HZ, RATE_MAX_HZ);
    (log2(hz / RATE_MIN_HZ) / log2(RATE_MAX_HZ / RATE_MIN_HZ)).clamp(0.0, 1.0)
}

fn log2(x: f32) -> f32 {
    x.max(1.0e-9).ln() / std::f32::consts::LN_2
}

fn exp2(x: f32) -> f32 {
    (x * std::f32::consts::LN_2).exp()
}

/// A centred trim: 0.5 is `at_noon`, and the ends reach `lo` and `hi`.
fn trim(knob: f32, at_noon: f32, lo: f32, hi: f32) -> f32 {
    let k = knob.clamp(0.0, 1.0);
    if k >= 0.5 {
        ((hi - at_noon) * (k - 0.5)).mul_add(2.0, at_noon)
    } else {
        ((at_noon - lo) * k).mul_add(2.0, lo)
    }
}

/// A centred trim read logarithmically — for the controls where the ear hears
/// ratios rather than differences (a crossover frequency, a filter Q).
fn trim_ratio(knob: f32, at_noon: f32, octaves: f32, lo: f32, hi: f32) -> f32 {
    let k = (knob.clamp(0.0, 1.0) - 0.5) * 2.0 * octaves;
    (at_noon * exp2(k)).clamp(lo, hi)
}

/// Pick a variant by index from a knob, over `count` choices.
fn pick(knob: f32, at_noon: f32, count: usize) -> usize {
    let n = count.max(1);
    // The knob spans every choice; noon is wherever the profile put it only
    // in the sense that a fresh panel opens there, so the taper is plain.
    let idx = (knob.clamp(0.0, 1.0) * n as f32) as usize;
    if knob >= 0.999 {
        n - 1
    } else if (knob - 0.5).abs() < 1.0e-6 {
        (at_noon as usize).min(n - 1)
    } else {
        idx.min(n - 1)
    }
}

/// What a profile and its controls come to, in the units the engines take.
///
/// The one place that knows how a knob reaches the DSP: [`apply`] writes this
/// into the chains, and [`crate::picture`] draws from it, so the picture on
/// the panel is the movement the audio thread applies rather than a drawing
/// of one. What a profile doesn't wire is at its default here, so switching
/// profiles never inherits the last one's feedback.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub circuit: Circuit,
    /// The free rate, Hz.
    pub rate_hz: f64,
    pub clock: Clock,
    pub depth: f64,
    /// 1 on a wet-only circuit, which ignores the mix knob rather than
    /// pretending: see `Voicing::wet_only`.
    pub mix: f64,
    pub voices: usize,
    pub colour: f64,
    pub feedback: f64,
    pub width: f64,
    pub groove: f64,
    pub feel: f64,
    pub accent: f64,
    pub analog: AnalogStyle,
    /// `None` on a circuit without one: its chain keeps the last.
    pub crossover_hz: Option<f64>,
    /// The middle of a phaser's sweep.
    pub centre_hz: f64,
    pub position: f64,
    pub resonance: f64,
    pub sensitivity: f64,
    pub stages: usize,
    pub pattern: f64,
    pub shape: WahMode,
}

impl Settings {
    /// `controls` on `profile`. Allocation-free: the audio thread asks every
    /// block.
    #[must_use]
    pub fn of(profile: &Profile, controls: &Controls) -> Self {
        let v = &profile.voicing;
        let mut settings = Self {
            circuit: v.circuit,
            rate_hz: f64::from(rate_hz_from(controls.rate)),
            clock: controls.clock,
            depth: f64::from(controls.depth.clamp(0.0, 1.0)),
            mix: if v.wet_only { 1.0 } else { f64::from(controls.mix.clamp(0.0, 1.0)) },
            voices: 2,
            colour: 0.5,
            feedback: 0.0,
            width: 0.5,
            groove: 0.0,
            feel: 0.0,
            accent: 0.0,
            analog: AnalogStyle::Clean,
            crossover_hz: None,
            centre_hz: 700.0,
            position: 0.3,
            resonance: 6.0,
            sensitivity: 0.5,
            stages: 2,
            pattern: 0.5,
            shape: WahMode::Classic,
        };
        if let Circuit::Wah { source, filter } = v.circuit {
            settings.shape = filter;
            if source == WahSource::Envelope {
                settings.pattern = 0.0;
            }
        }
        for (knob, value) in v.knobs.iter().zip(controls.knobs) {
            settings.turn(*knob, value.clamp(0.0, 1.0));
        }
        settings
    }

    fn turn(&mut self, knob: Knob, v: f32) {
        let between = |lo: f32, hi: f32| f64::from(trim(v, knob.at_noon, lo, hi));
        let steps = || trim(v, knob.at_noon, 1.0, 4.0).round().clamp(1.0, 4.0) as usize;
        match knob.role {
            Character::None => {}
            Character::Voices => self.voices = steps(),
            Character::Colour => self.colour = between(0.0, 1.0),
            Character::Feedback => self.feedback = between(0.0, 0.95),
            Character::Width => self.width = between(0.0, 1.0),
            Character::Groove => self.groove = between(-1.0, 1.0),
            Character::Feel => self.feel = between(-1.0, 1.0),
            Character::Accent => self.accent = between(-1.0, 1.0),
            Character::Analog => self.analog = ANALOG_STYLES[pick(v, knob.at_noon, ANALOG_STYLES.len())],
            Character::Crossover => self.crossover_hz = Some(f64::from(trim_ratio(v, knob.at_noon, 1.5, 100.0, 4_000.0))),
            Character::Centre => self.centre_hz = f64::from(trim_ratio(v, knob.at_noon, 2.0, 100.0, 4_000.0)),
            Character::Position => self.position = between(0.0, 1.0),
            Character::Resonance => self.resonance = f64::from(trim_ratio(v, knob.at_noon, 1.2, 1.0, 20.0)),
            Character::Sensitivity => self.sensitivity = between(0.0, 1.0),
            Character::Stages => self.stages = steps(),
            Character::Pattern => self.pattern = between(0.0, 1.0),
            Character::Shape => self.shape = WAH_SHAPES[pick(v, knob.at_noon, WAH_SHAPES.len())],
        }
    }
}

/// Point the engines at a profile: [`Settings::of`] it, written into the
/// profile's own chain. The plugin calls it every block.
///
/// The other chains keep whatever they had, so switching back to a family
/// finds it as you left it.
///
/// Allocation-free once the profile's chorus engine is in the chain:
/// [`ChorusChain::set_engine`] builds one the first time it is picked
/// (`modulation-engine` builds it on the control side and installs it
/// first, [`ChorusChain::install_engine`]). Everything else here is plain
/// field writes.
pub fn apply(
    profile: &Profile,
    controls: &Controls,
    chorus: &mut ChorusChain,
    trem: &mut TremChain,
    wah: &mut WahChain,
    phaser: &mut PhaserChain,
) {
    let s = Settings::of(profile, controls);
    match s.circuit {
        Circuit::Delay { engine, effect } => {
            chorus.set_engine(engine);
            chorus.effect_type = effect;
            chorus.rate_hz = s.rate_hz;
            chorus.cycle_quarters = s.clock.quarters();
            chorus.depth = s.depth;
            chorus.mix = s.mix;
            chorus.feedback = s.feedback;
            chorus.color = s.colour;
            chorus.width = s.width;
            chorus.num_voices = s.voices;
        }
        Circuit::Tremolo { mode } => {
            trem.set_mode(mode);
            trem.set_depth(s.depth);
            trem.mix = s.mix;
            set_clock(&mut trem.modulator.trigger, s.rate_hz, s.clock);
            // Stereo voicing is a 90° offset; the chain only reads its stereo
            // path when `stereo_phase` is nonzero.
            let (phase, offset) = if mode == TremMode::Stereo { (90.0, 0.25) } else { (0.0, 0.0) };
            trem.stereo_phase = phase;
            trem.modulator.stereo_offset = offset;
            trem.groove = s.groove;
            trem.feel = s.feel;
            trem.accent = s.accent;
            trem.set_analog_style(s.analog);
            if let Some(hz) = s.crossover_hz {
                trem.tremolo_l.crossover_freq = hz;
                trem.tremolo_r.crossover_freq = hz;
            }
        }
        Circuit::Wah { source, .. } => {
            wah.source = source;
            wah.env_amount = s.depth;
            wah.mix = s.mix;
            set_clock(&mut wah.modulator.trigger, s.rate_hz, s.clock);
            wah.set_mode(s.shape);
            wah.base_position = s.position;
            wah.sensitivity = s.sensitivity;
            wah.pattern_amount = s.pattern;
            wah.set_q(s.resonance);
            wah.filter_l.stages = s.stages;
            wah.filter_r.stages = s.stages;
        }
        Circuit::Phaser => {
            phaser.rate_hz = s.rate_hz;
            phaser.cycle_quarters = s.clock.quarters();
            phaser.depth = s.depth;
            phaser.mix = s.mix;
            phaser.feedback = s.feedback;
            phaser.width = s.width;
            phaser.centre_hz = s.centre_hz;
            phaser.notches = s.stages;
        }
    }
}

/// Put a modulator on its clock: its own at `rate`, or the host's.
///
/// Belongs here rather than in the plugin's constructor: a chain that has a
/// rate but is still waiting for a transport does not move at all, and the
/// editor builds its own chains to draw from. Setting it in one place and not
/// the other is how the panel ended up drawing a flat line for a tremolo — so
/// this stays the only place a modulator's clock is configured.
fn set_clock(trigger: &mut crate::trem::fts_modulation::TriggerEngine, rate: f64, clock: Clock) {
    use crate::trem::fts_modulation::{TriggerMode, tempo::SyncDivision};
    trigger.rate_hz = rate;
    match clock {
        Clock::Free => {
            trigger.mode = TriggerMode::Free;
            trigger.division = SyncDivision::FreeHz;
        }
        Clock::Synced(note) => {
            trigger.mode = TriggerMode::Sync;
            trigger.division = SyncDivision::from(note);
        }
    }
}

// ── The shape ────────────────────────────────────────────────────────────

/// Sample one cycle of what a profile *moves*, normalised to 0..1.
///
/// This is the modulator's equivalent of the saturator's transfer curve, and
/// it is taken from the engines for the same reason: a drawn sine is a
/// picture of a chorus rather than of this one. The tape engine wanders on
/// wow and flutter that are not locked to the rate; the orbit engine's line
/// depends on a second slow rotation; a tremolo with groove on it is not
/// symmetrical any more. All of that is in here because all of it is audible.
///
/// What is being plotted differs by circuit, and honestly so:
///
/// - **Delay circuits** plot *delay time*, which is what the LFO actually
///   moves. The pitch wobble and the comb are both downstream of this line.
/// - **Tremolo** plots the gain the amplitude modulator applies — the shape
///   the level literally follows.
/// - **Wah** plots the modulator driving the cutoff. On an envelope-driven
///   profile there is nothing periodic to draw, and the line is flat at the
///   pedal position: correct, and worth seeing, because that circuit responds
///   to playing rather than to time.
/// - **Phaser** plots its filters' frequency, in octaves.
///
/// Normalisation is per-circuit against its own range, so the drawing fills
/// the box whatever the units are. `out` may be any length ≥ 2.
pub fn shape(profile: &Profile, controls: &Controls, out: &mut [f64]) {
    if out.is_empty() {
        return;
    }
    let mut chorus = ChorusChain::new();
    let mut trem = TremChain::new();
    let mut wah = WahChain::new();
    let mut phaser = PhaserChain::new();
    apply(profile, controls, &mut chorus, &mut trem, &mut wah, &mut phaser);

    match profile.voicing.circuit {
        Circuit::Delay { engine, effect } => {
            crate::chorus::analysis::delay_cycle(
                engine,
                effect,
                chorus.rate_hz,
                chorus.depth,
                chorus.color,
                chorus.feedback,
                0.0,
                out,
            );
        }
        Circuit::Tremolo { .. } => {
            let clock = OneCycle::of(&trem.modulator, out.len());
            trem.modulator.update(clock.sample_rate);
            trem.modulator.reset();
            for (i, slot) in out.iter_mut().enumerate() {
                trem.modulator.tick(&clock.transport_at(i), 0.0);
                *slot = trem.modulator.output();
            }
        }
        Circuit::Wah { source, .. } => {
            let n = out.len().max(2);
            if source == WahSource::Envelope {
                // Nothing periodic drives this one — the line is where the
                // pedal is sitting, and it does not move until you play.
                out.fill(wah.base_position);
                // Already in 0..1, and a flat line has no range to normalise
                // against: drawn where the pedal actually is.
                return;
            }
            let clock = OneCycle::of(&wah.modulator, n);
            wah.modulator.update(clock.sample_rate);
            wah.modulator.reset();
            for (i, slot) in out.iter_mut().enumerate() {
                wah.modulator.tick(&clock.transport_at(i), 0.0);
                *slot = wah.modulator.output().mul_add(wah.pattern_amount, wah.base_position);
            }
        }
        Circuit::Phaser => {
            let n = out.len() as f64;
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = crate::phaser::swept(phaser.centre_hz, phaser.depth, i as f64 / n).log2();
            }
        }
    }
    // A circuit that is not moving has no range to scale against, so the
    // caller says where to draw the line instead. Mid-height for anything
    // measured in its own units (a delay in ms means nothing as a height);
    // the wah's own position when it is a position.
    normalise(out, 0.5);
}

/// A pretend clock that runs a modulator through exactly one cycle in `n`
/// ticks, whatever its real rate — the trick the chorus analysis uses.
///
/// Free, that is a sample rate of `n` cycles' worth of Hz. Synced, the
/// modulator reads the transport, so the transport is what moves: playing,
/// at a tempo that crosses one note value in `n` ticks of a sample rate of
/// `n`. A synced chain drawn against a stopped transport stands still, which
/// is the flat line this exists to avoid.
struct OneCycle {
    sample_rate: f64,
    /// Quarter notes per tick, when synced.
    synced_qn_per_tick: Option<f64>,
}

impl OneCycle {
    fn of(modulator: &crate::trem::fts_modulation::Modulator, n: usize) -> Self {
        let n = n.max(2) as f64;
        let trigger = &modulator.trigger;
        let qn = trigger.sync_division().quarter_notes();
        if trigger.sync_division().is_free() || qn <= 0.0 {
            let rate = trigger.rate_hz.max(1.0e-6);
            Self {
                sample_rate: n * rate.max(1.0),
                synced_qn_per_tick: None,
            }
        } else {
            Self {
                sample_rate: n,
                synced_qn_per_tick: Some(qn / n),
            }
        }
    }

    fn transport_at(&self, tick: usize) -> TransportInfo {
        match self.synced_qn_per_tick {
            None => TransportInfo::default(),
            Some(step) => TransportInfo {
                position_qn: tick as f64 * step,
                // Beats per tick × ticks per second × 60.
                tempo_bpm: step * self.sample_rate * 60.0,
                playing: true,
            },
        }
    }
}

/// Scale a sampled cycle into 0..1 against its own range.
///
/// A nearly-flat line stays flat rather than being stretched into a wobble it
/// does not have: a vibrato at 2% depth and one at 100% should not draw the
/// same picture, and neither should a wah that is not moving.
fn normalise(out: &mut [f64], flat_at: f64) {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for v in out.iter() {
        if v.is_finite() {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        out.fill(flat_at);
        return;
    }
    // Below this the movement is not worth drawing as movement. The span is
    // in the circuit's own units, so the floor is relative to the level.
    let span = hi - lo;
    let reference = hi.abs().max(1.0e-6);
    if span <= reference * 0.005 {
        out.fill(flat_at.clamp(0.0, 1.0));
        return;
    }
    for v in out.iter_mut() {
        *v = ((*v - lo) / span).clamp(0.0, 1.0);
    }
}

use crate::trem::fts_modulation::TransportInfo;

#[cfg(test)]
mod tests;
