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
    Aftertouch(f32),
    PitchBend(f32),
}

/// Configuration for one of the [`MAX_MOD_SOURCES`] modulation sources.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModSourceConfig {
    pub kind: ModSourceKind,
    /// When `true` (XLFO), rate follows song BPM using [`Self::note_index`]
    /// into [`MusicalTime::ALL`] (never ms).
    pub sync: bool,
    /// Index into `dsp_core::time::MusicalTime::ALL` (`0..21`).
    pub note_index: usize,
    /// Free-running XLFO frequency in Hz (`0.02..40.0`) when `sync == false`.
    pub rate_hz: f64,
    /// Sub-mode selector:
    /// - XLFO: [`XlfoWave`] (`0..7`)
    /// - MIDI: [`MidiSourceKind`] (`0..5`)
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

/// 16-step musical accent sequence for [`XlfoWave::Step16`].
const STEP16_PATTERN: [f64; 16] = [
    1.0, -0.4, 0.2, -0.6, 0.8, -0.2, 0.5, -0.8, 0.9, -0.3, 0.4, -0.5, 0.7, 0.1, -0.7, 0.3,
];

/// Runtime state for a single modulation source.
#[derive(Clone, Debug)]
struct SourceState {
    phase: f64,
    last_step_bucket: u64,
    rng_state: u64,
    sh_value: f64,
    smoothed: f64,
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
    Attack,
    DecayRelease,
}

impl SourceState {
    fn new(seed: u64) -> Self {
        Self {
            phase: 0.0,
            last_step_bucket: u64::MAX,
            rng_state: seed.max(1) ^ 0x9E37_79B9_7F4A_7C15,
            sh_value: 0.0,
            smoothed: 0.0,
            eg_stage: EgStage::Idle,
            eg_value: 0.0,
            eg_gate: false,
            eg_velocity: 1.0,
            audio_trig_armed: true,
            ef_env: 0.0,
        }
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
    sources_cfg: [ModSourceConfig; MAX_MOD_SOURCES],
    slots_cfg: [ModSlotConfig; MAX_MOD_SLOTS],
    states: [SourceState; MAX_MOD_SOURCES],
    values: [f64; MAX_MOD_SOURCES],
    previous: ModOffsets,
    midi: MidiState,
    transport: TransportInfo,
}

impl ModulationEngine {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            sources_cfg: core::array::from_fn(ModSourceConfig::default_for_slot),
            slots_cfg: [ModSlotConfig::default(); MAX_MOD_SLOTS],
            states: core::array::from_fn(|i| SourceState::new((i + 1) as u64)),
            values: [0.0; MAX_MOD_SOURCES],
            previous: ModOffsets::default(),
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
                for (cfg, st) in self.sources_cfg.iter().zip(&mut self.states) {
                    if cfg.kind == ModSourceKind::EnvelopeGenerator && cfg.mode == 0 {
                        st.eg_gate = true;
                        st.eg_velocity = vel;
                        st.eg_stage = EgStage::Attack;
                    }
                }
            }
            MidiModEvent::NoteOff { .. } => {
                self.handle_note_off();
            }
            MidiModEvent::ModWheel(v) => {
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
        self.previous = ModOffsets::default();
        self.midi = MidiState::default();
    }

