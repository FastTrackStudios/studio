//! Saturn-class modulation system: XLFO (tempo-synced in musical note values),
//! Envelope Generator (MIDI or audio triggered), Envelope Follower, and MIDI
//! sources (Velocity, Pitch, ModWheel, Aftertouch, PitchBend), routed through a
//! 50-slot bipolar matrix to any global, crossover, or per-band parameter.
//!
//! Zero heap allocations on the audio path.

use core::f64::consts::TAU;

use dsp_core::modulation::TransportInfo;
use dsp_core::time::MusicalTime;
use saturation::{
    BandModParam, MAX_BANDS, MAX_CROSSOVERS, MAX_MOD_SLOTS, MAX_MOD_SOURCES, MidiSourceKind, ModSourceKind, ModTarget, XlfoWave,
};

use super::shaper::one_pole_coeff;

/// Incoming MIDI modulation event fed from the host/engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiModEvent {
    NoteOn { note: u8, velocity: f32 },
    NoteOff { note: u8 },
    ModWheel(f32),
    Controller { number: u8, value: f32 },
    Aftertouch(f32),
    PitchBend(f32),
}

/// Configuration for one of the [`MAX_MOD_SOURCES`] modulation sources.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModSourceConfig {
    pub kind: ModSourceKind,
    pub options: SourceOptions,
    /// When `true` (XLFO), rate follows song BPM using [`Self::note_index`]
    /// into [`MusicalTime::ALL`] (never ms).
    pub sync: bool,
    /// Index into `dsp_core::time::MusicalTime::ALL` (`0..21`).
    pub note_index: usize,
    /// Free-running XLFO frequency in Hz (`0.02..40.0`) when `sync == false`.
    pub rate_hz: f64,
    /// Sub-mode selector:
    /// - XLFO: [`XlfoWave`] (`0..7`)
    /// - MIDI: [`MidiSourceKind`] (`0..6`)
    /// - EG: `0` = MIDI trigger, `1..=6` = Band audio trigger (or global when `0` + audio)
    /// - EF: `0` = Global input, `1..=6` = Band 1..6 input
    pub mode: usize,
    /// Attack time (`0..1`) for EG/EF, or phase offset (`0..1`) for XLFO.
    pub attack: f64,
    /// Release time (`0..1`) for EG/EF, or glide smoothing (`0..1`) for XLFO.
    pub release: f64,
}

impl ModSourceConfig {
    #[must_use]
    pub const fn default_for_slot(slot: usize) -> Self {
        let kind = ModSourceKind::default_for_slot(slot);
        let mode = match kind {
            ModSourceKind::Midi => MidiSourceKind::default_for_slot(slot),
            _ => 0,
        };
        Self {
            kind,
            options: SourceOptions::INITIAL,
            sync: true,
            note_index: saturation::DEFAULT_NOTE_INDEX,
            rate_hz: 1.0,
            mode,
            attack: 0.15,
            release: 0.35,
        }
    }
}

/// One routing entry connecting a source to any [`ModTarget`] with bipolar depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModSlotConfig {
    pub source: usize,
    pub target: ModTarget,
    /// Bipolar modulation depth in `-1.0..=1.0`.
    pub depth: f64,
}

impl Default for ModSlotConfig {
    fn default() -> Self {
        Self {
            source: 0,
            target: ModTarget::None,
            depth: 0.0,
        }
    }
}

/// Accumulated per-block/per-step modulation offsets across all destinations.
#[derive(Clone, Copy, Debug)]
pub struct ModOffsets {
    pub controls: [[f64; 11]; MAX_MOD_SOURCES],
    pub axes: [f64; 2 * saturation::multiband::PADS],
    pub color: [[f64; 6]; MAX_BANDS],
    pub input_pan: f64,
    pub output_pan: f64,
    pub rate_octaves: [f64; MAX_MOD_SOURCES],
    pub attack: [f64; MAX_MOD_SOURCES],
    pub release: [f64; MAX_MOD_SOURCES],
    pub depth: [f64; MAX_MOD_SLOTS],
    pub global_mix: f64,
    pub global_input_db: f64,
    pub global_output_db: f64,
    pub crossover_octaves: [f64; MAX_CROSSOVERS],
    pub band_drive: [f64; MAX_BANDS],
    pub band_dynamics: [f64; MAX_BANDS],
    pub band_tone: [f64; MAX_BANDS],
    pub band_feedback: [f64; MAX_BANDS],
    pub band_fb_freq_octaves: [f64; MAX_BANDS],
    pub band_mix: [f64; MAX_BANDS],
    pub band_level_db: [f64; MAX_BANDS],
}

