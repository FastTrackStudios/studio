//! One layer on the real-time side: its sampler, what it is about to play,
//! and its way to the outputs.

use audio::Audio;
use midi::Turn;
use processor::Outputs;
use sampler_bank::SamplerBlock;
use sampler_dsp::engine::voice::{StrikeShape, Voice};

use crate::{
    CUT,
    load::Sound,
    plan::{LayerPlan, MicPlan},
    tone::{Side, Tone},
};

/// How many messages one layer can have waiting. They wait 100 ms at most
/// (the earliest layer against the latest), so this is 2 560 a second.
const WAITING: usize = 256;

/// How many of those a wheel or a pedal leaves free: a flood of them never
/// costs a strike, or the release of a key.
const FOR_KEYS: usize = 64;

/// How long a level takes to where it is set, in frames.
const GLIDE: u32 = 256;

/// How many finished voices a layer keeps between blocks: as many as its
/// voice pool holds, so all of them may end in one block.
const KEPT: usize = 224;

/// What a layer does at some frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum What {
    /// `struck` is the key that was struck; `sound` says what it plays.
    Strike {
        struck: u8,
        velocity: u8,
        sound: u16,
        gain: f32,
        /// As this layer hears it.
        turn: Option<Turn>,
    },
    Release {
        struck: u8,
        velocity: u8,
    },
    Cut,
    Control([u8; 3]),
}

/// A key that is down.
#[derive(Debug, Clone, Copy)]
struct Held {
    /// The key it plays in the pack.
    plays: u8,
    gain: f32,
}

pub(crate) struct Slot {
    block: SamplerBlock,
    /// What each of its part's hits plays, in the part's order.
    sounds: Vec<Sound>,
    /// In the order it happens.
    waiting: Vec<(u64, What)>,
    held: [Option<Held>; 128],
    /// When each key's last strike plays: a release never overtakes it.
    struck_at: [u64; 128],
    /// One a mic, interleaved stereo, with room for the longest block.
    sound: Vec<Vec<f32>>,
    mics: Vec<Mic>,
    shift: i32,
    skip_seconds: f64,
    end: Option<(usize, usize)>,
    tune_semitones: f32,
    /// Nothing set yet: its first settings hold at once.
    fresh: bool,
}

impl Slot {
    pub(crate) fn new(mut block: SamplerBlock, sounds: Vec<Sound>, max_frames: u32, rate: f64) -> Slot {
        block.keep_finished_voices(KEPT);
        let mics = block.mics().len().max(1);
        Slot {
            block,
            sounds,
            waiting: Vec::with_capacity(WAITING),
            held: [None; 128],
            struck_at: [0; 128],
            // Each made here: a clone of an empty `Vec` has no room.
            sound: (0..mics).map(|_| Vec::with_capacity(max_frames as usize * 2)).collect(),
            mics: std::iter::repeat_with(|| Mic::new(rate)).take(mics).collect(),
            shift: 0,
            skip_seconds: 0.0,
            end: None,
            tune_semitones: 0.0,
            fresh: true,
        }
    }

    /// Play as `layer` says from here on.
    pub(crate) fn follow(&mut self, layer: &LayerPlan) {
        self.shift = layer.shift;
        self.skip_seconds = layer.skip_seconds;
        self.end = layer.end;
        if self.tune_semitones != layer.tune_semitones {
            self.tune_semitones = layer.tune_semitones;
            self.block.set_tune(layer.tune_semitones, 0.0);
        }
        for (mic, plan) in self.mics.iter_mut().zip(&layer.mics) {
            mic.low.set(layer.low_cut_hz, self.fresh);
            mic.high.set(layer.high_cut_hz, self.fresh);
            mic.go(*plan, self.fresh);
        }
        self.fresh = false;
    }

    /// Fade out: another sound has its seat now.
    pub(crate) fn leave(&mut self, frames: usize) {
        self.waiting.clear();
        self.block.fade_sounding(frames);
    }

