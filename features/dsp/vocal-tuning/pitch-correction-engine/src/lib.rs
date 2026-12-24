//! Live pitch correction as a processor: the contract's controls in, and what
//! it hears out for a page (the pitch sung and the pitch it's brought to, now
//! and over the last few seconds).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use audio::Audio;
use parameters::{Normalized, Parameter};
use pitch_correction::{COUNT, VOICES, notes};
use pitch_correction_dsp::{Aim, Corrector, LOWEST, Settings};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// Points of the pitch's trace, as many as a page draws, and the seconds they
/// cover together.
pub const POINTS: usize = 240;
pub const SECONDS: f64 = 5.0;

/// Everything a block needs, worked out from the controls.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wanted {
    settings: Settings,
    mix: f32,
    gain: f32,
}

fn wanted(plain: [f64; COUNT]) -> Wanted {
    let [
        key,
        scale,
        speed_ms,
        humanise,
        amount,
        formant,
        voice,
        latency,
        reference,
        mix,
        output_db,
    ] = plain;
    Wanted {
        settings: Settings {
            aim: Aim {
                notes: notes(key as usize, scale as usize),
                speed: speed_ms / 1000.0,
                humanise,
                amount,
                reference,
            },
            formant,
            lowest: VOICES.get(voice as usize).map_or(LOWEST, |(_, lowest)| *lowest),
            low_latency: latency >= 0.5,
        },
        mix: mix as f32,
        gain: 10f64.powf(output_db / 20.0) as f32,
    }
}

/// What the processor hears, written by the audio thread and read by a page,
/// neither waiting: how far the pitch sung and the pitch played were from the
/// note over the last [`SECONDS`], in cents, and the note now. Where nobody
/// sings both rest on the note.
pub struct Heard {
    sung: [AtomicU32; POINTS],
    played: [AtomicU32; POINTS],
    /// The note meant now; none is 0.
    note: AtomicU32,
    newest: AtomicUsize,
}

impl Heard {
    fn new() -> Heard {
        let rest = || std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits()));
        Heard {
            sung: rest(),
            played: rest(),
            note: AtomicU32::new(0.0f32.to_bits()),
            newest: AtomicUsize::new(0),
        }
    }

    fn publish(&self, note: f64, sung: f64, played: f64) {
        let place = self.newest.load(Ordering::Relaxed) + 1;
        for (to, value) in [
            (&self.sung[place % POINTS], sung),
            (&self.played[place % POINTS], played),
            (&self.note, note),
        ] {
            to.store((value as f32).to_bits(), Ordering::Relaxed);
        }
        self.newest.store(place, Ordering::Release);
    }

    /// These by the names a page's meters bind (`effect-schemas`), oldest
    /// first; `pitch_note` is the note and how far off it's sung.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let newest = self.newest.load(Ordering::Acquire);
        let read = |points: &[AtomicU32; POINTS]| (1..=POINTS).map(|n| load(&points[(newest + n) % POINTS])).collect::<Vec<_>>();
        let (sung, played) = (read(&self.sung), read(&self.played));
        let note = vec![load(&self.note), load(&self.sung[newest % POINTS])];
        [("pitch_sung", sung), ("pitch_played", played), ("pitch_note", note)]
            .map(|(name, values)| (name.to_owned(), values))
            .into()
    }
}

fn load(value: &AtomicU32) -> f64 {
    f64::from(f32::from_bits(value.load(Ordering::Relaxed)))
}

#[architect::processor(name = "pitch-correction")]
pub struct PitchCorrection {
    #[value]
    #[init(wanted(defaults()))]
    settings: Wanted,
    #[control]
    held: (Wanted, Vec<Parameter>),
    #[control]
    control_rate: f64,
    #[control]
    control_heard: Arc<Heard>,
    heard: Arc<Heard>,
    /// Samples a point of the trace covers, and those until the next.
    point: usize,
    until_point: usize,
    rate: f64,
    wanted: Wanted,
    /// The delay the graph has made room for, when it has said.
    granted: Option<u32>,
    /// The input as late as the voice, for the mix.
    dry: Delay,
    dsp: Box<Corrector>,
}

