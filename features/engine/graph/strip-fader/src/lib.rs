//! A strip's fader that plays its automation, sample-accurately: a track's,
//! a send's or the master's volume, pan and mute, from the strip's settings
//! and the envelopes that move them (the `automation` contract's points and
//! shapes, [`curve::value_at`]), worked out on every frame at the
//! transport's position, which the fader reads from its `timeline` input.
//!
//! The arithmetic is old Studio's fader (`render/node.rs`, `fader`): the
//! volume is the fader's level times the volume envelope's (trim-read: the
//! fader trims it) or the envelope's alone (read and the writing modes: it
//! replaces the fader), times the trim envelope's (REAPER's trim volume,
//! `VOLENV3`, which multiplies whatever the mode); the pan is the knob plus the pan
//! envelopes, clamped (the knob is left out where the envelope replaces it);
//! a mute envelope over 0.5 mutes, each step a 4 ms raised cosine from its
//! point ([`MUTE_RAMP_SECONDS`]); polarity turns the gain over; the width is
//! the knob times the width envelope (or the envelope alone where it replaces
//! the knob); the pan, width, pan mode and law make the strip's 2×2 matrix
//! (`mixer::Panning::matrix`, REAPER's), worked out in `f64` and applied in
//! `f32`: each output side a mix of both inputs. At balance and 0 dB that is
//! the balance law (`mixer::balance`) on each side, exactly.
//!
//! Envelopes are built on the control side ([`Lanes`]) and handed over by
//! command; the ones they replace go back to be freed there. Stopped, the
//! envelopes play their value at the playhead; with nothing on `timeline`
//! (run by hand), the strip's settings alone. Real-time safe.
//!
//! **Evaluation** walks each envelope with a [`curve::Cursor`] (no search
//! per frame; a jump back finds its place again), giving exactly what
//! [`Lanes::gains`] (the definition, by `curve::value_at`) gives. A block
//! may hold up to [`RUNS`] runs of the timeline (loop wraps, locates).
//!
//! **An edit while playing** never steps: new envelopes take over over
//! [`CROSSFADE_SECONDS`], each side's gain going from the old envelopes'
//! to the new ones' in a straight line; where an edit mutes or unmutes, the
//! new one lands on its frame.
//!
//! **The declick** (the master's: its `declick` input is the transport's):
//! on an event there, a locate while playing has started, and the playhead
//! jumps [`transport::DECLICK_FRAMES`] later. The fader fades what it
//! plays out over those frames, to nothing on the jump, and in over as
//! many after (old Studio's `declick.rs`: Ardour's fade). The graph delays
//! the event as it delays the audio, so the splice is where the jump is
//! heard, latency and all.

pub mod strips;

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::{Audio, AudioBuffer};
use curve::Point;
use mixer::{DualPan, Matrix, PanMode, Panning};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// A strip's settings with nothing automated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Its level as a gain (1 is 0 dB).
    pub gain: f64,
    /// −1 left … 1 right.
    pub pan: f64,
    /// Its polarity turned over.
    pub inverted: bool,
    /// It plays nothing: muted, or left out of what's soloed.
    pub silent: bool,
    /// How its pan acts (REAPER's `I_PANMODE`).
    pub mode: PanMode,
    /// The gain at the centre (REAPER's `D_PANLAW`; 1 is 0 dB).
    pub law: f64,
    /// −1 (sides swapped) … 1 (as it is): stereo pan's.
    pub width: f64,
    /// Where each input goes: dual pan's.
    pub dual: DualPan,
    /// A gain over all of that, whatever its envelopes say: a set's own
    /// trim of the stem, which the song knows nothing of. It glides
    /// to what it is set to while the song plays, and is no part of [`matrix`](Self::matrix).
    pub live: f64,
}

impl Default for Settings {
    /// Unity, centred, balance at 0 dB.
    fn default() -> Settings {
        Settings::UNITY
    }
}

