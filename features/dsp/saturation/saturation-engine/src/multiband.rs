//! Decode the appended slot parameters on the controller. The latest-value
//! buffer owns the prepared filters until the controller recycles its slot.
use super::Values;
use dsp_core::modulation::TransportInfo;
use midi::{Midi, MidiEvent};
use processor::Inputs;
use saturation::{LEGACY_PARAMETER_COUNT, ModTarget, multiband::*};
use saturation_dsp::multiband::*;
use transport::{Follow, Timeline};

impl Values {
    pub fn multiband(&self) -> bool {
        self.0[LEGACY_PARAMETER_COUNT] >= 0.5
    }

    pub fn config(&self) -> MultibandConfig {
        let v = &self.0[LEGACY_PARAMETER_COUNT..];
        let sources = MB_GLOBAL_PARAMETERS + saturation::MAX_BANDS * MB_BAND_PARAMETERS;
        let slots = sources + saturation::MAX_MOD_SOURCES * MOD_SOURCE_PARAMETERS;
        MultibandConfig {
            band_count: (v[1].round() as usize + 1).min(saturation::MAX_BANDS),
            crossover_mode: CrossoverMode::from_index(v[2] as usize),
            stereo: config::StereoConfig {
                mid_side: v[MASTER] >= 0.5,
                input_pan: v[MASTER + 1],
                output_pan: v[MASTER + 2],
                unrestricted: v[MASTER + 3] >= 0.5,
                bypass: v[MASTER + 4] >= 0.5,
            },
            split_slopes: core::array::from_fn(|i| (v[SPLIT_SLOPES + i] as usize).checked_sub(1).map(CrossoverSlope::from_index)),
            crossover_slope: CrossoverSlope::from_index(v[3] as usize),
            oversampling: OversamplingFactor::from_index(v[4] as usize),
            offline_oversampling: OfflineOversampling::from_index(v[5] as usize),
            input_db: v[6],
            output_db: v[7],
            global_mix: v[8],
            global_auto_gain: v[9] >= 0.5,
            crossovers_hz: core::array::from_fn(|i| v[10 + i]),
            bands: core::array::from_fn(|i| {
                let b = &v[MB_GLOBAL_PARAMETERS + i * MB_BAND_PARAMETERS..];
                BandConfig {
                    style_index: b[0] as usize,
                    drive: b[1],
                    dynamics: b[2],
                    tone: b[3],
                    drive_pan: v[COLOR + i * 6],
                    pan: v[COLOR + i * 6 + 1],
                    eq_db: core::array::from_fn(|j| v[COLOR + i * 6 + 2 + j]),
                    feedback: b[4],
                    fb_freq_hz: b[5],
                    mix: b[6],
                    level_db: b[7],
                    auto_gain: b[8] >= 0.5,
                    solo: b[9] >= 0.5,
                    mute: b[10] >= 0.5,
                    bypass: b[11] >= 0.5,
                }
            }),
            pads: core::array::from_fn(|i| {
                let at = XY + i / 2 * 3;
                let value = v[at + i % 2];
                if v[at + 2] >= 0.5 { 2. * value - 1. } else { value }
            }),
            mod_sources: core::array::from_fn(|i| {
                let s = &v[sources + i * MOD_SOURCE_PARAMETERS..];
                let shape = &v[SOURCE_SHAPE + i * SHAPE_STRIDE..];
                let step = &v[STEP_OPTIONS + 48 * i..];
                let o = &v[SOURCE_OPTIONS + i * SOURCE_STRIDE..];
                ModSourceConfig {
                    options: SourceOptions {
                        offset: shape[0],
                        balance: shape[1],
                        slopes: [shape[2], shape[3], shape[4]],
                        period: shape[5] as usize,
                        steps: core::array::from_fn(|j| o[j]),
                        glide: core::array::from_fn(|j| step[j * 3]),
                        shapes: core::array::from_fn(|j| step[j * 3 + 1] as u8),
                        variation: core::array::from_fn(|j| step[j * 3 + 2]),
                        length: o[16].round() as usize,
                        cc: o[17].round() as u8,
                        delay_ms: o[18],
                        hold_ms: o[19],
                        decay_ms: o[20],
                        sustain: o[21],
                        threshold_db: o[22],
                        transients: o[23] >= 0.5,
                        trigger: o[24] as usize,
                        curve: o[25] as usize,
                        neutral: o[26] >= 0.5,
                        random: o[27],
                    },
                    kind: ModSourceKind::from_index(s[0] as usize),
                    sync: s[1] >= 0.5,
                    note_index: s[2] as usize,
                    rate_hz: s[3],
                    mode: s[4] as usize,
                    attack: s[5],
                    release: s[6],
                }
            }),
            mod_slots: core::array::from_fn(|i| {
                let r = &v[slots + i * MOD_SLOT_PARAMETERS..];
                ModSlotConfig {
                    source: r[0] as usize,
                    target: if v[SLOT_FLAGS + 2 * i] >= 0.5 {
                        ModTarget::None
                    } else {
                        ModTarget::from_index(r[1] as usize)
                    },
                    depth: if v[SLOT_FLAGS + 2 * i + 1] >= 0.5 { -r[2] } else { r[2] },
                }
            }),
        }
    }
}