    /// Take over what `old`, which had this seat, was about to play.
    pub(crate) fn take_waiting(&mut self, old: &mut Slot) {
        std::mem::swap(&mut self.waiting, &mut old.waiting);
        self.struck_at = old.struck_at;
    }

    /// Do `what`, asked for at `at`, when it is this layer's time.
    pub(crate) fn wait(&mut self, at: u64, lead: u32, what: What) {
        let at = at.saturating_add_signed(i64::from(lead) + i64::from(self.shift));
        if let What::Strike { struck, .. } = what
            && let Some(struck_at) = self.struck_at.get_mut(usize::from(struck))
        {
            *struck_at = at;
        }
        self.wait_until(at, what);
    }

    pub(crate) fn wait_release(&mut self, at: u64, lead: u32, struck: u8, velocity: u8) {
        let at = at.saturating_add_signed(i64::from(lead) + i64::from(self.shift));
        let struck_at = self.struck_at.get(usize::from(struck)).copied().unwrap_or(0);
        self.wait_until(at.max(struck_at), What::Release { struck, velocity });
    }

    fn wait_until(&mut self, at: u64, what: What) {
        let kept = if matches!(what, What::Control(_)) { FOR_KEYS } else { 0 };
        if self.waiting.len() + kept < self.waiting.capacity() {
            let place = self.waiting.partition_point(|(other, _)| *other <= at);
            self.waiting.insert(place, (at, what));
        }
    }

    /// Where a controller is already, with no sound of its own.
    pub(crate) fn told(&mut self, controller: u8, value: u8) {
        self.block.told_cc(controller, value);
    }

    pub(crate) fn take_finished(&mut self, give: &mut impl FnMut(Voice)) {
        self.block.take_finished_voices(give);
    }

    /// Add this layer's next `frames` frames, the first at `now`.
    pub(crate) fn render(&mut self, now: u64, frames: usize, outputs: &mut Outputs<'_>) {
        let mut from = 0;
        while from < frames {
            let here = now + from as u64;
            while let Some((_, what)) = self.waiting.first().copied().filter(|(at, _)| *at <= here) {
                self.waiting.remove(0);
                self.act(what);
            }
            let to = self.waiting.first().map_or(frames, |(at, _)| frames.min((at - now) as usize));
            self.sound_out(from, to, outputs);
            from = to;
        }
    }

    fn act(&mut self, what: What) {
        match what {
            What::Strike {
                struck,
                velocity,
                sound,
                gain,
                turn,
            } => {
                let Some(sound) = self.sounds.get_mut(usize::from(sound)) else {
                    return;
                };
                let plays = sound.key.unwrap_or(struck);
                self.block.shape_strikes(Some(StrikeShape {
                    gain,
                    skip_seconds: self.skip_seconds,
                    end: self.end,
                }));
                self.block.give_turn(turn);
                self.block.note_on_routed(plays, velocity, &mut sound.named);
                if let Some(held) = self.held.get_mut(usize::from(struck)) {
                    *held = Some(Held { plays, gain });
                }
            }
            What::Release { struck, velocity } => {
                let Some(held) = self.held.get_mut(usize::from(struck)).and_then(Option::take) else {
                    return;
                };
                // A recorded release starts now, at its strike's level.
                self.block.shape_strikes(Some(StrikeShape {
                    gain: held.gain,
                    skip_seconds: 0.0,
                    end: None,
                }));
                self.block.note_off_with_velocity(held.plays, velocity);
            }
            What::Cut => self.block.fade_sounding(CUT),
            What::Control(message) => self.control(message),
        }
    }