/// Where the modulation stands: what a panel draws moving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModReadings {
    /// Each source's value, -1 to 1.
    pub sources: [f64; MAX_MOD_SOURCES],
    /// How far an LFO is through its cycle, 0 to 1 (0 for the others).
    pub phases: [f64; MAX_MOD_SOURCES],
    /// What an envelope or a follower listens to, linear (0 for the others).
    pub inputs: [f64; MAX_MOD_SOURCES],
    /// What each slot adds to its target, as a share of the target's reach.
    pub slots: [f64; MAX_MOD_SLOTS],
    /// Each pad's two axes, moved by what modulates them, -1 to 1.
    pub axes: [f64; 2 * saturation::multiband::PADS],
}

/// Additional controls shared by the editor and the prepared modulation bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceOptions {
    pub offset: f64,
    pub balance: f64,
    pub slopes: [f64; 3],
    pub period: usize,
    pub steps: [f64; 16],
    pub glide: [f64; 16],
    pub shapes: [u8; 16],
    pub variation: [f64; 16],
    pub length: usize,
    pub random: f64,
    pub trigger: usize,
    pub cc: u8,
    pub curve: usize,
    pub delay_ms: f64,
    pub hold_ms: f64,
    pub decay_ms: f64,
    pub sustain: f64,
    pub threshold_db: f64,
    pub neutral: bool,
    pub transients: bool,
}
impl SourceOptions {
    const INITIAL: Self = Self {
        offset: 0.,
        balance: 0.5,
        slopes: [0.5; 3],
        period: 0,
        steps: saturation::multiband::STEP_DEFAULTS,
        glide: [0.; 16],
        shapes: [0; 16],
        variation: [0.; 16],
        length: 16,
        random: 0.,
        trigger: 0,
        cc: 1,
        curve: 0,
        delay_ms: 0.,
        hold_ms: 0.,
        decay_ms: 120.,
        sustain: 1.,
        threshold_db: -18.,
        neutral: false,
        transients: false,
    };
    pub(super) fn finite(self) -> bool {
        self.steps
            .iter()
            .chain(&self.glide)
            .chain(&self.variation)
            .chain(&self.slopes)
            .chain(&[self.balance, self.offset])
            .chain(&[
                self.random,
                self.delay_ms,
                self.hold_ms,
                self.decay_ms,
                self.sustain,
                self.threshold_db,
            ])
            .all(|x| x.is_finite())
    }
}
impl Default for SourceOptions {
    fn default() -> Self {
        Self::INITIAL
    }
}

fn response(value: f64, curve: usize) -> f64 {
    let x = value.abs().min(1.);
    value.signum()
        * match curve {
            1 => x * x,
            2 => x.sqrt(),
            3 => x * x * (3. - 2. * x),
            4 => 1. - x,
            5 => f64::from(x >= 0.5),
            _ => x,
        }
}

/// Runtime state for a single modulation source.
#[derive(Clone, Debug)]
struct SourceState {
    phase: f64,
    last_beat: Option<f64>,
    last_step_bucket: u64,
    rng_state: u64,
    sh_value: f64,
    smoothed: f64,
    timer: f64,
    origin: f64,
    slow: f64,
    eg_stage: EgStage,
    eg_value: f64,
    eg_gate: bool,
    eg_velocity: f64,
    audio_trig_armed: bool,
    ef_env: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EgStage {
    Idle,
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    DecayRelease,
}

impl SourceState {
    fn new(seed: u64) -> Self {
        Self {
            phase: 0.0,
            last_beat: None,
            last_step_bucket: u64::MAX,
            rng_state: seed.max(1) ^ 0x9E37_79B9_7F4A_7C15,
            sh_value: 0.0,
            smoothed: 0.0,
            timer: 0.,
            origin: 0.,
            slow: 0.,
            eg_stage: EgStage::Idle,
            eg_value: 0.0,
            eg_gate: false,
            eg_velocity: 1.0,
            audio_trig_armed: true,
            ef_env: 0.0,
        }
    }

