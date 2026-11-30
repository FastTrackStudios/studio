//! Plays one track's audio items, to the sample.
//!
//! A controller/processor pair. The **controller** follows the project:
//! given a track's items, it works out a schedule on the control side
//! (where each item starts and ends in frames, which decoded media it
//! reads from where, its fades and gain) and publishes it as a value. The
//! **processor** plays the latest schedule: it follows the transport's
//! [`Timeline`] port, so it knows where every frame of the block is, and
//! adds each item's samples into its audio output from the exact frame the
//! item starts to the frame before it ends. It never reads the document,
//! never touches a disk (the media is decoded already, shared by `Arc`),
//! and never allocates, frees, locks or waits.
//!
//! An item's level on frame `k` of it is its gain × [`item::fade_level`],
//! worked out in `f64` and applied as `f32`.
//!
//! **Not yet:** a play rate other than 1 (such an item is left silent until
//! `stretch`, step 7); declicking when the playhead jumps into an item; a
//! pre-filled ring for media too long to hold decoded (`sample-stream`).

use std::sync::Arc;

use audio::{Audio, AudioBuffer};
use audio_item::{AudioItem, ChannelMode, KIND};
use item::{Item, ItemPlayer, KindPlayer, Song, fade_level};
use media::{Decoded, MediaStore, MediaStoreRef};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate, Seconds};
use transport::{Follow, Run, Timeline};

/// One item, as the processor plays it: frames on the timeline at the
/// engine's rate.
#[derive(Debug, Clone)]
pub struct Clip {
    /// Its first frame on the timeline.
    pub start: i64,
    /// How many frames it lasts.
    pub length: i64,
    /// Where in the media its first frame is.
    pub from: i64,
    pub fade_in: i64,
    pub fade_out: i64,
    pub gain: f64,
    pub channels: ChannelMode,
    pub media: Arc<Decoded>,
}

impl Clip {
    /// Frame `at` of the media, as (left, right).
    fn sample(&self, at: usize) -> (f32, f32) {
        let media = &self.media;
        let channel = |n: usize| media.channel(n).get(at).copied().unwrap_or(0.0);
        let count = media.channel_count();
        match self.channels {
            ChannelMode::Normal if count > 1 => (channel(0), channel(1)),
            ChannelMode::Normal | ChannelMode::Left => (channel(0), channel(0)),
            ChannelMode::Right => {
                let right = channel(count.min(2) - 1);
                (right, right)
            }
            ChannelMode::Mono => {
                let sum: f32 = (0..count).map(channel).sum();
                let mono = sum / count.max(1) as f32;
                (mono, mono)
            }
        }
    }

    /// Add the part of the clip inside `run` into `out`.
    fn play(&self, run: &Run, out: &mut AudioBuffer) -> bool {
        let run_start = run.position.0;
        let (from, until) = (
            run_start.max(self.start),
            (run_start + i64::from(run.frames)).min(self.start + self.length),
        );
        for at in from..until {
            let k = at - self.start;
            let Ok(source) = usize::try_from(self.from + k) else { continue };
            if source >= self.media.frames() {
                break; // past the end of its media: silence
            }
            let level = (self.gain * fade_level(k, self.length, self.fade_in, self.fade_out)) as f32;
            let (left, right) = self.sample(source);
            let frame = run.offset as usize + (at - run_start) as usize;
            if let Some(out) = out.channel_mut(0).get_mut(frame) {
                *out += left * level;
            }
            if let Some(out) = out.channel_mut(1).get_mut(frame) {
                *out += right * level;
            }
        }
        from < until
    }
}

/// The audio items of one track, played.
#[architect::processor(name = "audio items")]
pub struct AudioItemPlayer {
    /// What to play: published by the controller, read by the processor.
    #[value]
    #[init(Vec::new())]
    schedule: Vec<Clip>,
    /// Where the transport was, carried from block to block.
    #[init(Follow::default())]
    follow: Follow,
    /// How many items sounded in the last block.
    #[measure]
    pub sounding: u32,
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Audio>("out")];

impl Processor for AudioItemPlayerProcessor {
    fn name(&self) -> &'static str {
        "audio items"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let clips: &[Clip] = self.schedule.read();
        let mut sounding = 0;
        self.follow.block(timeline, block.frames, |run| {
            if run.playing {
                sounding += clips.iter().filter(|clip| clip.play(&run, out)).count() as u32;
            }
        });
        self.sounding.set(sounding);
    }
}

impl AudioItemPlayerController {
    /// Play `clips` from the next block on. Never waits; the clips it
    /// replaces are freed here, on the control side.
    pub fn play(&self, clips: impl IntoIterator<Item = Clip>) {
        self.set_schedule_with(|schedule| {
            schedule.clear();
            schedule.extend(clips);
        });
    }
}

/// An audio item as a clip at `rate`, if it plays: an audio item, not
/// muted, at rate 1, whose media `media` holds.
pub fn clip(item: &Item, rate: SampleRate, media: impl Fn(&AudioItem) -> Option<Arc<Decoded>>) -> Option<Clip> {
    if item.kind != KIND || item.muted || item.rate != 1.0 {
        return None;
    }
    let audio = AudioItem::from_data(&item.data)?;
    let frames = |seconds: f64| rate.samples(Seconds(seconds)).0;
    let start = frames(item.position);
    Some(Clip {
        start,
        length: frames(item.end()) - start,
        from: frames(item.offset),
        fade_in: frames(item.fade_in.seconds),
        fade_out: frames(item.fade_out.seconds),
        gain: audio.gain,
        channels: audio.channels,
        media: media(&audio)?,
    })
}

/// The audio kind's player part, registered in the engine's
/// [`item::ItemKinds`]: makes a player per track, loading media through
/// the store as items need it.
pub struct AudioItems {
    pub media: MediaStoreRef,
    pub rate: SampleRate,
}

impl KindPlayer for AudioItems {
    fn kind(&self) -> &'static str {
        KIND
    }

    /// Sound, into its track's fader.
    fn outputs(&self) -> &'static [Port] {
        &PORTS[1..]
    }

    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        let (controller, processor) = AudioItemPlayer::pair();
        let follower = Follower {
            controller,
            media: self.media.clone(),
            rate: self.rate,
        };
        (Box::new(processor), Box::new(follower))
    }
}

/// Follows one track's audio items.
struct Follower {
    controller: AudioItemPlayerController,
    media: MediaStoreRef,
    rate: SampleRate,
}

impl ItemPlayer for Follower {
    /// Audio plays in seconds at rate 1, so the song's tempo isn't needed yet.
    fn follow(&self, items: &[&Item], _: &Song<'_>) {
        let media = |audio: &AudioItem| {
            // Loaded here, on the control side; loading again is free. Media
            // that can't be loaded leaves its item silent.
            self.media.load(audio.source.clone()).ok()?;
            self.media.audio(audio.source.clone())
        };
        let clips: Vec<Clip> = items.iter().filter_map(|item| clip(item, self.rate, media)).collect();
        self.controller.play(clips);
    }
}