impl Settings {
    /// Unity, centred, balance at 0 dB, full width.
    pub const UNITY: Settings = Settings {
        gain: 1.0,
        pan: 0.0,
        inverted: false,
        silent: false,
        mode: PanMode::Balance,
        law: 1.0,
        width: 1.0,
        dual: DualPan { left: -1.0, right: 1.0 },
        live: 1.0,
    };

    /// Silent.
    pub const SILENT: Settings = Settings {
        gain: 0.0,
        silent: true,
        ..Settings::UNITY
    };

    /// What it does to a stereo frame with nothing automated.
    #[must_use]
    pub fn matrix(&self) -> Matrix {
        self.matrix_at(self.gain, self.pan, self.width)
    }

    /// Its matrix at a volume `gain`, `pan` and `width` (what its
    /// envelopes made of them): its mode, law and dual pan, its polarity.
    #[must_use]
    pub fn matrix_at(&self, gain: f64, pan: f64, width: f64) -> Matrix {
        if self.silent {
            return Matrix::SILENT;
        }
        let sign = if self.inverted { -1.0 } else { 1.0 };
        Panning {
            mode: self.mode,
            law: self.law,
            pan,
            width,
            dual: self.dual,
        }
        .matrix()
        .scaled(sign * gain)
    }
}

/// A matrix as the processor applies it: `f32`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gains {
    pub ll: f32,
    pub lr: f32,
    pub rl: f32,
    pub rr: f32,
}

impl Gains {
    pub const SILENT: Gains = Gains {
        ll: 0.0,
        lr: 0.0,
        rl: 0.0,
        rr: 0.0,
    };

    fn of(matrix: Matrix) -> Gains {
        Gains {
            ll: matrix.ll as f32,
            lr: matrix.lr as f32,
            rl: matrix.rl as f32,
            rr: matrix.rr as f32,
        }
    }

    /// From `self` to `to`, `f` of the way.
    fn toward(self, to: Gains, f: f32) -> Gains {
        Gains {
            ll: self.ll + (to.ll - self.ll) * f,
            lr: self.lr + (to.lr - self.lr) * f,
            rl: self.rl + (to.rl - self.rl) * f,
            rr: self.rr + (to.rr - self.rr) * f,
        }
    }

    /// Each side's own gain, when neither takes from the other.
    fn diagonal(self) -> Option<(f32, f32)> {
        (self.lr == 0.0 && self.rl == 0.0).then_some((self.ll, self.rr))
    }
}

/// One envelope as the fader plays it: its points, in time order, valued
/// as its `scaling` joins them (a fader-scaled volume's in fader positions,
/// [`curve::Scaling::to_curve`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lane {
    pub points: Vec<Point>,
    pub scaling: curve::Scaling,
}

impl Lane {
    fn value(&self, seconds: f64, block: f64) -> Option<f64> {
        curve::value_at_in_blocks(&self.points, seconds, block).map(|value| self.scaling.gain(value))
    }
}

/// What a track's VCA leads do to it (`group::Groups::vca`), as REAPER 7
/// plays it: their faders' gains multiplied, times their volume envelopes'
/// (`lane`: one lead's as it is, several leads' multiplied into one),
/// whatever the track's mode; and their mute envelopes (`mute`), heard as
/// a mute on top of the track's own. A hand on the track's own fader
/// leaves it as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Vca {
    pub gain: f64,
    pub lane: Option<Lane>,
    pub mute: Option<Lane>,
}

/// How many frames a block of a strip's automation is: a curved segment is
/// a straight line through each (`curve::value_at_in_blocks`), as REAPER 7
/// plays a track's envelopes (exact at every 512th frame from the start).
pub const BLOCK_FRAMES: u32 = 512;

/// Where each of a [`Lanes`]' envelopes was last evaluated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursors {
    volume: curve::Cursor,
    trim: curve::Cursor,
    vca: curve::Cursor,
    vca_mute: curve::Cursor,
    pan: curve::Cursor,
    pan_pre_fx: curve::Cursor,
    mute: curve::Cursor,
    width: curve::Cursor,
}

