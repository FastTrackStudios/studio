//! Decode the appended slot parameters on the controller. The latest-value
//! buffer owns the prepared filters until the controller recycles its slot.
use super::Values;
use dsp_core::modulation::TransportInfo;
use midi::{Midi, MidiEvent};
use processor::Inputs;
use saturation::LEGACY_PARAMETER_COUNT;
use saturation_dsp::multiband::*;
use transport::{Follow, Timeline};

impl Values {
    pub fn multiband(&self) -> bool {
        self.0[LEGACY_PARAMETER_COUNT] >= 0.5
    }

    pub fn config(&self) -> MultibandConfig {
        MultibandConfig::from_parameters(&self.0)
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