fn message([status, a, b]: [u8; 3]) -> Option<MidiModEvent> {
    use MidiModEvent::*;
    let unit = |v: u8| f32::from(v) / 127.0;
    match status & 0xf0 {
        0x90 if b > 0 => Some(NoteOn {
            note: a,
            velocity: unit(b),
        }),
        0x80 | 0x90 => Some(NoteOff { note: a }),
        0xb0 => Some(Controller { number: a, value: unit(b) }),
        0xd0 => Some(Aftertouch(unit(a))),
        0xa0 => Some(Aftertouch(unit(b))),
        0xe0 => Some(PitchBend((f32::from(b) * 128.0 + f32::from(a) - 8192.0) / 8192.0)),
        _ => None,
    }
}

#[derive(Default)]
pub struct Clock {
    follow: Follow,
    next: Option<i64>,
    beats: f64,
}

impl Clock {
    pub fn play(&mut self, dsp: &mut MultibandProcessor, inputs: &Inputs<'_>, rate: f64, left: &mut [f32], right: &mut [f32]) {
        let mut events = inputs.get::<Midi>(2).map_or(&[][..], |m| m.as_slice());
        let key = inputs.get::<audio::Audio>(3).map(|k| [k.channel(0), k.channel(1)]);
        let frames = left.len();
        let mut cursor = 0;
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            self.follow.block(timeline, frames as u32, |run| {
                let end = ((run.offset + run.frames) as usize).min(frames);
                if self.next != Some(run.position.0) {
                    self.beats = run.position.0 as f64 * run.bpm / (60.0 * rate);
                }
                dsp.set_transport(TransportInfo {
                    position_qn: self.beats,
                    tempo_bpm: run.bpm,
                    playing: run.playing,
                });
                render(dsp, key, &mut events, left, right, &mut cursor, end);
                let elapsed = if run.playing { run.frames } else { 0 };
                self.beats += f64::from(elapsed) * run.bpm / (60.0 * rate);
                self.next = Some(run.position.0 + i64::from(elapsed));
            });
        }
        render(dsp, key, &mut events, left, right, &mut cursor, frames);
    }
}

fn render(
    dsp: &mut MultibandProcessor,
    key: Option<[&[f32]; 2]>,
    events: &mut &[MidiEvent],
    left: &mut [f32],
    right: &mut [f32],
    cursor: &mut usize,
    end: usize,
) {
    while *cursor < end {
        while let Some((e, rest)) = events.split_first() {
            if e.offset as usize > *cursor {
                break;
            }
            if let Some(event) = message(e.bytes) {
                dsp.push_midi(event);
            }
            *events = rest;
        }
        let until = events.first().map_or(end, |e| end.min(e.offset as usize));
        dsp.process_keyed(
            &mut left[*cursor..until],
            &mut right[*cursor..until],
            key.map(|pair| pair.map(|ch| ch.get(*cursor..until).unwrap_or_default())),
        )
        .expect("equal stereo slices");
        *cursor = until;
    }
}