    fn sequence(&mut self, phase: f64, o: &SourceOptions) -> f64 {
        let length = o.length.clamp(1, 16);
        let position = phase * length as f64;
        let i = (position as usize).min(length - 1);
        if self.last_step_bucket != i as u64 {
            self.last_step_bucket = i as u64;
            self.sh_value = self.next_rand_bipolar();
        }
        let current = (o.steps[i] + (o.random + o.variation[i]) * self.sh_value).clamp(-1., 1.);
        step_value(current, o.steps[(i + 1) % length], position - i as f64, o.glide[i], o.shapes[i])
    }

    fn start(&mut self, delay_ms: f64) {
        self.timer = delay_ms.clamp(0., 2000.);
        self.eg_stage = EgStage::Delay;
    }

    fn envelope(&mut self, cfg: ModSourceConfig, rate: f64) -> f64 {
        let o = cfg.options;
        let peak = self.eg_velocity.clamp(0.05, 1.);
        let sustain = peak * o.sustain.clamp(0., 1.);
        self.timer -= 1000. / rate;
        match self.eg_stage {
            EgStage::Idle => self.eg_value = 0.,
            EgStage::Delay => {
                if self.timer <= 0. {
                    self.eg_stage = EgStage::Attack;
                }
            }
            EgStage::Attack => {
                let attack = 0.5 * libm::pow(1000., cfg.attack) * slope_time(o.slopes[0], self.eg_value / peak);
                self.eg_value += (peak * 1.05 - self.eg_value) * one_pole_coeff(attack, rate);
                if self.eg_value >= peak {
                    self.eg_value = peak;
                    self.timer = o.hold_ms;
                    self.eg_stage = EgStage::Hold;
                }
            }
            EgStage::Hold => {
                if self.timer <= 0. {
                    self.eg_stage = if self.eg_gate { EgStage::Decay } else { EgStage::DecayRelease };
                }
            }
            EgStage::Decay => {
                self.eg_value +=
                    (sustain - self.eg_value) * one_pole_coeff(o.decay_ms.max(0.01) * slope_time(o.slopes[1], self.eg_value / peak), rate);
                if (self.eg_value - sustain).abs() < 1e-4 {
                    self.eg_stage = EgStage::Sustain;
                }
            }
            EgStage::Sustain => self.eg_value = sustain,
            EgStage::DecayRelease => {
                self.eg_value *= 1.
                    - one_pole_coeff(
                        5. * libm::pow(400., cfg.release) * slope_time(o.slopes[2], self.eg_value / peak),
                        rate,
                    );
                if self.eg_value < 1e-4 {
                    self.eg_value = 0.;
                    self.eg_stage = EgStage::Idle;
                }
            }
        }
        if o.neutral { self.eg_value - sustain } else { self.eg_value }
    }

    fn next_rand_bipolar(&mut self) -> f64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        // Map top 53 bits to [-1, 1].
        let unit = ((x >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64));
        unit * 2.0 - 1.0
    }
}

/// Real-time MIDI modulation controller state.
#[derive(Clone, Copy, Debug)]
struct MidiState {
    velocity: f64,
    pitch: f64,
    mod_wheel: f64,
    aftertouch: f64,
    pitch_bend: f64,
    active_notes: u16,
    velocity_s: f64,
    pitch_s: f64,
    mod_wheel_s: f64,
    aftertouch_s: f64,
    pitch_bend_s: f64,
}

impl Default for MidiState {
    fn default() -> Self {
        Self {
            velocity: 0.0,
            pitch: 0.0,
            mod_wheel: 0.0,
            aftertouch: 0.0,
            pitch_bend: 0.0,
            active_notes: 0,
            velocity_s: 0.0,
            pitch_s: 0.0,
            mod_wheel_s: 0.0,
            aftertouch_s: 0.0,
            pitch_bend_s: 0.0,
        }
    }
}

/// Real-time modulation engine driving all 8 sources and 50 matrix slots.
#[derive(Clone, Debug)]
pub struct ModulationEngine {
    sample_rate: f64,
    pub(super) pads: [f64; 2 * saturation::multiband::PADS],
    sources_cfg: [ModSourceConfig; MAX_MOD_SOURCES],
    slots_cfg: [ModSlotConfig; MAX_MOD_SLOTS],
    states: [SourceState; MAX_MOD_SOURCES],
    values: [f64; MAX_MOD_SOURCES],
    /// What each envelope or follower last listened to.
    heard: [f64; MAX_MOD_SOURCES],
    previous: ModOffsets,
    key: f64,
    controllers: [f64; 128],
    midi: MidiState,
    transport: TransportInfo,
}