    pub(crate) fn control(&mut self, [status, data1, data2]: [u8; 3]) {
        match status & 0xf0 {
            0xb0 => self.block.cc(data1, data2),
            0xd0 => self.block.channel_aftertouch(data1),
            0xe0 => self.block.pitch_bend(u16::from(data2 & 0x7f) << 7 | u16::from(data1 & 0x7f)),
            0xa0 => {
                if let Some(held) = self.held.get(usize::from(data1)).copied().flatten() {
                    self.block.poly_aftertouch(held.plays, data2);
                }
            }
            _ => {}
        }
    }

    fn sound_out(&mut self, from: usize, to: usize, outputs: &mut Outputs<'_>) {
        for mic in &mut self.sound {
            // Within its capacity: `process` never asks for more than the
            // longest block.
            mic.clear();
            mic.resize((to - from) * 2, 0.0);
        }
        self.block.render_multi(&mut self.sound);
        for (mic, sound) in self.mics.iter_mut().zip(&mut self.sound) {
            mic.low.run(sound);
            mic.high.run(sound);
            mic.add(sound, from, outputs);
        }
    }
}

/// One mic's way out.
struct Mic {
    low: Tone,
    high: Tone,
    gain: [f32; 2],
    output: usize,
    to: MicPlan,
    /// The gain `gain` is gliding to, and how many frames are left.
    towards: [f32; 2],
    left: u32,
}

impl Mic {
    fn new(rate: f64) -> Mic {
        let silent = MicPlan { gain: [0.0; 2], output: 0 };
        Mic {
            low: Tone::new(Side::Low, rate),
            high: Tone::new(Side::High, rate),
            gain: silent.gain,
            output: silent.output,
            to: silent,
            towards: silent.gain,
            left: 0,
        }
    }

    /// Go to `plan`: to another output by way of silence.
    fn go(&mut self, plan: MicPlan, at_once: bool) {
        if at_once {
            *self = Mic {
                gain: plan.gain,
                output: plan.output,
                to: plan,
                towards: plan.gain,
                left: 0,
                low: std::mem::replace(&mut self.low, Tone::new(Side::Low, 1.0)),
                high: std::mem::replace(&mut self.high, Tone::new(Side::High, 1.0)),
            };
        } else if self.to != plan {
            self.to = plan;
            self.towards = if plan.output == self.output { plan.gain } else { [0.0; 2] };
            self.left = GLIDE;
        }
    }

    /// Add `sound`, interleaved stereo, to its output from frame `at` on.
    fn add(&mut self, sound: &[f32], at: usize, outputs: &mut Outputs<'_>) {
        let (mut at, mut rest) = (at, sound);
        while !rest.is_empty() {
            let frames = if self.left > 0 {
                (self.left as usize).min(rest.len() / 2)
            } else {
                rest.len() / 2
            };
            let (now, later) = rest.split_at(frames * 2);
            let step: [f32; 2] = std::array::from_fn(|side| (self.towards[side] - self.gain[side]) / self.left.max(1) as f32);
            if let Some(out) = outputs.get_mut::<Audio>(self.output) {
                for side in 0..out.channels().min(2) {
                    let Some(channel) = out.channel_mut(side).get_mut(at..at + frames) else {
                        continue;
                    };
                    let mut gain = self.gain[side];
                    for (sample, frame) in channel.iter_mut().zip(now.as_chunks::<2>().0) {
                        gain += step[side];
                        *sample += frame[side] * gain;
                    }
                }
            }
            self.moved_on(frames as u32, step);
            (at, rest) = (at + frames, later);
        }
    }

    /// `frames` of a glide are done: at its end the gain is exactly what
    /// was asked for, and a mic on its way to another output is there.
    fn moved_on(&mut self, frames: u32, step: [f32; 2]) {
        if self.left == 0 {
            return;
        }
        self.left -= frames;
        self.gain = std::array::from_fn(|side| self.gain[side] + step[side] * frames as f32);
        if self.left == 0 {
            self.gain = self.towards;
            if self.output != self.to.output {
                self.output = self.to.output;
                self.towards = self.to.gain;
                self.left = GLIDE;
            }
        }
    }
}