/// How long new envelopes take to take over from the old while playing.
pub const CROSSFADE_SECONDS: f64 = 0.005;

/// A hand on one of the fader's parameters (automation 07): what the engine
/// plays instead of the envelope while it's touched.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Held {
    /// Not touched: the envelope (or the setting) plays.
    #[default]
    Free,
    /// This value plays instead (a gain for volume, a balance for pan).
    Value(f64),
    /// The envelope plays, trimmed by this (trim-read: a gain multiplies,
    /// a pan adds).
    Trim(f64),
}

/// What hands hold on a fader, and how long a release glides back.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hold {
    pub volume: Held,
    pub pan: Held,
    pub width: Held,
    pub mute: Held,
    /// Frames a release glides over, from the held value back to the envelope.
    pub return_frames: u32,
}

/// The envelopes a fader plays (those not off).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lanes {
    pub volume: Option<Lane>,
    /// A volume that multiplies the rest whatever the mode: the trim
    /// envelope.
    pub trim: Option<Lane>,
    /// The VCA leads' volume, multiplied in with the trim.
    pub vca: Option<Vca>,
    pub pan: Option<Lane>,
    pub pan_pre_fx: Option<Lane>,
    pub mute: Option<Lane>,
    pub width: Option<Lane>,
    /// The volume envelope is the level (read and the writing modes), not
    /// a trim of the fader's (trim-read).
    pub volume_replaces: bool,
    /// The same for pan.
    pub pan_replaces: bool,
    /// The same for width.
    pub width_replaces: bool,
}

