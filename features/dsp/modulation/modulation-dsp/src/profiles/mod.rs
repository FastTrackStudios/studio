//! How a modulation profile reaches the DSP: the panel's [`Controls`], the
//! one [`apply`] that points the three chains at a profile, and the
//! [`shape`] a face draws from the engines themselves.
//!
//! What a profile *is* — its circuit, its voicing, its knobs, the rail it
//! sits on — is data, and lives in the `modulation` contract
//! (`modulation::profiles`), moved there from here so a face needs no DSP.
//!
//! Pure arithmetic over the chains — no GUI, no framework deps.

use modulation::profiles::{ANALOG_STYLES, Character, Circuit, Knob, Profile, WAH_SHAPES};
use modulation::{AnalogStyle, TremMode, WahSource};

use crate::chorus::chain::ChorusChain;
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

/// Point the engines at a profile.
///
/// This is the only place that knows how a knob reaches the DSP. The plugin
/// calls it every block; the editor calls it to draw the modulation shape,
/// which is why the picture on the panel is the movement the audio thread
/// will actually apply rather than a drawing of one.
///
/// Only the profile's own chain is touched — the other two keep whatever they
/// had, so switching back to a family finds it as you left it.
///
/// Allocation-free once the profile's chorus engine is in the chain:
/// [`ChorusChain::set_engine`] builds one the first time it is picked
/// (`modulation-engine` builds it on the control side and installs it
/// first, [`ChorusChain::install_engine`]). Everything else here is plain
/// field writes.
pub fn apply(profile: &Profile, controls: &Controls, chorus: &mut ChorusChain, trem: &mut TremChain, wah: &mut WahChain) {
    let v = profile.voicing;
    let rate = f64::from(rate_hz_from(controls.rate));
    let depth = f64::from(controls.depth.clamp(0.0, 1.0));
    // A wet-only circuit ignores the mix knob rather than pretending: see
    // `Voicing::wet_only`.
    let mix = if v.wet_only { 1.0 } else { f64::from(controls.mix.clamp(0.0, 1.0)) };

    match v.circuit {
        Circuit::Delay { engine, effect } => {
            chorus.set_engine(engine);
            chorus.effect_type = effect;
            chorus.rate_hz = rate;
            chorus.depth = depth;
            chorus.mix = mix;
            // Defaults for anything this profile does not wire, so switching
            // profiles never inherits the last one's feedback.
            chorus.feedback = 0.0;
            chorus.color = 0.5;
            chorus.width = 0.5;
            chorus.num_voices = 2;
        }
        Circuit::Tremolo { mode } => {
            trem.set_mode(mode);
            trem.set_depth(depth);
            trem.mix = mix;
            set_clock(&mut trem.modulator.trigger, rate, controls.clock);
            // Stereo voicing is a 90° offset; the chain only reads its stereo
            // path when `stereo_phase` is nonzero.
            let (phase, offset) = if mode == TremMode::Stereo { (90.0, 0.25) } else { (0.0, 0.0) };
            trem.stereo_phase = phase;
            trem.modulator.stereo_offset = offset;
            trem.groove = 0.0;
            trem.feel = 0.0;
            trem.accent = 0.0;
            trem.analog_l.style = AnalogStyle::Clean;
            trem.analog_r.style = AnalogStyle::Clean;
        }
        Circuit::Wah { source, filter } => {
            wah.source = source;
            wah.env_amount = depth;
            wah.mix = mix;
            set_clock(&mut wah.modulator.trigger, rate, controls.clock);
            wah.filter_l.mode = filter;
            wah.filter_r.mode = filter;
            wah.base_position = 0.3;
            wah.sensitivity = 0.5;
            wah.pattern_amount = if source == WahSource::Envelope { 0.0 } else { 0.5 };
            wah.filter_l.q = 6.0;
            wah.filter_r.q = 6.0;
            wah.filter_l.stages = 2;
            wah.filter_r.stages = 2;
        }
    }

    for (knob, value) in v.knobs.iter().zip(controls.knobs.iter()) {
        apply_knob(*knob, *value, chorus, trem, wah);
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

fn apply_knob(knob: Knob, value: f32, chorus: &mut ChorusChain, trem: &mut TremChain, wah: &mut WahChain) {
    let v = value.clamp(0.0, 1.0);
    match knob.role {
        Character::None => {}
        Character::Voices => {
            chorus.num_voices = trim(v, knob.at_noon, 1.0, 4.0).round().clamp(1.0, 4.0) as usize;
        }
        Character::Colour => chorus.color = f64::from(trim(v, knob.at_noon, 0.0, 1.0)),
        Character::Feedback => chorus.feedback = f64::from(trim(v, knob.at_noon, 0.0, 0.95)),
        Character::Width => chorus.width = f64::from(trim(v, knob.at_noon, 0.0, 1.0)),
        Character::Groove => trem.groove = f64::from(trim(v, knob.at_noon, -1.0, 1.0)),
        Character::Feel => trem.feel = f64::from(trim(v, knob.at_noon, -1.0, 1.0)),
        Character::Accent => trem.accent = f64::from(trim(v, knob.at_noon, -1.0, 1.0)),
        Character::Analog => {
            let style = ANALOG_STYLES[pick(v, knob.at_noon, ANALOG_STYLES.len())];
            trem.analog_l.style = style;
            trem.analog_r.style = style;
        }
        Character::Crossover => {
            let hz = f64::from(trim_ratio(v, knob.at_noon, 1.5, 100.0, 4_000.0));
            trem.tremolo_l.crossover_freq = hz;
            trem.tremolo_r.crossover_freq = hz;
        }
        Character::Position => wah.base_position = f64::from(trim(v, knob.at_noon, 0.0, 1.0)),
        Character::Resonance => {
            let q = f64::from(trim_ratio(v, knob.at_noon, 1.2, 1.0, 20.0));
            wah.filter_l.q = q;
            wah.filter_r.q = q;
        }
        Character::Sensitivity => wah.sensitivity = f64::from(trim(v, knob.at_noon, 0.0, 1.0)),
        Character::Stages => {
            let n = trim(v, knob.at_noon, 1.0, 4.0).round().clamp(1.0, 4.0) as usize;
            wah.filter_l.stages = n;
            wah.filter_r.stages = n;
        }
        Character::Pattern => wah.pattern_amount = f64::from(trim(v, knob.at_noon, 0.0, 1.0)),
        Character::Shape => {
            let shape = WAH_SHAPES[pick(v, knob.at_noon, WAH_SHAPES.len())];
            wah.filter_l.mode = shape;
            wah.filter_r.mode = shape;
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
    apply(profile, controls, &mut chorus, &mut trem, &mut wah);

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