impl ModulationEngine {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            pads: [0.; 2 * saturation::multiband::PADS],
            sources_cfg: core::array::from_fn(ModSourceConfig::default_for_slot),
            slots_cfg: [ModSlotConfig::default(); MAX_MOD_SLOTS],
            states: core::array::from_fn(|i| SourceState::new((i + 1) as u64)),
            values: [0.0; MAX_MOD_SOURCES],
            heard: [0.0; MAX_MOD_SOURCES],
            previous: ModOffsets::default(),
            key: 0.,
            controllers: [0.; 128],
            midi: MidiState::default(),
            transport: TransportInfo {
                position_qn: 0.0,
                tempo_bpm: 120.0,
                playing: false,
            },
        }
    }

    pub fn configure(&mut self, sources: &[ModSourceConfig; MAX_MOD_SOURCES], slots: &[ModSlotConfig; MAX_MOD_SLOTS]) {
        self.sources_cfg = *sources;
        self.slots_cfg = *slots;
    }

    pub(super) fn detect_key(&mut self, sample: f64) {
        self.key = self.key.max(sample.abs());
    }

    pub fn set_transport(&mut self, transport: TransportInfo) {
        self.transport = transport;
    }

    /// Feed a MIDI event into MIDI sources and MIDI-triggered Envelope Generators.
    pub fn push_midi(&mut self, event: MidiModEvent) {
        match event {
            MidiModEvent::NoteOn { note, velocity } => {
                let vel = f64::from(velocity.clamp(0.0, 1.0));
                if vel <= 0.0 {
                    self.handle_note_off();
                    return;
                }
                self.midi.active_notes = self.midi.active_notes.saturating_add(1);
                self.midi.velocity = vel;
                // Center at Middle C (MIDI 60), ±24 semitones -> ±1.0.
                self.midi.pitch = ((f64::from(note) - 60.0) / 24.0).clamp(-1.0, 1.0);
                for (i, (cfg, st)) in self.sources_cfg.iter().zip(&mut self.states).enumerate() {
                    if cfg.kind == ModSourceKind::EnvelopeGenerator && cfg.mode == 0 {
                        st.eg_gate = true;
                        st.eg_velocity = vel;
                        st.start(cfg.options.delay_ms + 2000. * self.previous.controls[i][0]);
                    } else if cfg.kind == ModSourceKind::Xlfo
                        && (cfg.options.trigger == 1 || (cfg.options.trigger == 2 && self.midi.active_notes == 1))
                    {
                        st.phase = 0.;
                        st.origin = self.transport.position_qn;
                        st.last_beat = None;
                        st.last_step_bucket = u64::MAX;
                    }
                }
            }
            MidiModEvent::NoteOff { .. } => {
                self.handle_note_off();
            }
            // All sound off, all notes off and the modes that say so too.
            MidiModEvent::Controller { number: 120 | 123.., .. } => {
                if self.midi.active_notes > 0 {
                    self.midi.active_notes = 1;
                    self.handle_note_off();
                }
            }
            MidiModEvent::Controller { number, value } => {
                if let Some(v) = self.controllers.get_mut(number as usize) {
                    *v = f64::from(value.clamp(0., 1.));
                }
                if number == 1 {
                    self.midi.mod_wheel = self.controllers[1];
                }
            }
            MidiModEvent::ModWheel(v) => {
                self.controllers[1] = f64::from(v.clamp(0., 1.));
                self.midi.mod_wheel = f64::from(v.clamp(0.0, 1.0));
            }
            MidiModEvent::Aftertouch(v) => {
                self.midi.aftertouch = f64::from(v.clamp(0.0, 1.0));
            }
            MidiModEvent::PitchBend(v) => {
                self.midi.pitch_bend = f64::from(v.clamp(-1.0, 1.0));
            }
        }
    }

    fn handle_note_off(&mut self) {
        self.midi.active_notes = self.midi.active_notes.saturating_sub(1);
        if self.midi.active_notes == 0 {
            for (cfg, st) in self.sources_cfg.iter().zip(&mut self.states) {
                if cfg.kind == ModSourceKind::EnvelopeGenerator && cfg.mode == 0 {
                    st.eg_gate = false;
                    if st.eg_stage != EgStage::Idle {
                        st.eg_stage = EgStage::DecayRelease;
                    }
                }
            }
        }
    }

    pub fn reset(&mut self) {
        for (i, st) in self.states.iter_mut().enumerate() {
            *st = SourceState::new((i + 1) as u64);
        }
        self.values = [0.0; MAX_MOD_SOURCES];
        self.heard = [0.0; MAX_MOD_SOURCES];
        self.previous = ModOffsets::default();
        self.key = 0.;
        self.controllers.fill(0.);
        self.midi = MidiState::default();
    }

    /// Current live output values (`-1..1` or `0..1`) for each of the 8 sources (for UI meters).
    #[must_use]
    pub const fn source_values(&self) -> [f64; MAX_MOD_SOURCES] {
        self.values
    }

    /// A slot's source now: one of the eight, then the pads' axes.
    fn source_value(&self, source: usize) -> f64 {
        if source < MAX_MOD_SOURCES {
            self.values[source]
        } else {
            self.axis(source - MAX_MOD_SOURCES)
        }
    }

    fn axis(&self, axis: usize) -> f64 {
        self.pads
            .get(axis)
            .map_or(0., |base| (base + self.previous.axes[axis]).clamp(-1., 1.))
    }

    /// Where everything stands, for a panel. Real-time safe.
    #[must_use]
    pub fn readings(&self) -> ModReadings {
        let kind = |i: usize| self.sources_cfg[i].kind;
        ModReadings {
            sources: self.values,
            phases: core::array::from_fn(|i| if kind(i) == ModSourceKind::Xlfo { self.states[i].phase } else { 0. }),
            inputs: core::array::from_fn(|i| match kind(i) {
                ModSourceKind::EnvelopeGenerator if self.sources_cfg[i].mode == 0 => 0.,
                ModSourceKind::EnvelopeGenerator | ModSourceKind::EnvelopeFollower => self.heard[i],
                ModSourceKind::Xlfo | ModSourceKind::Midi => 0.,
            }),
            slots: core::array::from_fn(|i| {
                let slot = &self.slots_cfg[i];
                if slot.target == ModTarget::None {
                    return 0.;
                }
                self.source_value(slot.source) * (slot.depth + self.previous.depth[i]).clamp(-1., 1.)
            }),
            axes: core::array::from_fn(|i| self.axis(i)),
        }
    }

    /// Advance all modulation sources by `frames` samples (typically 1..16) and
    /// return the summed routing matrix [`ModOffsets`].
    pub fn advance(&mut self, frames: usize, global_peak: f64, band_peaks: &[f64; MAX_BANDS]) -> ModOffsets {
        let dt_samples = (frames.max(1)) as f64;
        let ctrl_sr = self.sample_rate / dt_samples;

        // Smooth MIDI controllers (~5 ms) so 7-bit CC never zipper-noises.
        let midi_c = one_pole_coeff(5.0, ctrl_sr);
        self.midi.velocity_s += (self.midi.velocity - self.midi.velocity_s) * midi_c;
        self.midi.pitch_s += (self.midi.pitch - self.midi.pitch_s) * midi_c;
        self.midi.mod_wheel_s += (self.midi.mod_wheel - self.midi.mod_wheel_s) * midi_c;
        self.midi.aftertouch_s += (self.midi.aftertouch - self.midi.aftertouch_s) * midi_c;
        self.midi.pitch_bend_s += (self.midi.pitch_bend - self.midi.pitch_bend_s) * midi_c;

        // Advance transport beat position within the block.
        let bpm = if self.transport.tempo_bpm > 1.0 {
            self.transport.tempo_bpm
        } else {
            120.0
        };
        let beats_step = bpm * dt_samples / (60.0 * self.sample_rate);

        for i in 0..MAX_MOD_SOURCES {
            // Delay feedback by one control tick, independent of route order.
            let mut cfg = self.sources_cfg[i];
            let [
                delay,
                hold,
                decay,
                sustain,
                threshold,
                random,
                offset,
                balance,
                attack,
                decay_shape,
                release,
            ] = self.previous.controls[i];
            let o = &mut cfg.options;
            o.delay_ms = (o.delay_ms + 2000. * delay).clamp(0., 2000.);
            o.hold_ms = (o.hold_ms + 2000. * hold).clamp(0., 2000.);
            o.decay_ms = (o.decay_ms + 2000. * decay).clamp(0., 2000.);
            o.sustain = (o.sustain + sustain).clamp(0., 1.);
            o.threshold_db = (o.threshold_db + 72. * threshold).clamp(-72., 0.);
            o.offset = (o.offset + offset).clamp(-1., 1.);
            o.balance = (o.balance + balance).clamp(0.001, 0.999);
            for (s, delta) in o.slopes.iter_mut().zip([attack, decay_shape, release]) {
                *s = (*s + delta).clamp(0., 1.);
            }
            o.random = (o.random + random).clamp(0., 1.);
            cfg.attack = (cfg.attack + self.previous.attack[i]).clamp(0.0, 1.0);
            cfg.release = (cfg.release + self.previous.release[i]).clamp(0.0, 1.0);
            let ratio = (cfg.options.offset + self.previous.rate_octaves[i]).clamp(-8., 8.).exp2();
            cfg.rate_hz *= ratio;
            let st = &mut self.states[i];
            let val = match cfg.kind {
                ModSourceKind::Xlfo => {
                    let phase = if cfg.sync {
                        let note = MusicalTime::ALL[cfg.note_index.min(MusicalTime::COUNT - 1)];
                        let cycle_qn = note.quarter_notes().max(1e-4) * (1usize << cfg.options.period.min(4)) as f64 / ratio;
                        if self.transport.playing {
                            let start = if cfg.options.trigger == 0 { 0. } else { st.origin };
                            // Integrate a moving rate from the previous beat. Multiplying
                            // absolute song time by a modulated ratio causes phase jumps.
                            let beat = self.transport.position_qn;
                            let elapsed = st.last_beat.replace(beat).map(|prev| beat - prev);
                            let next = match elapsed {
                                Some(delta) if (0. ..=beats_step * 2. + 1e-8).contains(&delta) => st.phase + delta / cycle_qn,
                                _ => (beat - start) / cycle_qn,
                            };
                            st.phase = next - next.floor();
                            let raw = st.phase + cfg.attack;
                            raw - libm::floor(raw)
                        } else {
                            st.last_beat = None;
                            st.phase += beats_step / cycle_qn;
                            st.phase -= libm::floor(st.phase);
                            let raw = st.phase + cfg.attack;
                            raw - libm::floor(raw)
                        }
                    } else {
                        st.last_beat = None;
                        let hz = cfg.rate_hz.clamp(0.02, 40.0);
                        st.phase += hz * dt_samples / self.sample_rate;
                        st.phase -= libm::floor(st.phase);
                        let raw = st.phase + cfg.attack;
                        raw - libm::floor(raw)
                    };

                    let pivot = cfg.options.balance;
                    let phase = if phase < pivot {
                        0.5 * phase / pivot
                    } else {
                        0.5 + 0.5 * (phase - pivot) / (1. - pivot)
                    };
                    let wave = XlfoWave::from_index(cfg.mode);
                    let raw_out = match wave {
                        XlfoWave::Sine => libm::sin(phase * TAU),
                        XlfoWave::Triangle => {
                            if phase < 0.25 {
                                phase * 4.0
                            } else if phase < 0.75 {
                                2.0 - phase * 4.0
                            } else {
                                phase * 4.0 - 4.0
                            }
                        }
                        XlfoWave::SawUp => phase * 2.0 - 1.0,
                        XlfoWave::SawDown => 1.0 - phase * 2.0,
                        XlfoWave::Square => {
                            if phase < 0.5 {
                                1.0
                            } else {
                                -1.0
                            }
                        }
                        XlfoWave::SampleHold => {
                            let bucket = libm::floor(phase * 4.0) as u64;
                            if bucket != st.last_step_bucket {
                                st.last_step_bucket = bucket;
                                st.sh_value = st.next_rand_bipolar();
                            }
                            st.sh_value
                        }
                        XlfoWave::Step16 => st.sequence(phase, &cfg.options),
                    };

                    // Release acts as XLFO glide / slew smoothness (0..1 -> 0.2..80 ms).
                    let glide_ms = 0.2 + cfg.release.clamp(0.0, 1.0) * cfg.release.clamp(0.0, 1.0) * 80.0;
                    let c = one_pole_coeff(glide_ms, ctrl_sr);
                    st.smoothed += (raw_out - st.smoothed) * c;
                    st.smoothed
                }
                ModSourceKind::EnvelopeGenerator => {
                    if cfg.mode != 0 {
                        let sig = detector(cfg.mode, global_peak, self.key, band_peaks);
                        self.heard[i] = sig;
                        let threshold = libm::pow(10., cfg.options.threshold_db.clamp(-96., 0.) / 20.);
                        if st.audio_trig_armed && sig > threshold {
                            st.audio_trig_armed = false;
                            st.eg_velocity = (sig * 1.4).clamp(0.25, 1.);
                            st.eg_gate = true;
                            st.start(cfg.options.delay_ms);
                        } else if !st.audio_trig_armed && sig < threshold * 0.4 {
                            st.audio_trig_armed = true;
                            st.eg_gate = false;
                            if matches!(st.eg_stage, EgStage::Decay | EgStage::Sustain) {
                                st.eg_stage = EgStage::DecayRelease;
                            }
                        }
                    }
                    st.envelope(cfg, ctrl_sr)
                }
                ModSourceKind::EnvelopeFollower => {
                    let sig = detector(cfg.mode, global_peak, self.key, band_peaks);
                    self.heard[i] = sig;
                    let att_ms = 0.5 * libm::pow(500.0, cfg.attack.clamp(0.0, 1.0));
                    let rel_ms = 5.0 * libm::pow(300.0, cfg.release.clamp(0.0, 1.0));
                    let c = if sig > st.ef_env {
                        one_pole_coeff(att_ms, ctrl_sr)
                    } else {
                        one_pole_coeff(rel_ms, ctrl_sr)
                    };
                    st.ef_env += (sig.clamp(0.0, 1.5) - st.ef_env) * c;
                    st.slow += (st.ef_env - st.slow) * one_pole_coeff(60., ctrl_sr);
                    if cfg.options.transients {
                        ((st.ef_env - st.slow) * 3.).clamp(0., 1.)
                    } else {
                        st.ef_env.clamp(0., 1.)
                    }
                }
                ModSourceKind::Midi => match MidiSourceKind::from_index(cfg.mode) {
                    MidiSourceKind::Velocity => self.midi.velocity_s,
                    MidiSourceKind::Pitch => self.midi.pitch_s,
                    MidiSourceKind::ModWheel => self.midi.mod_wheel_s,
                    MidiSourceKind::Aftertouch => self.midi.aftertouch_s,
                    MidiSourceKind::PitchBend => self.midi.pitch_bend_s,
                    MidiSourceKind::Controller => {
                        st.smoothed += (self.controllers[cfg.options.cc.min(127) as usize] - st.smoothed) * midi_c;
                        st.smoothed
                    }
                },
            };
            self.values[i] = if cfg.kind == ModSourceKind::Midi {
                response(val, cfg.options.curve)
            } else {
                val
            };
        }

        if self.transport.playing {
            self.transport.position_qn += beats_step;
        }

        self.key *= 0.5;
        // Evaluate 50-slot routing matrix.
        let mut offsets = ModOffsets::default();
        for (index, slot) in self.slots_cfg.iter().enumerate() {
            let depth = (slot.depth + self.previous.depth[index]).clamp(-1.0, 1.0);
            if slot.target == ModTarget::None || depth.abs() < 1e-6 {
                continue;
            }
            let src_val = self.source_value(slot.source);
            let delta = src_val * depth;
            match slot.target {
                ModTarget::None => {}
                ModTarget::SourceRate(i) if i < MAX_MOD_SOURCES => offsets.rate_octaves[i] += delta * 4.0,
                ModTarget::SourceAttack(i) if i < MAX_MOD_SOURCES => offsets.attack[i] += delta,
                ModTarget::SourceRelease(i) if i < MAX_MOD_SOURCES => offsets.release[i] += delta,
                ModTarget::RouteDepth(i) if i < MAX_MOD_SLOTS => offsets.depth[i] += delta,
                ModTarget::SourceControl { source, control } if source < MAX_MOD_SOURCES && control < 11 => {
                    offsets.controls[source][control] += delta
                }
                ModTarget::PadAxis(i) if i < offsets.axes.len() => offsets.axes[i] += delta,
                ModTarget::InputPan => offsets.input_pan += delta,
                ModTarget::OutputPan => offsets.output_pan += delta,
                ModTarget::Color { band, control } if band < MAX_BANDS && control < 6 => offsets.color[band][control] += delta,
                ModTarget::GlobalMix => offsets.global_mix += delta,
                ModTarget::GlobalInput => offsets.global_input_db += delta * 24.0,
                ModTarget::GlobalOutput => offsets.global_output_db += delta * 24.0,
                ModTarget::CrossoverFreq(c) if c < MAX_CROSSOVERS => {
                    offsets.crossover_octaves[c] += delta * 2.0;
                }
                ModTarget::Band { band, param } if band < MAX_BANDS => match param {
                    BandModParam::Drive => offsets.band_drive[band] += delta,
                    BandModParam::Dynamics => offsets.band_dynamics[band] += delta,
                    BandModParam::Tone => offsets.band_tone[band] += delta,
                    BandModParam::Feedback => offsets.band_feedback[band] += delta,
                    BandModParam::FeedbackFreq => offsets.band_fb_freq_octaves[band] += delta * 2.0,
                    BandModParam::Mix => offsets.band_mix[band] += delta,
                    BandModParam::Level => offsets.band_level_db[band] += delta * 24.0,
                },
                _ => {}
            }
        }
        self.previous = offsets;
        offsets
    }
}