impl Lanes {
    /// Whether it moves anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.volume.is_none()
            && self.trim.is_none()
            && self.vca.is_none()
            && self.pan.is_none()
            && self.pan_pre_fx.is_none()
            && self.mute.is_none()
            && self.width.is_none()
    }

    /// The matrix at `seconds` on the timeline, for a strip set to
    /// `settings`, its curved segments drawn in blocks `block` seconds long
    /// ([`BLOCK_FRAMES`] at the rate; 0 exactly). The definition: the
    /// processor walks cursors ([`gains_at`](Self::gains_at)) to the same
    /// answer.
    #[must_use]
    pub fn gains(&self, settings: &Settings, seconds: f64, block: f64) -> Gains {
        let envelope = |lane: &Option<Lane>| lane.as_ref().and_then(|lane| lane.value(seconds, block));
        let mut values = [&self.volume, &self.trim, &self.pan, &self.pan_pre_fx, &self.mute, &self.width].map(envelope);
        values[1] = self.with_vca(values[1], |lane| lane.value(seconds, block));
        let level = |lane: &Lane| mute_level(lane, lane.points.partition_point(|point| point.at <= seconds), seconds);
        values[4] = both_muting(self.mute.as_ref().map(level), self.vca_mute().map(level));
        self.mixed(settings, values).0
    }

    /// [`gains`](Self::gains) through `cursors`, and whether a mute
    /// envelope mutes there. No search per frame; no allocation.
    pub fn gains_at(&self, settings: &Settings, seconds: f64, block: f64, cursors: &mut Cursors) -> (Gains, bool) {
        let values = self.values_at(seconds, block, cursors, Held::Free);
        self.mixed(settings, values)
    }

    /// Each envelope's value at `seconds` through `cursors` (volume,
    /// trim, pan, pre-FX pan, mute, width; `None` with no envelope).
    fn values_at(&self, seconds: f64, block: f64, cursors: &mut Cursors, mute: Held) -> [Option<f64>; 6] {
        let at = |lane: &Option<Lane>, cursor: &mut curve::Cursor| {
            lane.as_ref().and_then(|lane| {
                cursor
                    .value_in_blocks(&lane.points, seconds, block)
                    .map(|value| lane.scaling.gain(value))
            })
        };
        let trim = at(&self.trim, &mut cursors.trim);
        let vca = &mut cursors.vca;
        let level = |lane: &Lane, cursor: &mut curve::Cursor| {
            let _ = cursor.value(&lane.points, seconds);
            mute_level(lane, cursor.segment(), seconds)
        };
        let own_mute = match mute {
            Held::Value(value) => Some(value),
            _ => self.mute.as_ref().map(|lane| level(lane, &mut cursors.mute)),
        };
        let vca_mute = self.vca_mute().map(|lane| level(lane, &mut cursors.vca_mute));
        [
            at(&self.volume, &mut cursors.volume),
            self.with_vca(trim, |lane| {
                vca.value_in_blocks(&lane.points, seconds, block)
                    .map(|value| lane.scaling.gain(value))
            }),
            at(&self.pan, &mut cursors.pan),
            at(&self.pan_pre_fx, &mut cursors.pan_pre_fx),
            both_muting(own_mute, vca_mute),
            at(&self.width, &mut cursors.width),
        ]
    }

    /// The VCA leads' mute envelope, if they have one.
    fn vca_mute(&self) -> Option<&Lane> {
        self.vca.as_ref().and_then(|vca| vca.mute.as_ref())
    }

    /// The trim's value `trim` with the VCA leads' volume multiplied in,
    /// their envelope valued by `value`; `None` with neither.
    fn with_vca(&self, trim: Option<f64>, value: impl FnOnce(&Lane) -> Option<f64>) -> Option<f64> {
        let Some(vca) = &self.vca else { return trim };
        let envelope = vca.lane.as_ref().and_then(value).unwrap_or(1.0);
        Some(trim.unwrap_or(1.0) * vca.gain * envelope)
    }

    /// The strip's own gain, where its volume envelope doesn't replace it.
    fn fader(&self, settings: &Settings) -> f64 {
        if self.volume_replaces && self.volume.is_some() {
            1.0
        } else {
            settings.gain
        }
    }

    /// The strip's own pan, where its pan envelope doesn't replace it.
    fn knob(&self, settings: &Settings) -> f64 {
        if self.pan_replaces && self.pan.is_some() {
            0.0
        } else {
            settings.pan
        }
    }

    /// The matrix from the envelopes' values (volume, trim, pan, pre-FX
    /// pan, the mute's level ([`mute_level`]), width; `None` where there's
    /// no envelope), and whether the mute envelope mutes.
    fn mixed(&self, settings: &Settings, [volume, trim, pan, pan_pre_fx, mute, width]: [Option<f64>; 6]) -> (Gains, bool) {
        let level = mute.unwrap_or(0.0);
        let muted_by_envelope = level >= 0.5;
        if settings.silent || level >= 1.0 {
            return (Gains::SILENT, muted_by_envelope);
        }
        let volume = self.fader(settings) * volume.unwrap_or(1.0) * trim.unwrap_or(1.0) * (1.0 - level);
        let pan = (self.knob(settings) + pan.unwrap_or(0.0) + pan_pre_fx.unwrap_or(0.0)).clamp(-1.0, 1.0);
        let knob_width = if self.width_replaces && self.width.is_some() {
            1.0
        } else {
            settings.width
        };
        let width = (knob_width * width.unwrap_or(1.0)).clamp(-1.0, 1.0);
        (Gains::of(settings.matrix_at(volume, pan, width)), false)
    }
}

/// How long a mute envelope's step takes, from its point on.
pub const MUTE_RAMP_SECONDS: f64 = 0.004;

