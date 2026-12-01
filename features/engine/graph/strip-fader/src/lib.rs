//! A strip's fader that plays its automation, sample-accurately: a track's,
//! a send's or the master's volume, pan and mute, from the strip's settings
//! and the envelopes that move them (the `automation` contract's points and
//! shapes, [`curve::value_at`]), worked out on every frame at the
//! transport's position, which the fader reads from its `timeline` input.
//!
//! The arithmetic is old Studio's fader (`render/node.rs`, `fader`): the
//! volume is the fader's level times the volume envelope's (trim-read: the
//! fader trims it) or the envelope's alone (read and the writing modes: it
//! replaces the fader), times the pre-FX volume envelope's (which the old
//! engine applied at the fader too); the pan is the knob plus the pan
//! envelopes, clamped (the knob is left out where the envelope replaces it);
//! a mute envelope over 0.5 mutes; polarity turns the gain over; each side's
//! gain is the balance law's (`mixer::balance`), worked out in `f64` and
//! applied in `f32`. With no envelope, it's the strip's [`mixer::Mix`] on
//! every frame (`mixer::Mix::of`): what `track-fader` does.
//!
//! Envelopes are built on the control side ([`Lanes`]) and handed over by
//! command; the ones they replace go back to be freed there. Stopped, the
//! envelopes play their value at the playhead; with nothing on `timeline`
//! (run by hand), the strip's settings alone. Real-time safe.
//!
//! **The declick** (the master's: its `declick` input is the transport's):
//! on an event there, a locate while playing has started, and the playhead
//! jumps [`transport::DECLICK_FRAMES`] later. The fader fades what it
//! plays out over those frames, to nothing on the jump, and in over as
//! many after (old Studio's `declick.rs`: Ardour's fade). The graph delays
//! the event as it delays the audio, so the splice is where the jump is
//! heard, latency and all.

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use curve::Point;
use mixer::{Mix, balance};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// A strip's settings with nothing automated.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Settings {
    /// Its level as a gain (1 is 0 dB).
    pub gain: f64,
    /// −1 left … 1 right.
    pub pan: f64,
    /// Its polarity turned over.
    pub inverted: bool,
    /// It plays nothing: muted, or left out of what's soloed.
    pub silent: bool,
}

impl Settings {
    /// Silent.
    pub const SILENT: Settings = Settings {
        gain: 0.0,
        pan: 0.0,
        inverted: false,
        silent: true,
    };

    /// Each side's gain with nothing automated: the strip's `Mix`.
    #[must_use]
    pub fn mix(&self) -> Mix {
        if self.silent {
            return Mix::SILENT;
        }
        let sign = if self.inverted { -1.0 } else { 1.0 };
        Mix::of(sign * self.gain, self.pan)
    }
}

/// One envelope as the fader plays it: its points, in time order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lane {
    pub points: Vec<Point>,
}

impl Lane {
    fn value(&self, seconds: f64) -> Option<f64> {
        curve::value_at(&self.points, seconds)
    }
}

/// The envelopes a fader plays (those not off).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lanes {
    pub volume: Option<Lane>,
    pub volume_pre_fx: Option<Lane>,
    pub pan: Option<Lane>,
    pub pan_pre_fx: Option<Lane>,
    pub mute: Option<Lane>,
    /// The volume envelope is the level (read and the writing modes), not
    /// a trim of the fader's (trim-read).
    pub volume_replaces: bool,
    /// The same for pan.
    pub pan_replaces: bool,
}

impl Lanes {
    /// Whether it moves anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.volume.is_none() && self.volume_pre_fx.is_none() && self.pan.is_none() && self.pan_pre_fx.is_none() && self.mute.is_none()
    }

    /// Each side's gain at `seconds` on the timeline, for a strip set to
    /// `settings` (old Studio's per-frame fader).
    #[must_use]
    pub fn gains(&self, settings: &Settings, seconds: f64) -> (f32, f32) {
        let muted = settings.silent || self.mute.as_ref().and_then(|lane| lane.value(seconds)).is_some_and(|v| v > 0.5);
        if muted {
            return (0.0, 0.0);
        }
        let envelope = |lane: &Option<Lane>| lane.as_ref().and_then(|lane| lane.value(seconds));
        let fader = if self.volume_replaces && self.volume.is_some() {
            1.0
        } else {
            settings.gain
        };
        let volume = fader * envelope(&self.volume).unwrap_or(1.0) * envelope(&self.volume_pre_fx).unwrap_or(1.0);
        let knob = if self.pan_replaces && self.pan.is_some() {
            0.0
        } else {
            settings.pan
        };
        let pan = (knob + envelope(&self.pan).unwrap_or(0.0) + envelope(&self.pan_pre_fx).unwrap_or(0.0)).clamp(-1.0, 1.0);
        let sign = if settings.inverted { -1.0 } else { 1.0 };
        let (left, right) = balance(pan);
        ((left * volume * sign) as f32, (right * volume * sign) as f32)
    }
}

/// How many envelope sets may be on their way at once.
const IN_FLIGHT: usize = 4;
/// How many runs of a block are played apart; any after play at the last one's.
const RUNS: usize = 64;