impl Default for ModOffsets {
    fn default() -> Self {
        Self {
            controls: [[0.; 11]; MAX_MOD_SOURCES],
            axes: [0.; 2 * saturation::multiband::PADS],
            color: [[0.; 6]; MAX_BANDS],
            input_pan: 0.,
            output_pan: 0.,
            rate_octaves: [0.; MAX_MOD_SOURCES],
            attack: [0.; MAX_MOD_SOURCES],
            release: [0.; MAX_MOD_SOURCES],
            depth: [0.; MAX_MOD_SLOTS],
            global_mix: 0.,
            global_input_db: 0.,
            global_output_db: 0.,
            crossover_octaves: [0.; MAX_CROSSOVERS],
            band_drive: [0.; MAX_BANDS],
            band_dynamics: [0.; MAX_BANDS],
            band_tone: [0.; MAX_BANDS],
            band_feedback: [0.; MAX_BANDS],
            band_fb_freq_octaves: [0.; MAX_BANDS],
            band_mix: [0.; MAX_BANDS],
            band_level_db: [0.; MAX_BANDS],
        }
    }
}

fn slope_time(slope: f64, level: f64) -> f64 {
    ((slope - 0.5) * 6. * (2. * level.clamp(0., 1.) - 1.)).exp2()
}