/// How muted a mute envelope has the strip at `seconds` (0 playing, 1
/// silent), `after` the index of its first point past `seconds`: a point
/// over 0.5 mutes, and a step into or out of a mute is a raised cosine over
/// [`MUTE_RAMP_SECONDS`] from the point that makes it. REAPER 7's: measured
/// on the null test's Pad, which goes from playing to muted and back.
/// REAPER's ramp over the 192 frames at 48 kHz, as a share of the unmuted
/// sound, is 0.015, 0.10, 0.25, 0.43, 0.62, 0.80, 0.93 and 0.995 at frames
/// 16, 40, 64, 88, 112, 136, 160 and 184; (1 − cos πx) / 2 gives 0.017,
/// 0.10, 0.25, 0.43, 0.63, 0.80, 0.93 and 0.996.
fn mute_level(lane: &Lane, after: usize, seconds: f64) -> f64 {
    let muted = |n: usize| -> f64 { if lane.scaling.gain(lane.points[n].value) > 0.5 { 1.0 } else { 0.0 } };
    let Some(at) = after.checked_sub(1) else {
        return lane.points.first().map_or(0.0, |_| muted(0));
    };
    let now = muted(at);
    let Some(before) = at.checked_sub(1) else { return now };
    let was = muted(before);
    let into = (seconds - lane.points[at].at) / MUTE_RAMP_SECONDS;
    if was == now || !(0.0..1.0).contains(&into) {
        return now;
    }
    was + (now - was) * (1.0 - (core::f64::consts::PI * into).cos()) / 2.0
}

/// How muted two mute levels ([`mute_level`]) have the strip together:
/// each takes its share of what the other leaves. `None` with neither.
fn both_muting(own: Option<f64>, leads: Option<f64>) -> Option<f64> {
    match (own, leads) {
        (Some(own), Some(leads)) => Some(1.0 - (1.0 - own) * (1.0 - leads)),
        (own, leads) => own.or(leads),
    }
}

/// How many envelope sets may be on their way at once.
const IN_FLIGHT: usize = 4;
/// How many runs of a block are played apart; any after play at the last
/// one's. A block of 1024 frames looping a 2-frame region is 512 runs.
pub const RUNS: usize = 512;

/// Manual mutes change at a block boundary. Count frames across blocks so
/// a second press reverses the ramp from its current gain.
struct ManualMute {
    at: u32,
    length: u32,
    next: Option<i64>,
    muted: bool,
    /// Whether this block goes on from where the last one ended.
    goes_on: bool,
}

impl ManualMute {
    fn begin(&mut self, runs: &[Run], muted: bool) -> bool {
        // A restart or seek takes the new mix on its first sample.
        let continuous = runs.first().is_some_and(|run| run.playing && self.next == Some(run.reach(0)));
        self.next = runs.last().filter(|run| run.playing).map(|run| run.reach(run.frames));
        self.goes_on = continuous;
        if !continuous {
            self.at = if muted { self.length } else { 0 };
        }
        self.muted = muted;
        self.at != self.target()
    }

    fn target(&self) -> u32 {
        if self.muted { self.length } else { 0 }
    }