fn defaults() -> [f64; COUNT] {
    let all = pitch_correction::parameters();
    std::array::from_fn(|slot| all[slot].default)
}

impl PitchCorrection {
    #[expect(clippy::new_ret_no_self, reason = "architect returns a controller and processor")]
    pub fn new(rate: SampleRate) -> (PitchCorrectionController, PitchCorrectionProcessor) {
        let hz = f64::from(rate.hz());
        let first = wanted(defaults());
        let heard = Arc::new(Heard::new());
        let point = (hz * SECONDS / POINTS as f64) as usize;
        Self::pair(
            (first, pitch_correction::parameters()),
            hz,
            heard.clone(),
            heard,
            point,
            point,
            hz,
            first,
            None,
            Delay::new(most_latency(hz) as usize + 1),
            Box::new(Corrector::new(hz, first.settings)),
        )
    }
}

fn most_latency(rate: f64) -> u32 {
    Settings {
        lowest: LOWEST,
        low_latency: false,
        ..wanted(defaults()).settings
    }
    .latency(rate)
}

impl PitchCorrectionController {
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut held = self.held.lock();
        let mut plain: [f64; COUNT] = std::array::from_fn(|slot| held.1[slot].default);
        for (slot, value) in values {
            if let Some(parameter) = held.1.get(slot as usize) {
                plain[slot as usize] = parameter.plain(value);
            }
        }
        let next = wanted(plain);
        if next != held.0 {
            held.0 = next;
            self.set_settings(next);
        }
    }

    pub fn latency(&self) -> u32 {
        self.held.lock().0.settings.latency(*self.control_rate.lock())
    }

    pub fn most_latency(&self) -> u32 {
        most_latency(*self.control_rate.lock())
    }

    pub fn heard(&self) -> Arc<Heard> {
        self.control_heard.lock().clone()
    }
}

impl PitchCorrectionProcessor {
    /// Take on what's wanted, but for a delay the graph hasn't made room for.
    fn follow(&mut self) {
        let mut next = self.wanted.settings;
        if self.granted.is_some_and(|frames| frames != next.latency(self.rate)) {
            let playing = self.dsp.settings();
            (next.lowest, next.low_latency) = (playing.lowest, playing.low_latency);
        }
        self.dsp.set(next);
    }

    fn show(&mut self) {
        self.until_point -= 1;
        if self.until_point == 0 {
            self.until_point = self.point;
            let (note, off, by) = self.dsp.bent().map_or((0.0, 0.0, 0.0), |bent| {
                (f64::from(bent.note), bent.sung - f64::from(bent.note), bent.by)
            });
            self.heard.publish(note, off * 100.0, (off + by) * 100.0);
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for PitchCorrectionProcessor {
    fn name(&self) -> &'static str {
        "pitch-correction"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.dsp.latency()
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() {
            self.wanted = *self.settings.read();
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let (Wanted { mix, gain, .. }, late) = (self.wanted, self.dsp.latency() as usize);
        let frames = (block.frames as usize).min(input.frames()).min(out.frames());
        for n in 0..frames {
            let sample = match input.channels() {
                0 => [0.0; 2],
                1 => [input.channel(0)[n]; 2],
                _ => [input.channel(0)[n], input.channel(1)[n]],
            };
            let (tuned, dry) = (self.dsp.process(sample), self.dry.through(sample, late));
            for channel in 0..out.channels().min(2) {
                out.channel_mut(channel)[n] = gain * (dry[channel] + (tuned[channel] - dry[channel]) * mix);
            }
            self.show();
        }
    }
}

/// The last samples in, to be read any number back that there's room for.
struct Delay {
    samples: Vec<[f32; 2]>,
    at: usize,
}

impl Delay {
    fn new(length: usize) -> Delay {
        Delay {
            samples: vec![[0.0; 2]; length],
            at: 0,
        }
    }

    fn through(&mut self, sample: [f32; 2], late: usize) -> [f32; 2] {
        let length = self.samples.len();
        self.samples[self.at] = sample;
        let out = self.samples[(self.at + length - late.min(length - 1)) % length];
        self.at = (self.at + 1) % length;
        out
    }
}

#[cfg(test)]
mod tests;
