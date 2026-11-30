//! The metronome: a click on every beat, starting on the beat's own frame.
//!
//! It follows the transport's [`Timeline`] port, so it knows where every
//! frame of the block sits on the timeline, through seeks, loops and tempo
//! changes, and clicks only while playing with the metronome on. Beat `n`
//! falls at `n` × the samples in a beat; when that isn't a whole sample, the
//! click starts on the first frame at or after it. A click that's sounding
//! when the transport stops dies away as usual.

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// How loud a click starts, from 0 to 1.
pub const LEVEL: f32 = 0.5;
/// Its pitch, in hertz.
pub const PITCH: f64 = 1_000.0;
/// How long it lasts, in seconds.
pub const SECONDS: f64 = 0.02;

/// Sample `n` of a click `length` frames long, at `rate`: a tone that dies
/// away in a straight line, at full level on its first frame.
pub fn click_sample(n: usize, length: usize, rate: SampleRate) -> f32 {
    let fade = 1.0 - n as f64 / length as f64;
    let tone = (std::f64::consts::TAU * PITCH * n as f64 / f64::from(rate.hz())).cos();
    (f64::from(LEVEL) * fade * tone) as f32
}

/// The metronome processor.
pub struct Metronome {
    /// The click, worked out once.
    click: Box<[f32]>,
    /// How far into the click it's sounding, if it is.
    sounding: Option<usize>,
    follow: Follow,
}

impl Metronome {
    /// A metronome for an engine running at `rate`. Allocates the click.
    pub fn new(rate: SampleRate) -> Metronome {
        let length = (SECONDS * f64::from(rate.hz())) as usize;
        Metronome {
            click: (0..length).map(|n| click_sample(n, length, rate)).collect(),
            sounding: None,
            follow: Follow::default(),
        }
    }
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Audio>("out")];

impl Processor for Metronome {
    fn name(&self) -> &'static str {
        "metronome"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let Metronome { click, sounding, follow } = self;
        follow.block(timeline, block.frames, |run| {
            let mut beats = Beats::from(&run, block.rate);
            for frame in run.offset..run.offset + run.frames {
                if beats.next == Some(run.position.0 + i64::from(frame - run.offset)) {
                    *sounding = Some(0);
                    beats.advance();
                }
                let Some(n) = *sounding else { continue };
                let sample = click.get(n).copied().unwrap_or(0.0);
                for channel in out.channels_mut() {
                    if let Some(out) = channel.get_mut(frame as usize) {
                        *out += sample;
                    }
                }
                *sounding = (n + 1 < click.len()).then_some(n + 1);
            }
        });
    }
}

/// The beats in one run: the frame of the next on the timeline.
struct Beats {
    samples_per_beat: f64,
    beat: i64,
    next: Option<i64>,
}

impl Beats {
    /// The first beat at or after the run's first frame, if the run clicks.
    fn from(run: &Run, rate: SampleRate) -> Beats {
        let samples_per_beat = 60.0 * f64::from(rate.hz()) / run.bpm;
        let mut beats = Beats {
            samples_per_beat,
            beat: (run.position.0 as f64 / samples_per_beat).floor() as i64 - 1,
            next: None,
        };
        if run.playing && run.metronome && samples_per_beat.is_finite() && samples_per_beat > 0.0 {
            beats.advance();
            while beats.next.is_some_and(|next| next < run.position.0) {
                beats.advance();
            }
        }
        beats
    }

    /// On to the next beat.
    fn advance(&mut self) {
        self.beat += 1;
        self.next = Some((self.beat as f64 * self.samples_per_beat).ceil() as i64);
    }
}