    fn apply(&mut self, frames: u32, outputs: &mut Outputs<'_>) {
        if self.at == self.target() {
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let frames = (frames as usize).min(out.frames());
        for k in 0..frames {
            if self.at == self.target() {
                if self.muted {
                    for channel in out.channels_mut() {
                        channel[k..frames].fill(0.);
                    }
                }
                break;
            }
            let gain = 1.0 - self.at as f32 / self.length as f32;
            for channel in out.channels_mut() {
                channel[k] *= gain;
            }
            if self.muted {
                self.at += 1;
            } else {
                self.at -= 1;
            }
        }
    }
}

/// How long a trim changed while it plays takes to get there, at most.
const TRIM_SECONDS: f64 = 0.02;

/// [`Settings::live`] as it's heard: gliding to what it's set to while the
/// song plays on, there at once where the song starts or jumps.
struct LiveTrim {
    gain: f32,
    /// The most it moves in a frame.
    step: f32,
}

impl LiveTrim {
    fn apply(&mut self, to: f32, glides: bool, frames: u32, outputs: &mut Outputs<'_>) {
        if !glides {
            self.gain = to;
        }
        if self.gain == 1.0 && to == 1.0 {
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let frames = (frames as usize).min(out.frames());
        for k in 0..frames {
            let left = to - self.gain;
            self.gain = if left.abs() <= self.step {
                to
            } else {
                self.gain + self.step.copysign(left)
            };
            for channel in out.channels_mut() {
                channel[k] *= self.gain;
            }
        }
    }
}

/// A strip's fader.
#[architect::processor(name = "track fader")]
pub struct StripFader {
    /// The strip's settings, taken at a block's start.
    #[value]
    settings: Settings,
    /// What hands hold, taken at a block's start.
    #[value]
    hold: Hold,
    /// Envelopes to play from the next block on.
    #[command(capacity = 4)]
    lanes: Box<Lanes>,
    /// Envelopes replaced, back to the control side to be freed.
    returns: GiveBack<Box<Lanes>>,
    #[control]
    collector: Collector<Box<Lanes>>,
    playing: Box<Lanes>,
    cursors: Cursors,
    /// The envelopes being faded out, their cursors, and how many frames
    /// of the crossfade are left.
    fading: Option<(Box<Lanes>, Cursors, u32)>,
    crossfade: u32,
    /// What was held last block (volume, pan), and the glides back under way:
    /// (from, frames left).
    held: [Held; 3],
    gliding: [Option<(f64, u32)>; 3],
    /// Whether the last block played envelopes along a timeline: only then
    /// has what's replaced been heard, and a change needs a crossfade.
    heard: bool,
    manual: ManualMute,
    trim: LiveTrim,
    /// The block's runs of the timeline (room for [`RUNS`]).
    follow: Follow,
    runs: Vec<Run>,
    rate: f64,
    /// Frames into a declick, while one is under way.
    declick: Option<u64>,
    /// The master's: faded out for a stop put for later.
    #[value]
    fade_out: Option<FadeOut>,
    /// The one play started again after: done with.
    faded: Option<FadeOut>,
}

/// A strip faded to nothing by a frame of the engine's clock (a set stopped
/// at the end of a bar), silent for a second, then back as it was: what's
/// played by hand after is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FadeOut {
    /// The first silent frame.
    pub at: u64,
    /// How long it takes, frames.
    pub frames: u32,
    /// A second, in frames.
    pub second: u32,
}

impl FadeOut {
    /// The gain on frame `clock`.
    #[must_use]
    pub fn gain(&self, clock: u64) -> f32 {
        if clock < self.at {
            let left = self.at - clock;
            return if left >= u64::from(self.frames) {
                1.0
            } else {
                left as f32 / self.frames as f32
            };
        }
        let past = clock - self.at;
        let second = u64::from(self.second);
        (past.saturating_sub(second) as f32 / (second.max(4) / 4) as f32).min(1.0)
    }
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
            Hold::default(),
            returns,
            collector,
            Box::default(),
            Cursors::default(),
            None,
            ((f64::from(rate.hz()) * CROSSFADE_SECONDS).round() as u32).max(1),
            [Held::Free; 3],
            [None; 3],
            false,
            ManualMute {
                at: 0,
                length: ((f64::from(rate.hz()) * MUTE_RAMP_SECONDS).round() as u32).max(1),
                next: None,
                muted: false,
                goes_on: false,
            },
            LiveTrim {
                gain: 1.0,
                step: (1.0 / (f64::from(rate.hz()) * TRIM_SECONDS)) as f32,
            },
            Follow::default(),
            Vec::with_capacity(RUNS),
            f64::from(rate.hz()),
            None,
            None,
            None,
        )
    }
}

impl StripFaderController {
    /// Use `settings` from the next block on. Never waits.
    pub fn follow(&self, settings: Settings) {
        self.set_settings(settings);
    }

    /// What hands hold, from the next block on. Never waits.
    pub fn hold(&self, hold: Hold) {
        self.set_hold(hold);
    }