fn detector(mode: usize, input: f64, key: f64, bands: &[f64; MAX_BANDS]) -> f64 {
    match mode {
        1..=MAX_BANDS => bands[mode - 1],
        8 => key,
        _ => input,
    }
}

/// Base shape shared by playback and the XLFO editor. Randomness is added
/// to the current step by the running oscillator, before interpolation.
pub fn step_value(current: f64, next: f64, position: f64, glide: f64, shape: u8) -> f64 {
    let glide = glide.clamp(0., 1.);
    if glide == 0. {
        return current;
    }
    let t = ((position - 1. + glide) / glide).clamp(0., 1.);
    let weight = match shape {
        1 => t * t,
        2 => t.sqrt(),
        3 => 0.5 - 0.5 * libm::cos(t * TAU * 0.5),
        _ => t,
    };
    current + (next - current) * weight
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_shape_and_rate_modulation_are_continuous_late_in_a_song() {
        let mut engine = ModulationEngine::new(48000.);
        let mut sources = core::array::from_fn(ModSourceConfig::default_for_slot);
        sources[0].sync = true;
        sources[0].note_index = 6;
        sources[0].options.period = 1;
        sources[0].options.balance = 0.25;
        engine.configure(&sources, &[ModSlotConfig::default(); MAX_MOD_SLOTS]);
        engine.set_transport(TransportInfo {
            tempo_bpm: 120.,
            position_qn: 501.5,
            playing: true,
        });
        engine.advance(48, 0., &[0.; MAX_BANDS]);
        assert_eq!(engine.states[0].phase, 0.75);
        engine.previous.controls[0][6] = 1.;
        engine.advance(48, 0., &[0.; MAX_BANDS]);
        assert!((engine.states[0].phase - 0.752).abs() < 1e-8);
        assert!(slope_time(0.8, 0.75) > slope_time(0.2, 0.75));
        assert_eq!(step_value(-1., 1., 0.75, 0.5, 1), -0.5);
    }
}