    /// Current live output values (`-1..1` or `0..1`) for each of the 8 sources (for UI meters).
    #[must_use]
    pub const fn source_values(&self) -> [f64; MAX_MOD_SOURCES] {
        self.values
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
            cfg.attack = (cfg.attack + self.previous.attack[i]).clamp(0.0, 1.0);
            cfg.release = (cfg.release + self.previous.release[i]).clamp(0.0, 1.0);
            cfg.rate_hz *= self.previous.rate_octaves[i].clamp(-8.0, 8.0).exp2();
            let st = &mut self.states[i];
            let val = match cfg.kind {
                ModSourceKind::Xlfo => {
                    let phase = if cfg.sync {
                        let note = MusicalTime::ALL[cfg.note_index.min(MusicalTime::COUNT - 1)];
                        let cycle_qn = note.quarter_notes().max(1e-4);
                        if self.transport.playing {
                            let raw = self.transport.position_qn / cycle_qn + cfg.attack;
                            raw - libm::floor(raw)
                        } else {
                            st.phase += beats_step / cycle_qn;
                            st.phase -= libm::floor(st.phase);
                            let raw = st.phase + cfg.attack;
                            raw - libm::floor(raw)
                        }
                    } else {
                        let hz = cfg.rate_hz.clamp(0.02, 40.0);
                        st.phase += hz * dt_samples / self.sample_rate;
                        st.phase -= libm::floor(st.phase);
                        let raw = st.phase + cfg.attack;
                        raw - libm::floor(raw)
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
                        XlfoWave::Step16 => {
                            let idx = ((phase * 16.0) as usize).min(15);
                            STEP16_PATTERN[idx]
                        }
                    };

                    // Release acts as XLFO glide / slew smoothness (0..1 -> 0.2..80 ms).
                    let glide_ms = 0.2 + cfg.release.clamp(0.0, 1.0) * cfg.release.clamp(0.0, 1.0) * 80.0;
                    let c = one_pole_coeff(glide_ms, ctrl_sr);
                    st.smoothed += (raw_out - st.smoothed) * c;
                    st.smoothed
                }
                ModSourceKind::EnvelopeGenerator => {
                    // Audio-triggered EG when mode >= 1 (mode 1..=6 -> band 0..5, or >6 -> global).
                    if cfg.mode >= 1 {
                        let sig = if cfg.mode <= MAX_BANDS {
                            band_peaks[cfg.mode - 1]
                        } else {
                            global_peak
                        };
                        if st.audio_trig_armed && sig > 0.12 {
                            st.audio_trig_armed = false;
                            st.eg_velocity = (sig * 1.4).clamp(0.25, 1.0);
                            st.eg_stage = EgStage::Attack;
                            st.eg_gate = false;
                        } else if !st.audio_trig_armed && sig < 0.05 {
                            st.audio_trig_armed = true;
                        }
                    }

                    let att_ms = 0.5 * libm::pow(1000.0, cfg.attack.clamp(0.0, 1.0));
                    let rel_ms = 5.0 * libm::pow(400.0, cfg.release.clamp(0.0, 1.0));
                    let att_c = one_pole_coeff(att_ms, ctrl_sr);
                    let rel_c = one_pole_coeff(rel_ms, ctrl_sr);

                    match st.eg_stage {
                        EgStage::Idle => {
                            st.eg_value = 0.0;
                        }
                        EgStage::Attack => {
                            let peak = st.eg_velocity.clamp(0.05, 1.0);
                            st.eg_value += (peak * 1.05 - st.eg_value) * att_c;
                            if st.eg_value >= peak {
                                st.eg_value = peak;
                                if !st.eg_gate {
                                    st.eg_stage = EgStage::DecayRelease;
                                }
                            }
                        }
                        EgStage::DecayRelease => {
                            st.eg_value += (0.0 - st.eg_value) * rel_c;
                            if st.eg_value < 1e-4 {
                                st.eg_value = 0.0;
                                st.eg_stage = EgStage::Idle;
                            }
                        }
                    }
                    st.eg_value
                }
                ModSourceKind::EnvelopeFollower => {
                    let sig = if cfg.mode == 0 {
                        global_peak
                    } else {
                        band_peaks[(cfg.mode - 1).min(MAX_BANDS - 1)]
                    };
                    let att_ms = 0.5 * libm::pow(500.0, cfg.attack.clamp(0.0, 1.0));
                    let rel_ms = 5.0 * libm::pow(300.0, cfg.release.clamp(0.0, 1.0));
                    let c = if sig > st.ef_env {
                        one_pole_coeff(att_ms, ctrl_sr)
                    } else {
                        one_pole_coeff(rel_ms, ctrl_sr)
                    };
                    st.ef_env += (sig.clamp(0.0, 1.5) - st.ef_env) * c;
                    st.ef_env.clamp(0.0, 1.0)
                }
                ModSourceKind::Midi => match MidiSourceKind::from_index(cfg.mode) {
                    MidiSourceKind::Velocity => self.midi.velocity_s,
                    MidiSourceKind::Pitch => self.midi.pitch_s,
                    MidiSourceKind::ModWheel => self.midi.mod_wheel_s,
                    MidiSourceKind::Aftertouch => self.midi.aftertouch_s,
                    MidiSourceKind::PitchBend => self.midi.pitch_bend_s,
                },
            };
            self.values[i] = val;
        }

        if self.transport.playing {
            self.transport.position_qn += beats_step;
        }

        // Evaluate 50-slot routing matrix.
        let mut offsets = ModOffsets::default();
        for (index, slot) in self.slots_cfg.iter().enumerate() {
            let depth = (slot.depth + self.previous.depth[index]).clamp(-1.0, 1.0);
            if slot.target == ModTarget::None || depth.abs() < 1e-6 {
                continue;
            }
            let src_val = self.values[slot.source.min(MAX_MOD_SOURCES - 1)];
            let delta = src_val * depth;
            match slot.target {
                ModTarget::None => {}
                ModTarget::SourceRate(i) if i < MAX_MOD_SOURCES => offsets.rate_octaves[i] += delta * 4.0,
                ModTarget::SourceAttack(i) if i < MAX_MOD_SOURCES => offsets.attack[i] += delta,
                ModTarget::SourceRelease(i) if i < MAX_MOD_SOURCES => offsets.release[i] += delta,
                ModTarget::RouteDepth(i) if i < MAX_MOD_SLOTS => offsets.depth[i] += delta,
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