/// A strip's fader.
#[architect::processor(name = "track fader")]
pub struct StripFader {
    /// The strip's settings, taken at a block's start.
    #[value]
    settings: Settings,
    /// Envelopes to play from the next block on.
    #[command(capacity = 4)]
    lanes: Box<Lanes>,
    /// Envelopes replaced, back to the control side to be freed.
    returns: GiveBack<Box<Lanes>>,
    #[control]
    collector: Collector<Box<Lanes>>,
    playing: Box<Lanes>,
    /// The block's runs of the timeline (room for [`RUNS`]).
    follow: Follow,
    runs: Vec<Run>,
    rate: f64,
    /// Frames into a declick, while one is under way.
    declick: Option<u64>,
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Timeline>("timeline"),
    Port::input::<Timeline>("declick"),
    Port::output::<Audio>("out"),
];

/// The declick's gain `into` frames after it started: down to nothing over
/// [`transport::DECLICK_FRAMES`], back to one over as many; `None` after.
fn declick_gain(into: u64) -> Option<f32> {
    let fade = transport::DECLICK_FRAMES;
    if into < fade {
        Some((fade - into) as f32 / fade as f32)
    } else if into < 2 * fade {
        Some((into - fade) as f32 / fade as f32)
    } else {
        None
    }
}

impl StripFader {
    /// A fader at `rate` set to `settings`, nothing automated.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(settings: Settings, rate: SampleRate) -> (StripFaderController, StripFaderProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        StripFader::pair(
            settings,
            returns,
            collector,
            Box::default(),
            Follow::default(),
            Vec::with_capacity(RUNS),
            f64::from(rate.hz()),
            None,
        )
    }
}

impl StripFaderController {
    /// Use `settings` from the next block on. Never waits.
    pub fn follow(&self, settings: Settings) {
        self.set_settings(settings);
    }

    /// Play `lanes` from the next block on (built here: they allocate).
    ///
    /// # Errors
    ///
    /// [`Busy`] while too many are still on their way: try after a block.
    pub fn play(&self, lanes: Lanes) -> Result<(), Busy> {
        let mut collector = self.collector.lock();
        collector.reserve()?;
        // `reserve` keeps the sets in flight within the queue's capacity.
        let _ = self.send_lanes(Box::new(lanes));
        Ok(())
    }

    /// Free the envelopes that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }
}

impl Processor for StripFaderProcessor {
    fn name(&self) -> &'static str {
        "track fader"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.mix(block, inputs, outputs);
        self.declick(block, inputs, outputs);
    }
}

impl StripFaderProcessor {
    /// The declick over what [`mix`](Self::mix) wrote: a fade started by an
    /// event on `declick` (or one under way from a block before).
    fn declick(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let starts = inputs.get::<Timeline>(2).and_then(|events| events.iter().map(|event| event.offset).last());
        if self.declick.is_none() && starts.is_none() {
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let frames = (block.frames as usize).min(out.frames());
        for k in 0..frames {
            if starts == Some(k as u32) {
                self.declick = Some(0);
            }
            let Some(into) = self.declick else { continue };
            match declick_gain(into) {
                Some(gain) => {
                    for channel in out.channels_mut() {
                        channel[k] *= gain;
                    }
                    self.declick = Some(into + 1);
                }
                None => self.declick = None,
            }
        }
    }

    /// The strip's mix, its automation played, into `out`.
    fn mix(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        while let Some(lanes) = self.lanes.pop() {
            let replaced = core::mem::replace(&mut self.playing, lanes);
            self.returns.give(replaced);
        }
        let settings = *self.settings.read();
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = block.frames as usize;
        self.runs.clear();
        if !self.playing.is_empty()
            && let Some(timeline) = inputs.get::<Timeline>(1)
        {
            let runs = &mut self.runs;
            self.follow.block(timeline, block.frames, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        if self.runs.is_empty() {
            // Nothing automated (or no timeline): the strip's mix, as `track-fader`.
            let mix = settings.mix();
            for (n, (out, input)) in out.channels_mut().zip(input.iter_channels()).enumerate() {
                let gain = if n == 1 { mix.right } else { mix.left };
                for (out, input) in out.iter_mut().zip(input).take(frames) {
                    *out = input * gain;
                }
            }
            return;
        }
        // Each frame at its place on the timeline. Frames before the first
        // run sit where it starts.
        let mut run = 0;
        for k in 0..frames.min(out.frames()).min(input.frames()) {
            while run + 1 < self.runs.len() && self.runs[run + 1].offset as usize <= k {
                run += 1;
            }
            let at = self.runs[run];
            let into = (k as i64 - i64::from(at.offset)).max(0);
            let position = if at.playing { at.position.0 + into } else { at.position.0 };
            let (left, right) = self.playing.gains(&settings, position as f64 / self.rate);
            for (n, (out, input)) in out.channels_mut().zip(input.iter_channels()).enumerate() {
                out[k] = input[k] * if n == 1 { right } else { left };
            }
        }
    }
}