    /// Fade out as `fade` says (none: not, or no longer). Never waits.
    pub fn fade_out(&self, fade: Option<FadeOut>) {
        self.set_fade_out(fade);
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
        self.manual.apply(block.frames, outputs);
        let live = self.settings.read().live as f32;
        self.trim.apply(live, self.manual.goes_on, block.frames, outputs);
        self.declick(block, inputs, outputs);
        self.fade(block, inputs, outputs);
    }
}

impl StripFaderProcessor {
    /// Faded out for a stop, over the rest; playing again ends it.
    fn fade(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let fade = *self.fade_out.read();
        let Some(out_by) = fade.filter(|_| fade != self.faded) else {
            return;
        };
        let plays = inputs
            .get::<Timeline>(2)
            .is_some_and(|events| events.iter().any(|event| !event.playing));
        if plays && block.end() > out_by.at {
            self.faded = fade;
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let frames = (block.frames as usize).min(out.frames());
        for channel in out.channels_mut() {
            for (k, sample) in channel[..frames].iter_mut().enumerate() {
                *sample *= out_by.gain(block.start + k as u64);
            }
        }
    }

    /// The declick over what [`mix`](Self::mix) wrote: a fade started by an
    /// event on `declick` (or one under way from a block before).
    /// An event with `playing` (a locate) fades out, then in; one without
    /// (play starting: nothing before it) fades in only.
    fn declick(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let starts = inputs
            .get::<Timeline>(2)
            .and_then(|events| events.iter().map(|event| (event.offset, event.playing)).next_back());
        if self.declick.is_none() && starts.is_none() {
            return;
        }
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let frames = (block.frames as usize).min(out.frames());
        for k in 0..frames {
            if let Some((at, out_first)) = starts
                && at == k as u32
            {
                self.declick = Some(if out_first { 0 } else { transport::DECLICK_FRAMES });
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
            let cursors = core::mem::take(&mut self.cursors);
            // What was fading already goes back; what was playing fades out.
            if let Some((older, _, _)) = self.fading.take() {
                self.returns.give(older);
            }
            if !self.heard || (replaced.is_empty() && self.playing.is_empty()) {
                self.returns.give(replaced);
            } else {
                self.fading = Some((replaced, cursors, self.crossfade));
            }
        }
        let mut settings = *self.settings.read();
        let hold = *self.hold.read();
        // A release starts a glide back from what was held.
        for (n, now) in [hold.volume, hold.pan, hold.width].into_iter().enumerate() {
            if let (Held::Value(from), Held::Free) = (self.held[n], now) {
                self.gliding[n] = Some((from, hold.return_frames.max(1)));
            }
            if now != Held::Free {
                self.gliding[n] = None;
            }
            self.held[n] = now;
        }
        let touched = hold.volume != Held::Free
            || hold.pan != Held::Free
            || hold.width != Held::Free
            || hold.mute != Held::Free
            || self.gliding.iter().any(Option::is_some);
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = block.frames as usize;
        self.runs.clear();
        // The timeline is followed whenever it's there, envelopes or not,
        // so the fader knows it's being heard when the first one arrives.
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            let runs = &mut self.runs;
            self.follow.block(timeline, block.frames, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
        // Heard along a timeline: a change from here on fades.
        self.heard = !self.runs.is_empty();
        if self.manual.begin(&self.runs, settings.silent) {
            // Keep mixing through the fade, including envelope changes.
            settings.silent = false;
        }
        if self.runs.is_empty() || (self.playing.is_empty() && self.fading.is_none() && !touched) {
            // A fade has nothing to fade along without a timeline.
            if let Some((older, _, _)) = self.fading.take() {
                self.returns.give(older);
            }
            // Nothing automated (or no timeline): the strip's matrix.
            let gains = Gains::of(settings.matrix());
            match gains.diagonal() {
                // Each side by its own gain, as `track-fader` does.
                Some((left, right)) => {
                    for (n, (out, input)) in out.channels_mut().zip(input.iter_channels()).enumerate() {
                        let gain = if n == 1 { right } else { left };
                        for (out, input) in out.iter_mut().zip(input).take(frames) {
                            *out = input * gain;
                        }
                    }
                }
                None => {
                    for k in 0..frames.min(out.frames()).min(input.frames()) {
                        mix_frame(input, out, k, gains);
                    }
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
            let seconds = position as f64 / self.rate;
            let block_seconds = f64::from(BLOCK_FRAMES) / self.rate;
            let mut values = self.playing.values_at(seconds, block_seconds, &mut self.cursors, hold.mute);
            let mut lanes_settings = settings;
            // A hand's value instead of the envelope (or the setting), a trim
            // on it, or a glide back to it.
            for (n, (slot, neutral)) in [(0_usize, 1.0), (2, 0.0), (5, 1.0)].into_iter().enumerate() {
                // What's heard with no hand on it: the envelope through the
                // strip's own setting, as `mixed` plays them.
                let under = if n == 2 {
                    let knob = if self.playing.width_replaces && self.playing.width.is_some() {
                        1.
                    } else {
                        settings.width
                    };
                    knob * values[slot].unwrap_or(1.)
                } else if n == 0 {
                    self.playing.fader(&settings) * values[slot].unwrap_or(1.0)
                } else {
                    (self.playing.knob(&settings) + values[slot].unwrap_or(0.0)).clamp(-1.0, 1.0)
                };
                let played = match self.held[n] {
                    Held::Value(value) => Some(value),
                    Held::Trim(by) => Some(if n != 1 { under * by } else { (under + by).clamp(-1.0, 1.0) }),
                    Held::Free => match self.gliding[n].as_mut() {
                        Some((from, left)) => {
                            // Never longer than it's to take now: a song left
                            // cuts short the glide of a hand let go before.
                            *left = (*left).min(hold.return_frames.max(1));
                            let f = 1.0 - f64::from(*left) / f64::from(hold.return_frames.max(1));
                            *left -= 1;
                            let value = *from + (under - *from) * f;
                            if *left == 0 {
                                self.gliding[n] = None;
                            }
                            Some(value)
                        }
                        None => None,
                    },
                };
                if let Some(value) = played {
                    values[slot] = Some(value);
                    // What's held is the whole value: the setting under it goes.
                    if n == 2 {
                        lanes_settings.width = neutral;
                    } else if n == 0 {
                        lanes_settings.gain = 1.0;
                    } else {
                        lanes_settings.pan = neutral;
                    }
                }
            }
            let (mut gains, muted) = self.playing.mixed(&lanes_settings, values);
            if let Some((older, cursors, left_frames)) = self.fading.as_mut() {
                let (old, was_muted) = older.gains_at(&settings, seconds, block_seconds, cursors);
                if muted == was_muted {
                    // From the old gains to the new in a straight line.
                    let f = 1.0 - *left_frames as f32 / self.crossfade as f32;
                    gains = old.toward(gains, f);
                }
                *left_frames -= 1;
                if *left_frames == 0
                    && let Some((older, _, _)) = self.fading.take()
                {
                    self.returns.give(older);
                }
            }
            mix_frame(input, out, k, gains);
        }
    }
}

/// Frame `k` of `input` through `gains` into `out`: each output side both
/// inputs (a mono input is both); just its own where the other's share is
/// nothing, so a strip that doesn't mix the sides plays exactly as two gains.
fn mix_frame(input: &AudioBuffer, out: &mut AudioBuffer, k: usize, gains: Gains) {
    let channels = input.channels();
    if channels == 0 {
        return;
    }
    let left = input.channel(0)[k];
    let right = if channels > 1 { input.channel(1)[k] } else { left };
    let (to_left, to_right) = match gains.diagonal() {
        Some((ll, rr)) => (left * ll, right * rr),
        None => (gains.ll * left + gains.lr * right, gains.rl * left + gains.rr * right),
    };
    for (n, out) in out.channels_mut().enumerate() {
        out[k] = if n == 1 { to_right } else { to_left };
    }
}

#[cfg(test)]
mod tests;
