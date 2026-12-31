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
//! never touches a disk (the media is decoded already, shared by `Arc`, or
//! a [`media::Window`] a reader thread keeps filled), and never allocates,
//! frees, locks or waits (but rendering offline, where a
//! [waiting](media::Window::waiting) window waits for frames its reader
//! hasn't read yet, so the render comes out the same however fast the disk
//! is).
//!
//! A streamed clip says where it reads every block, playing or not (its
//! first frame while the playhead is before it), so the reader fills there.
//! A block whose frames aren't read yet plays that clip as silence and
//! counts an underrun on its window.
//!
//! An item's level on frame `k` of it is its gain × [`item::fade_level`],
//! worked out in `f64` and applied as `f32`: after the warp, on the item's
//! own frames, as old Studio applied fades (`render/item_mix.rs:174` at
//! `6985ad98f`).
//!
//! **What frame of its media an item frame plays** is the item's warp
//! ([`warp`]: its offset, rate, stretch markers, reverse; its media read
//! again from the start past its end when it loops), and how it's read
//! ([`How`]):
//! - **straight**: at rate 1, unwarped, unshifted: frame for frame;
//! - **varispeed**: a rate (or stretch markers) without preserved pitch,
//!   or a reversed or looped item at rate 1: the warp's frames read by
//!   linear interpolation, pitch moving with speed like tape (old Studio's
//!   reading of every item, `render/item_mix.rs:118`);
//! - **vocoder** ([`voice`]): a rate or stretch markers with preserved
//!   pitch, or any pitch shift: `stretch_dsp`'s phase vocoder, which
//!   reads the media where the warp says and adds no latency. Old Studio
//!   played a preserved-pitch rate as varispeed and a pitch shift by
//!   playing faster (its length and timing changed with it): faults, not
//!   copied.
//!
//! A streamed clip's window is opened the clip's way ([`media::Way`]): a
//! reversed one reads ahead downward, a looping one reads on across the
//! seam from the media's start, its positions unwrapped (the window wraps
//! them), so what the player wants and reads is the warp's position as it
//! is.
//!
//! **An item's envelopes** ([`item::ItemCurves`], given with the song) are
//! applied after the warp on every frame of it, as old Studio applied its
//! take envelopes (`render/item_mix.rs:70`–`:170`): its volume times its
//! playing take's, a mute over 0.5 silencing it, its pan by the balance law
//! (`mixer::balance`, the faders'); a pitch envelope plays it through the
//! vocoder, its value read at the start of each 256-frame chunk (the
//! vocoder takes a new transposition from its next hop in any case). Old
//! Studio played a pitch envelope as a rate (its timing moved with it): a
//! fault, not copied.
//!
//! **At a play rate other than 1** (varispeed, following an outside
//! player): the clips are rendered a sample a frame as above, a little
//! ahead, and read between their samples by a windowed sinc
//! ([`varispeed`]).
//!
//! **Pitch kept** ([`KeepPitch`], on while the transport follows an
//! outside player): a play rate other than 1 is a correction, never heard
//! as pitch. The clips are rendered as at rate 1 and played a sample a
//! frame, spliced to keep up ([`History::play_kept`]); a person's own
//! varispeed (not following) plays as above, pitch with speed. With the
//! transport's preserve-pitch switch on ([`KeepPitch::stretch`]) a rate
//! too far from 1 to splice is stretched ([`paced`]).
//!
//! **Not yet:** declicking when the playhead jumps into an item.

mod gap;
pub mod glue;
use gap::Scheduled;
pub mod paced;
mod shared;
mod tuned;
pub mod varispeed;
pub mod voice;
pub mod warp;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};

use audio::{Audio, AudioBuffer};
use audio_item::{AudioItem, ChannelMode, KIND};
use item::{Fade, FadeFrames, Item, ItemId, ItemPlayer, KindData, KindPlayer, Song};
use media::{Decoded, MediaId, MediaStore, MediaStoreRef, Source, Window};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate, Seconds};
use transport::{Follow, Run, Timeline};
use vocal_tuning::{Tuner as _, TunerRef, Tuning};

pub use crate::tuned::{Room, Tuned};
use crate::{shared::Shared, tuned::Raw, varispeed::History, voice::Voice, warp::Warp};

/// An item's envelopes as one clip of it plays them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Curves {
    /// Seconds into the item's envelopes at the clip's first frame.
    pub shift: f64,
    /// Seconds a frame.
    pub per_frame: f64,
    pub volume: Vec<curve::Point>,
    pub volume_scaling: curve::Scaling,
    /// Its playing take's volume.
    pub take: Vec<curve::Point>,
    pub take_scaling: curve::Scaling,
    pub mute: Vec<curve::Point>,
    pub pan: Vec<curve::Point>,
    /// Where each envelope was last read (volume, take, mute, pan): read
    /// frame after frame, a cursor steps instead of searching.
    pub walk: Walk,
}

/// Cursors over a clip's envelopes, kept beside them. Where they are is
/// not what the curves are: two `Curves` with the same points are equal
/// wherever their cursors stand.
#[derive(Debug, Default)]
pub struct Walk([std::sync::atomic::AtomicUsize; 4]);

impl Clone for Walk {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl PartialEq for Walk {
    fn eq(&self, _: &Walk) -> bool {
        true
    }
}

impl Walk {
    fn value(&self, n: usize, points: &[curve::Point], at: f64) -> Option<f64> {
        // A hint, never a dependency between render blocks. A restored
        // schedule can keep it even after a seek or a loop wrap.
        if points.is_empty() {
            return None;
        }
        let mut cursor = curve::Cursor::from_segment(self.0[n].load(Ordering::Relaxed));
        let value = cursor.value(points, at);
        self.0[n].store(cursor.segment(), Ordering::Relaxed);
        value
    }
}

impl Curves {
    /// `item`'s envelopes for a clip of it starting at its own position,
    /// at `per_second` frames a second; none when it has none.
    pub fn of(item: &Item, curves: &item::ItemCurves, per_second: f64) -> Option<Curves> {
        let (take, take_scaling) = curves
            .take_at(item.position + 1e-9)
            .map(|take| (take.volume.clone(), take.scaling))
            .unwrap_or_default();
        let made = Curves {
            shift: item.position - curves.origin,
            per_frame: 1.0 / per_second,
            volume: curves.volume.clone(),
            volume_scaling: curves.volume_scaling,
            take,
            take_scaling,
            mute: curves.mute.clone(),
            pan: curves.pan.clone(),
            walk: Walk::default(),
        };
        (!(made.volume.is_empty() && made.take.is_empty() && made.mute.is_empty() && made.pan.is_empty())).then_some(made)
    }

    /// The gain on each side at clip frame `k`: volume × take volume,
    /// nothing while muted, through the balance of `pan` (the item's own)
    /// plus its pan envelope's. Each envelope read through its cursor:
    /// exactly what `curve::value_at` gives.
    pub fn gains(&self, k: i64, pan: f64) -> (f64, f64) {
        let at = self.shift + k as f64 * self.per_frame;
        let value = |n: usize, points: &[curve::Point], rest: f64| self.walk.value(n, points, at).unwrap_or(rest);
        if value(2, &self.mute, 0.0) > 0.5 {
            return (0.0, 0.0);
        }
        let gain = |n: usize, points: &[curve::Point], scaling: curve::Scaling| {
            self.walk.value(n, points, at).map_or(1.0, |value| scaling.gain(value))
        };
        let gain = gain(0, &self.volume, self.volume_scaling) * gain(1, &self.take, self.take_scaling);
        let (left, right) = mixer::balance(pan + value(3, &self.pan, 0.0));
        (gain * left, gain * right)
    }
}

/// How a clip's media is read: see the module's notes.
#[derive(Debug, Clone)]
pub enum How {
    Straight,
    Varispeed(Warp),
    Vocoder(Arc<Voice>),
}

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
    pub fade_in: FadeFrames,
    pub fade_out: FadeFrames,
    /// Where its fades start and end, as REAPER places them on an item
    /// that doesn't start or end on a frame.
    pub fade_edges: item::FadeEdges,
    pub gain: f64,
    /// Its own pan ([`AudioItem::pan`]), through the mixer's balance.
    pub pan: f64,
    pub channels: ChannelMode,
    pub media: Source,
    /// What its voice keeps in phase with, and how many frames later in it
    /// what is heard with a frame of [`Clip::media`] is.
    pub guide: Option<(Source, i64)>,
    pub how: How,
    /// Its media starts again where it runs out.
    pub looped: bool,
    /// Its envelopes, if it has any.
    pub curves: Option<Curves>,
    /// Its recording's notes tuned, if any are.
    pub tuned: Option<Tuned>,
}

/// A clip's media, as the reading paths read it.
enum Media<'a> {
    Resident(&'a Decoded),
    /// Frames of a window already checked to be there.
    Window(&'a media::Reading<'a>, usize, usize),
    /// Tuned frames of a recording this many frames and channels.
    Tuned(&'a tuned::Held, usize, usize),
}

impl Media<'_> {
    /// Where content position `at` of `clip` is read: wrapped by the clip
    /// when resident and looped; a window's positions are as they play.
    fn locate(&self, clip: &Clip, at: i64) -> Option<i64> {
        match self {
            Media::Resident(media) => clip.wrapped(at, media.frames() as i64),
            Media::Window(_, frames, _) | Media::Tuned(_, frames, _) => {
                if clip.looped {
                    (at >= 0).then_some(at)
                } else {
                    (0..*frames as i64).contains(&at).then_some(at)
                }
            }
        }
    }

    fn frames(&self) -> usize {
        match self {
            Media::Resident(media) => media.frames(),
            Media::Window(_, frames, _) | Media::Tuned(_, frames, _) => *frames,
        }
    }

    fn channel_count(&self) -> usize {
        match self {
            Media::Resident(media) => media.channel_count(),
            Media::Window(_, _, count) | Media::Tuned(_, _, count) => *count,
        }
    }

    fn get(&self, frame: usize, channel: usize) -> f32 {
        match self {
            Media::Resident(media) => media.channel(channel).get(frame).copied().unwrap_or(0.0),
            Media::Window(reading, _, _) => reading.sample(frame as u64, channel),
            Media::Tuned(held, _, _) => held.get(frame as i64, channel),
        }
    }
}

/// Where a voice's frames come from.
enum Feed<'a> {
    Resident(&'a Decoded),
    /// A window, read a request at a time: what the last request found.
    Streamed {
        window: &'a Window,
        reading: Option<media::Reading<'a>>,
    },
    /// Tuned, a request at a time.
    Tuned {
        raw: Raw<'a>,
        take: &'a dyn vocal_tuning::TunedTake,
        held: std::sync::MutexGuard<'a, tuned::Held>,
    },
}

/// A clip's frames as its voice reads them: by content frame, looped or
/// silent outside its media; a reversed clip's silent above its first
/// frame too unless it loops (the vocoder reads half a frame or more
/// around where it plays, and that isn't in its window).
struct ClipFrames<'a> {
    clip: &'a Clip,
    feed: Feed<'a>,
    /// The guide's, if the clip has one.
    guide: Option<(Feed<'a>, i64)>,
}

impl<'a> ClipFrames<'a> {
    fn of(clip: &'a Clip, feed: Feed<'a>) -> ClipFrames<'a> {
        let guide = clip.guide.as_ref().map(|(source, later)| {
            let feed = match source {
                Source::Resident(media) => Feed::Resident(media),
                Source::Streamed(window) => Feed::Streamed { window, reading: None },
            };
            (feed, *later)
        });
        ClipFrames { clip, feed, guide }
    }

    /// The content frames a voice may read: all of the recording, what
    /// leads up to the clip's first frame too (none of it plays, but a
    /// vocoder started on silence hears an edge there and rings with it: a
    /// click a few milliseconds in). A reversed clip's from its first frame
    /// down, for its window holds nothing above it.
    fn bounds(&self) -> (i64, i64) {
        let reversed = matches!(&self.clip.how, How::Vocoder(voice) if voice.warp.reversed.is_some());
        match (self.clip.looped, reversed) {
            (true, _) => (i64::MIN, i64::MAX),
            (false, true) => (i64::MIN, self.clip.from),
            (false, false) => (0, i64::MAX),
        }
    }

    /// The window's last reading checked: counted as missed if it was
    /// rewritten under it.
    fn finish(&mut self) {
        self.feed.finish();
        if let Some((feed, _)) = &mut self.guide {
            feed.finish();
        }
    }
}

impl Feed<'_> {
    fn finish(&mut self) {
        if let Feed::Streamed { window, reading } = self
            && let Some(reading) = reading.take()
            && !reading.kept()
        {
            window.missed();
        }
    }
}

impl voice::Frames for ClipFrames<'_> {
    fn guided(&self) -> bool {
        self.guide.is_some()
    }

    fn prepare_guide(&mut self, from: i64, until: i64) -> bool {
        let (floor, _) = self.bounds();
        let Some((feed, later)) = &mut self.guide else { return false };
        feed.finish();
        if let Feed::Streamed { window, reading } = feed {
            let (from, until) = (from.max(floor).saturating_add(*later).max(0), until.saturating_add(*later));
            if from < until {
                *reading = window.read_waiting(from as u64, until as u64);
                if reading.is_none() {
                    window.missed();
                    return false;
                }
            }
        }
        true
    }

    fn guide_frame(&mut self, at: i64) -> f32 {
        let (floor, ceiling) = self.bounds();
        let Some((feed, later)) = &self.guide else { return 0.0 };
        if at < floor || at > ceiling {
            return 0.0;
        }
        let Ok(at) = usize::try_from(at.saturating_add(*later)) else {
            return 0.0;
        };
        match feed {
            Feed::Resident(media) => (0..media.channel_count()).filter_map(|n| media.channel(n).get(at)).sum(),
            Feed::Streamed {
                window,
                reading: Some(reading),
            } if at < window.frames() => (0..window.channel_count()).map(|n| reading.sample(at as u64, n)).sum(),
            // A guide is never tuned.
            Feed::Streamed { .. } | Feed::Tuned { .. } => 0.0,
        }
    }

    fn prepare(&mut self, from: i64, until: i64) {
        self.feed.finish();
        let (floor, ceiling) = self.bounds();
        let (from, until) = (from.max(floor), until.min(ceiling.saturating_add(1)));
        match &mut self.feed {
            Feed::Resident(_) => {}
            Feed::Streamed { window, reading } => {
                let from = from.max(0);
                if from < until {
                    // Offline, a waiting window waits for its frames (Window::read_waiting).
                    *reading = window.read_waiting(from as u64, until as u64);
                    if reading.is_none() {
                        window.missed();
                    }
                }
            }
            Feed::Tuned { raw, take, held } => {
                if from < until {
                    held.fill(*take, *raw, self.clip.looped, (from, until));
                }
            }
        }
    }

    fn frame(&mut self, at: i64) -> (f32, f32) {
        let (floor, ceiling) = self.bounds();
        if at < floor || at > ceiling {
            return (0.0, 0.0);
        }
        match &self.feed {
            Feed::Resident(media) => {
                let Some(at) = self.clip.wrapped(at, media.frames() as i64) else {
                    return (0.0, 0.0);
                };
                self.clip
                    .sample(media.channel_count(), |n| media.channel(n).get(at as usize).copied().unwrap_or(0.0))
            }
            Feed::Streamed { window, reading } => {
                let Some(reading) = reading else { return (0.0, 0.0) };
                let inside = if self.clip.looped {
                    at >= 0
                } else {
                    (0..window.frames() as i64).contains(&at)
                };
                if !inside {
                    return (0.0, 0.0);
                }
                self.clip.sample(window.channel_count(), |n| reading.sample(at as u64, n))
            }
            Feed::Tuned { raw, held, .. } => self.clip.sample(tuned::channels(raw.channel_count()), |n| held.get(at, n)),
        }
    }
}

impl Clip {
    /// A frame of the media as (left, right), its channels read by `channel`.
    fn sample(&self, count: usize, channel: impl Fn(usize) -> f32) -> (f32, f32) {
        match self.channels {
            ChannelMode::Normal if count > 1 => (channel(0), channel(1)),
            ChannelMode::Normal | ChannelMode::Left => {
                let left = channel(0);
                (left, left)
            }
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

    /// The timeline frames of `run` the clip covers.
    fn span(&self, run: &Run) -> (i64, i64) {
        let run_start = run.position.0;
        (
            run_start.max(self.start),
            (run_start + i64::from(run.frames)).min(self.start + self.length),
        )
    }

    /// A streamed clip tells its window where it reads from: the frame
    /// under the playhead, or its first while the playhead is before it.
    ///
    /// Clips that play a file on from each other share its window
    /// ([`Window::offer`]; which do: [`shared`]): the one under the
    /// playhead, or else the next to start, decides where it reads; `pass`
    /// numbers this pass over the clips.
    fn want(&self, run: &Run, pass: u64) {
        if run.position.0 >= self.start + self.length {
            return;
        }
        let k = (run.position.0 - self.start).max(0);
        let distance = u64::try_from(self.start - run.position.0).unwrap_or(0);
        let at = match &self.how {
            How::Straight => self.from + k,
            How::Varispeed(warp) => warp.at(k as f64).floor() as i64,
            How::Vocoder(voice) => voice.reads_from(k as f64),
        };
        if let Source::Streamed(window) = &self.media
            && let Ok(at) = u64::try_from(read_on_from(self.tuned.as_ref(), at, window.way(), window.frames()))
        {
            window.offer(pass, distance, at);
        }
        // Its guide is read beside it, from a window of its own.
        if let Some((Source::Streamed(window), later)) = &self.guide {
            window.offer(pass, distance, u64::try_from(at.saturating_add(*later)).unwrap_or(0));
        }
    }

    /// Content frame `at` of media `frames` long, wrapped when it loops;
    /// none outside it.
    fn wrapped(&self, at: i64, frames: i64) -> Option<i64> {
        if frames <= 0 {
            return None;
        }
        if self.looped {
            return Some(at.rem_euclid(frames));
        }
        (0..frames).contains(&at).then_some(at)
    }

    /// The content frames item frames `from..until` read (inclusive of the
    /// next one, for interpolation), forward: what a window must hold.
    fn reads(&self, (from, until): (i64, i64)) -> (i64, i64) {
        let (a, b) = match &self.how {
            How::Straight => ((self.from + from) as f64, (self.from + until) as f64),
            How::Varispeed(warp) => (warp.at(from as f64), warp.at((until - 1) as f64) + 1.0),
            // Not asked: the vocoder asks its window a read at a time.
            How::Vocoder(voice) => (voice.warp.at(from as f64), voice.warp.at(from as f64)),
        };
        (a.min(b).floor().max(0.0) as i64, a.max(b).ceil() as i64 + 1)
    }

    /// Add the part of the clip inside `run` into `out`.
    fn play(&self, run: &Run, out: &mut AudioBuffer) -> bool {
        let (from, until) = self.span(run);
        if from >= until {
            return false;
        }
        let k = (from - self.start, until - self.start);
        if let Some(tuned) = &self.tuned
            && let Some(held) = tuned.room.take()
        {
            self.play_tuned(run, out, k, tuned, held);
            return true;
        }
        match (&self.media, &self.how) {
            (Source::Resident(media), _) => self.read(run, out, k, Media::Resident(media)),
            (Source::Streamed(window), How::Vocoder(voice)) => {
                let mut frames = ClipFrames::of(self, Feed::Streamed { window, reading: None });
                self.vocode(run, out, k, voice, &mut frames);
                frames.finish();
            }
            (Source::Streamed(window), _) => {
                let (lo, hi) = self.reads(k);
                let source = |at: i64| u64::try_from(at).unwrap_or(0);
                // Offline, a waiting window waits for its frames (Window::read_waiting).
                let Some(reading) = window.read_waiting(source(lo), source(hi)) else {
                    window.missed();
                    return true;
                };
                self.read(run, out, k, Media::Window(&reading, window.frames(), window.channel_count()));
                if !reading.kept() {
                    // Rewritten under it: the reader got that far ahead, which it
                    // doesn't, or the playhead jumped. Counted, not undone.
                    window.missed();
                }
            }
        }
        true
    }

    /// Item frames `from..until` of the clip, its recording tuned.
    fn play_tuned<'a>(
        &'a self,
        run: &Run,
        out: &mut AudioBuffer,
        (from, until): (i64, i64),
        tuned: &'a Tuned,
        mut held: std::sync::MutexGuard<'a, tuned::Held>,
    ) {
        let raw = match &self.media {
            Source::Resident(media) => Raw::Resident(media),
            Source::Streamed(window) => Raw::Window(window),
        };
        if let How::Vocoder(voice) = &self.how {
            let feed = Feed::Tuned {
                raw,
                take: &*tuned.take,
                held,
            };
            // By its own sound, never a guide's: the guide isn't sung at the
            // pitches this is.
            return self.vocode(
                run,
                out,
                (from, until),
                voice,
                &mut ClipFrames {
                    clip: self,
                    feed,
                    guide: None,
                },
            );
        }
        let mut k = from;
        while k < until {
            let end = (k + tuned::STRETCH).min(until);
            let reads = self.reads((k, end));
            // Silent only past any rate a voice is played at.
            if held.fill(&*tuned.take, raw, self.looped, reads) {
                self.read(
                    run,
                    out,
                    (k, end),
                    Media::Tuned(&held, raw.frames() as usize, tuned::channels(raw.channel_count())),
                );
            }
            k = end;
        }
    }

    /// Item frames `from..until` of the clip, read from `media` as it's
    /// read ([`How`]), added into `out`.
    fn read(&self, run: &Run, out: &mut AudioBuffer, (from, until): (i64, i64), media: Media<'_>) {
        let frames = media.frames() as i64;
        let count = media.channel_count();
        match &self.how {
            How::Straight => self.add(run, out, (from, until), |k| {
                let at = media.locate(self, self.from + k)?;
                Some(self.sample(count, |n| media.get(at as usize, n)))
            }),
            How::Varispeed(warp) => self.add(run, out, (from, until), |k| {
                let position = warp.at(k as f64);
                let below = position.floor();
                let frac = (position - below) as f32;
                let at = media.locate(self, below as i64)?;
                let next = if self.looped {
                    media.locate(self, below as i64 + 1).unwrap_or(at)
                } else {
                    (at + 1).min(frames - 1)
                };
                Some(self.sample(count, |n| {
                    let (a, b) = (media.get(at as usize, n), media.get(next as usize, n));
                    a + (b - a) * frac
                }))
            }),
            How::Vocoder(voice) => {
                if let Media::Resident(media) = media {
                    self.vocode(run, out, (from, until), voice, &mut ClipFrames::of(self, Feed::Resident(media)));
                }
            }
        }
    }

    /// Item frames `from..until` through `voice`, reading `frames`, added
    /// into `out` at their level.
    fn vocode(&self, run: &Run, out: &mut AudioBuffer, (from, until): (i64, i64), voice: &Voice, frames: &mut ClipFrames<'_>) {
        let run_start = run.position.0;
        let fixed = self.fixed_levels(from, until);
        voice.play((from, until), frames, |k, left, right| {
            let (l_level, r_level) = fixed.unwrap_or_else(|| self.levels(k));
            let frame = run.offset as usize + (self.start + k - run_start) as usize;
            if let Some(out) = out.channel_mut(0).get_mut(frame) {
                *out += left * l_level;
            }
            if let Some(out) = out.channel_mut(1).get_mut(frame) {
                *out += right * r_level;
            }
        });
    }

    /// Add item frames `from..until` into `out`, each `frame(k)` at its
    /// level; a frame with nothing to read is silence.
    fn add(&self, run: &Run, out: &mut AudioBuffer, (from, until): (i64, i64), frame: impl Fn(i64) -> Option<(f32, f32)>) {
        let run_start = run.position.0;
        let fixed = self.fixed_levels(from, until);
        for k in from..until {
            let Some((left, right)) = frame(k) else { continue };
            let (l_level, r_level) = fixed.unwrap_or_else(|| self.levels(k));
            let at = run.offset as usize + (self.start + k - run_start) as usize;
            if let Some(out) = out.channel_mut(0).get_mut(at) {
                *out += left * l_level;
            }
            if let Some(out) = out.channel_mut(1).get_mut(at) {
                *out += right * r_level;
            }
        }
    }

    /// The fade distances are monotone. Test the closest sample to
    /// each edge using the same fractional placement as fade_level_placed.
    fn fixed_levels(&self, from: i64, until: i64) -> Option<(f32, f32)> {
        (self.curves.is_none()
            && from < until
            && (self.fade_in.frames <= 0 || from as f64 - self.fade_edges.fade_in_from >= self.fade_in.frames as f64)
            && (self.fade_out.frames <= 0 || self.fade_edges.fade_out_to - (until - 1) >= self.fade_out.frames))
            .then(|| self.levels(from))
    }

    /// Item frame `k`'s level on each side: its gain and fade, times its
    /// envelopes', worked out in `f64`, applied as `f32`.
    fn levels(&self, k: i64) -> (f32, f32) {
        let level = self.gain * item::fade_level_placed(k, self.fade_edges, self.fade_in, self.fade_out);
        let (left, right) = match &self.curves {
            None => mixer::balance(self.pan),
            Some(curves) => curves.gains(k, self.pan),
        };
        ((level * left) as f32, (level * right) as f32)
    }
}

/// The windows are unique so each reader gets one request per block,
/// however many clips use the same recording.
#[derive(Clone, Default)]
pub struct Schedule {
    contents: Arc<Contents>,
    activation: u64,
}

#[derive(Default)]
struct Contents {
    clips: Vec<Scheduled>,
    windows: Vec<Arc<Window>>,
}

/// The audio items of one track, played.
#[architect::processor(name = "audio items")]
pub struct AudioItemPlayer {
    /// What to play: published by the controller, read by the processor.
    #[value]
    #[init(Schedule::default())]
    schedule: Schedule,
    /// Where the transport was, carried from block to block.
    #[init(Follow::default())]
    follow: Follow,
    /// The last playing block, so a replacement schedule can be primed
    /// before it becomes audible. Each player has its own render cursor.
    #[init(Arc::new(AtomicI64::new(i64::MIN)))]
    cursor: Arc<AtomicI64>,
    /// Passes over the clips so far: what their windows' offers are of.
    #[init(0)]
    passes: u64,
    /// What was rendered at rate 1 round the playhead: a varispeed reads
    /// between its samples.
    #[init(History::new())]
    history: History,
    /// Whether a play rate other than 1 keeps its pitch.
    #[init(KeepPitch::default())]
    keep_pitch: KeepPitch,
    /// What stretches it, once the transport preserves pitch.
    #[init(paced::Slot::new())]
    paced: paced::Slot,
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
        let schedule = self.schedule.read();
        let clips = &schedule.contents.clips;
        let mut sounding = 0;
        let cursor = &self.cursor;
        let passes = &mut self.passes;
        let history = &mut self.history;
        let keep_pitch = self.keep_pitch.get();
        let stretching = self.keep_pitch.stretches();
        let paced = &self.paced;
        self.follow.block(timeline, block.frames, |run| {
            cursor.store(if run.playing { run.position.0 } else { i64::MIN }, Ordering::Relaxed);
            *passes = passes.wrapping_add(1);
            let pass = *passes;
            for entry in clips {
                entry.clip.want(&run, pass);
            }
            for window in &schedule.contents.windows {
                window.publish_offer(pass);
            }
            if !run.playing {
                history.clear();
                paced.with(paced::Paced::stop);
                return;
            }
            let mut most = 0;
            let mut render = |ahead: &transport::Run, chunk: &mut audio::AudioBuffer| {
                most = most.max(clips.iter().filter(|clip| clip.play(ahead, chunk, schedule.activation)).count() as u32)
            };
            let stretch = stretching && paced::stretched(run.rate);
            if stretch && paced.with(|paced| paced.play(history, &run, out, &mut render)).is_some() {
                sounding += most;
                return;
            }
            // A sample a frame: as it is, its end kept for a varispeed
            // after it. Any other rate, or carrying on from samples
            // rendered ahead: read from the history ([`varispeed`]).
            if keep_pitch && (!run.on_samples() || history.holds(&run) || history.kept_off(&run)) {
                history.play_kept(&run, out, &mut render);
            } else if run.on_samples() && !history.holds(&run) {
                sounding += clips.iter().filter(|clip| clip.play(&run, out, schedule.activation)).count() as u32;
                history.keep(&run, out, stretching);
                return;
            } else {
                history.play(&run, out, &mut render);
            }
            // Stretched until now: faded out over this.
            paced.with(|paced| paced.leave(history, &run, out, &mut render));
            sounding += most;
        });
        self.sounding.set(sounding);
    }
}

/// Whether the players' play rate keeps its pitch, and how: spliced while
/// the transport follows an outside player (its rate a correction),
/// stretched while the transport preserves pitch, and neither for a
/// varispeed. One shared by every player of a kind.
#[derive(Clone, Default)]
pub struct KeepPitch(Arc<Keep>);

#[derive(Default)]
struct Keep {
    corrections: AtomicBool,
    any_rate: AtomicBool,
    /// The players', to be given what stretches them when it's wanted.
    players: Mutex<Players>,
}

#[derive(Default)]
struct Players {
    slots: Vec<(paced::Empty, f64, usize)>,
    made: usize,
}

impl std::fmt::Debug for KeepPitch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeepPitch")
            .field("corrections", &self.get())
            .field("any_rate", &self.stretches())
            .finish()
    }
}

impl KeepPitch {
    /// Keep it through corrections, a percent or two either way.
    pub fn set(&self, on: bool) {
        self.0.corrections.store(on, Ordering::Relaxed);
    }

    /// Keep it at any play rate. On the control side: what stretches the
    /// players is made here, the first time.
    pub fn stretch(&self, on: bool) {
        // Set first: a player made meanwhile gives itself one.
        self.0.any_rate.store(on, Ordering::SeqCst);
        if on {
            let mut players = self.0.players.lock().unwrap_or_else(PoisonError::into_inner);
            players.slots.retain(|(slot, rate, turn)| slot.fill(*rate, *turn));
        }
    }

    pub fn get(&self) -> bool {
        self.0.corrections.load(Ordering::Relaxed) || self.stretches()
    }

    /// Whether it's kept at any play rate.
    pub fn stretches(&self) -> bool {
        self.0.any_rate.load(Ordering::Relaxed)
    }

    fn join(&self, slot: &paced::Slot, frames_per_second: f64) {
        let mut players = self.0.players.lock().unwrap_or_else(PoisonError::into_inner);
        players.slots.retain(|(slot, ..)| slot.is_there());
        let turn = players.made;
        players.made += 1;
        if self.0.any_rate.load(Ordering::SeqCst) {
            slot.empty().fill(frames_per_second, turn);
        }
        players.slots.push((slot.empty(), frames_per_second, turn));
    }
}

impl AudioItemPlayerProcessor {
    /// Keep pitch as `flag` says (read every block), at `rate` samples a
    /// second.
    pub fn keeping_pitch(mut self, flag: &KeepPitch, rate: SampleRate) -> Self {
        let rate = f64::from(rate.hz());
        flag.join(&self.paced, rate);
        self.history = History::for_stretching(rate);
        self.keep_pitch = flag.clone();
        self
    }
}

impl AudioItemPlayerController {
    /// Play `clips` from the next block on. Never waits; the clips it
    /// replaces are freed here, on the control side.
    pub fn play(&self, clips: impl IntoIterator<Item = Clip>) {
        self.set_schedule_with(|schedule| {
            // Most follows can fill the spare buffer in place. A retained
            // list may still be playing or belong to a later reversal.
            if Arc::get_mut(&mut schedule.contents).is_none() {
                schedule.contents = Arc::default();
            }
            Arc::get_mut(&mut schedule.contents).expect("unshared").fill(clips);
        });
    }

    fn resume(&self, schedule: &mut Schedule) {
        schedule.activation = schedule.activation.wrapping_add(1);
        self.set_schedule_with(|next| *next = schedule.clone());
    }
}

impl Contents {
    fn fill(&mut self, clips: impl IntoIterator<Item = Clip>) {
        self.clips.clear();
        self.windows.clear();
        let mut seen = HashSet::new();
        for clip in clips {
            let mut keep = |source: &Source| {
                if let Source::Streamed(window) = source
                    && seen.insert(Arc::as_ptr(window))
                {
                    self.windows.push(window.clone());
                }
            };
            keep(&clip.media);
            if let Some((guide, _)) = &clip.guide {
                keep(guide);
            }
            self.clips.push(Scheduled::new(clip));
        }
    }
}

/// An audio item as a clip at `rate`, if it plays: an audio item, not
/// muted, whose media `media` gives (decoded, or a window onto it from the
/// clip's first frame, [`first_frame`]). A clip played through the vocoder
/// gets a voice of its own.
pub fn clip<M: Into<Source>>(item: &Item, rate: SampleRate, media: impl Fn(&AudioItem) -> Option<M>) -> Option<Clip> {
    clip_reusing(item, rate, media, None)
}

/// [`clip`], keeping `voice` when it plays what this item's would (so an
/// edit elsewhere doesn't start its vocoder again).
pub fn clip_reusing<M: Into<Source>>(
    item: &Item,
    rate: SampleRate,
    media: impl Fn(&AudioItem) -> Option<M>,
    voice: Option<&Arc<Voice>>,
) -> Option<Clip> {
    clip_with(item, rate, media, voice, None)
}

/// [`clip_reusing`], playing `curves`, the item's envelopes.
pub fn clip_with<M: Into<Source>>(
    item: &Item,
    rate: SampleRate,
    media: impl Fn(&AudioItem) -> Option<M>,
    voice: Option<&Arc<Voice>>,
    curves: Option<&item::ItemCurves>,
) -> Option<Clip> {
    if item.kind != KIND || item.muted || item.rate.is_nan() || item.rate <= 0.0 {
        return None;
    }
    let audio = AudioItem::from_data(&item.data)?;
    let frames = |seconds: f64| rate.samples(Seconds(seconds)).0;
    let start = frames(item.position);
    let per_second = f64::from(rate.hz());
    let pitch = curves
        .map(|curves| (curves.pitch.clone(), item.position - curves.origin))
        .filter(|(points, _)| !points.is_empty());
    let how = how(item, per_second, voice, pitch);
    let source: Source = media(&audio)?.into();
    // Looped, it plays through to its end inside the file: as if not.
    let looped = item.loop_source && !ends_inside(item, rate, source.frames() as u64);
    Some(Clip {
        start,
        length: frames(item.end()) - start,
        from: first_frame(item, rate),
        fade_in: fade_frames(&item.fade_in, frames),
        fade_out: fade_frames(&item.fade_out, frames),
        fade_edges: item::FadeEdges::placed(item.position * per_second, item.length * per_second),
        gain: if audio_item::inverted(&item.data) {
            -audio.gain
        } else {
            audio.gain
        },
        pan: audio.pan,
        channels: audio.channels,
        media: source,
        guide: audio
            .guide
            .as_ref()
            .filter(|_| matches!(how, How::Vocoder(_)) && !looped && !item.reversed)
            .and_then(|guide| {
                let guiding = AudioItem::new(guide.source.0.clone());
                Some((media(&guiding)?.into(), frames(guide.later)))
            }),
        how,
        looped,
        curves: curves.and_then(|curves| Curves::of(item, curves, per_second)),
        tuned: None,
    })
}

/// How `item` is read at `per_second` frames a second (see [`How`]).
/// (`pitch`: a pitch envelope's points, and where the clip's frame 0 is in
/// it, seconds.)
/// A fade as frames at the engine's rate, its shape and curve kept.
fn fade_frames(fade: &Fade, frames: impl Fn(f64) -> i64) -> FadeFrames {
    FadeFrames::of(fade, frames(fade.seconds))
}

fn how(item: &Item, per_second: f64, voice: Option<&Arc<Voice>>, pitch: Option<(Vec<curve::Point>, f64)>) -> How {
    let warp = Warp::of(item, per_second);
    let speed_only = warp.rate == 1.0 && warp.pins.is_empty();
    let unshifted = item.pitch == 0.0 && pitch.is_none();
    if unshifted && warp.is_straight() {
        return How::Straight;
    }
    if unshifted && (!item.preserve_pitch || speed_only) {
        return How::Varispeed(warp);
    }
    let with_rate = !item.preserve_pitch;
    let mode = audio_item::stretch_mode(&item.data);
    let (curve, shift) = pitch.unwrap_or_default();
    match voice {
        Some(voice) if voice.plays(&warp, item.pitch, with_rate, mode) && voice.pitch_curve == curve && voice.curve_shift == shift => {
            How::Vocoder(voice.clone())
        }
        _ => How::Vocoder(Arc::new(
            Voice::new(warp, item.pitch, with_rate, mode, per_second).with_pitch_curve(curve, shift),
        )),
    }
}

/// Whether `item`, looped, plays only frames of its media's first `frames`
/// (at `rate`), so it never starts its media again: with a frame to spare
/// for reading between frames; stretched with its pitch kept, to within a
/// hundredth of a second past the end (a whole take stretched back to its
/// own length lands on it, give or take a frame).
fn ends_inside(item: &Item, rate: SampleRate, frames: u64) -> bool {
    if item.reversed || !item.rate.is_finite() || item.rate <= 0.0 {
        return false;
    }
    if !item.stretch_markers.is_empty() {
        let per_second = f64::from(rate.hz());
        let warp = Warp::of(item, per_second);
        let length = item.length * per_second;
        let inside = warp
            .pins
            .iter()
            .filter(|pin| (0.0..length * item.rate).contains(&pin.played))
            .map(|pin| pin.content);
        let (least, most) = inside
            .chain([warp.at(0.0), warp.at(length)])
            .fold((f64::MAX, f64::MIN), |(least, most), at| (least.min(at), most.max(at)));
        let past = if item.preserve_pitch { per_second / 100.0 } else { -2.0 };
        return least >= 0.0 && most <= frames as f64 + past;
    }
    let first = first_frame(item, rate);
    let read = (item.length * item.rate * f64::from(rate.hz())).ceil() as i64;
    first >= 0 && u64::try_from(first + read + 2).is_ok_and(|last| last <= frames)
}

/// The media frame an item's clip starts on, at `rate`: where its warp
/// plays from (its offset, unless stretch markers say otherwise). As
/// REAPER reads one playing at its own speed: the media's frame against
/// the timeline's is its offset less its position, rounded once
/// (`round((offset − position)·rate)`), so an item whose position and
/// offset both fall between frames reads the frames REAPER does; rounding
/// each apart was a frame off on half of them.
pub fn first_frame(item: &Item, rate: SampleRate) -> i64 {
    if item.stretch_markers.is_empty() && !item.reversed && item.rate != 1.0 {
        return rate.samples(Seconds(item.offset)).0;
    }
    if item.stretch_markers.is_empty() && !item.reversed {
        let start = rate.samples(Seconds(item.position)).0;
        let media_against_timeline = rate.samples(Seconds(item.offset - item.position)).0;
        return (start + media_against_timeline).max(0);
    }
    Warp::of(item, f64::from(rate.hz())).at(0.0).floor().max(0.0) as i64
}

/// The media frame a window of media `frames` long is read on from, its
/// `way`, to play content frame `at`: `at` itself, unless a tuned take reads
/// from before it (played backwards: from after it).
fn read_on_from(tuned: Option<&Tuned>, at: i64, way: media::Way, frames: usize) -> i64 {
    let Some(tuned) = tuned else { return at };
    // The take is of the media once through: a looped clip's is found in it.
    let within = match i64::try_from(frames) {
        Ok(frames) if way.looped && frames > 0 => at.rem_euclid(frames),
        _ => at,
    };
    let read = if way.reversed {
        // And the frames after it, which a place between two is read with.
        (within..=within + 2)
            .map(|heard| tuned.take.last_read(heard))
            .fold(within, i64::max)
    } else {
        tuned.take.first_read(within).min(within)
    };
    (at - within + read).max(0)
}

/// The audio kind's player part, registered in the engine's
/// [`item::ItemKinds`]: makes a player per track, loading media through
/// the store as items need it.
pub struct AudioItems {
    pub media: MediaStoreRef,
    pub rate: SampleRate,
    /// Every player's [`KeepPitch`].
    pub keep_pitch: KeepPitch,
    /// Who plays a take whose notes are tuned.
    pub tuner: TunerRef,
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
        let processor = processor.keeping_pitch(&self.keep_pitch, self.rate);
        let follower = Follower::new(
            controller,
            processor.cursor.clone(),
            self.media.clone(),
            self.rate,
            self.tuner.clone(),
        );
        (Box::new(processor), Box::new(follower))
    }
}

/// A streamed clip, as a locate's landing is worked out: where it is on the
/// timeline, how it reads its file, and its window.
struct Landing {
    item: ItemId,
    /// Which clip of the schedule it is, and whether it's that clip's guide.
    clip: usize,
    guide: bool,
    start: i64,
    length: i64,
    from: i64,
    /// How much further on it reads than the clip does: a guide's.
    later: i64,
    how: How,
    source: MediaId,
    window: Arc<Window>,
    tuned: Option<Tuned>,
}

impl Landing {
    /// The first frame after it on the timeline.
    fn end(&self) -> i64 {
        self.start + self.length
    }

    /// The file frame (before any wrap) it reads `k` frames into it, as
    /// [`Clip::want`] works it out.
    fn frame(&self, k: i64) -> Option<u64> {
        let at = match &self.how {
            How::Straight => self.from + k,
            How::Varispeed(warp) => warp.at(k as f64).floor() as i64,
            How::Vocoder(voice) => voice.reads_from(k as f64),
        };
        let at = at.saturating_add(self.later);
        let way = self.window.way();
        // Down from there it's read with what's above it, at a place between
        // two frames.
        let above = if way.reversed { 2 } else { 0 };
        u64::try_from(read_on_from(self.tuned.as_ref(), at, way, self.window.frames()) + above).ok()
    }
}

/// An open window of a looped or reversed item: its file, the item's edit, and the window.
type Opened = (MediaId, u64, Arc<Window>);

/// Follows one track's audio items.
struct Follower {
    cursor: Arc<AtomicI64>,
    controller: AudioItemPlayerController,
    media: MediaStoreRef,
    rate: SampleRate,
    /// Each streamed item's window, by the media and frame it opened on:
    /// kept while the item is, so an edit elsewhere doesn't read it again.
    /// Looped and reversed items only: forward ones share their file's.
    windows: Mutex<HashMap<ItemId, Opened>>,
    /// The windows onto each file the track's forward items play, shared
    /// by them (a drum edit's slices of one take: one open file and one
    /// read-ahead, not one a slice; a cut to somewhere else in it: another,
    /// [`shared`]), each kept while any item plays it.
    shared: Mutex<HashMap<MediaId, Vec<Shared>>>,
    /// Each streamed clip, as where a locate lands in it is worked out
    /// ([`ItemPlayer::land`]).
    landings: Mutex<Arc<Vec<Landing>>>,
    retained: Mutex<Vec<Prepared>>,
    anticipated: Arc<Mutex<Anticipated>>,
    /// Each vocoder-played item's voice, kept while it plays the same.
    voices: Mutex<HashMap<ItemId, Arc<Voice>>>,
    /// The items played as of the last follow, each with its own media.
    playing: Mutex<Arc<HashSet<(ItemId, MediaId)>>>,
    /// Media that couldn't be opened, and when it was last tried: not
    /// tried again for every item that plays it at every edit (a session
    /// whose audio isn't on this machine asked for 25,000 files an edit,
    /// each failure told), only after [`RETRY_MISSING`].
    missing: Mutex<HashMap<MediaId, Missing>>,
    tuner: TunerRef,
    /// Each tuned item's take, and the fields it was made of: kept while
    /// they're the same, so an edit elsewhere works nothing out again.
    tuned: Mutex<HashMap<ItemId, (KindData, Arc<dyn vocal_tuning::TunedTake>)>>,
    /// The room its tuned clips work in: made with the first of them.
    room: std::sync::OnceLock<Arc<Room>>,
}

impl Follower {
    fn new(controller: AudioItemPlayerController, cursor: Arc<AtomicI64>, media: MediaStoreRef, rate: SampleRate, tuner: TunerRef) -> Self {
        Self {
            cursor,
            controller,
            media,
            rate,
            windows: Mutex::new(HashMap::new()),
            shared: Mutex::new(HashMap::new()),
            retained: Mutex::default(),
            anticipated: Arc::default(),
            landings: Mutex::default(),
            voices: Mutex::new(HashMap::new()),
            playing: Mutex::default(),
            missing: Mutex::new(HashMap::new()),
            tuner,
            tuned: Mutex::new(HashMap::new()),
            room: std::sync::OnceLock::new(),
        }
    }

    /// What plays `item` tuned, if any of its notes are and its recording
    /// has been heard; `before` was made when it was last followed.
    fn tuned(&self, item: &Item, before: Option<(KindData, Arc<dyn vocal_tuning::TunedTake>)>) -> Option<Arc<dyn vocal_tuning::TunedTake>> {
        // Held till the end: the same take under another name for its file
        // is found while something plays it.
        if let Some((_, take)) = before.as_ref().filter(|(data, _)| data.shares(&item.data)) {
            return Some(take.clone());
        }
        let tuning = Tuning::from_data(&item.data).filter(Tuning::is_heard)?;
        self.tuner.take(AudioItem::from_data(&item.data)?.source, tuning, self.rate.hz())
    }

    /// `read` for each streamed window, with how its file is opened and the
    /// frame a player at `seconds` reads of it first.
    fn land_each(&self, seconds: f64, horizon: u64, mut read: impl FnMut(&Window, &dyn Fn() -> Option<Box<dyn media::Frames>>, u64)) {
        let at = (seconds * f64::from(self.rate.hz())).round() as i64;
        let landings = self.landings.lock().unwrap_or_else(PoisonError::into_inner);
        let mut nearest: HashMap<usize, (i64, u64, &Landing, u64)> = HashMap::new();
        for landing in landings.iter() {
            if at >= landing.start + landing.length {
                continue;
            }
            let distance = (landing.start - at).max(0);
            if distance as u64 >= horizon {
                continue;
            }
            let Some(frame) = landing.frame((at - landing.start).max(0)) else {
                continue;
            };
            let key = Arc::as_ptr(&landing.window) as usize;
            let best = nearest.entry(key).or_insert((i64::MAX, 0, landing, u64::MAX));
            // The next slice of a comp can start a few milliseconds
            // later in the song but earlier in the same file. The ring
            // has no history just after a seek.
            if (distance as u64) < media::LANDING && !landing.window.way().reversed {
                best.3 = best.3.min(frame);
            }
            if (distance, frame) < (best.0, best.1) {
                *best = (distance, frame, landing, best.3);
            }
        }
        for (_, frame, landing, earliest) in nearest.into_values() {
            // Keep at least half the landing for the playing clip.
            let frame = if frame.saturating_sub(earliest) <= media::LANDING / 2 {
                frame.min(earliest)
            } else {
                frame
            };
            let file = || {
                if landing.window.opens_its_file() {
                    landing.window.file()
                } else {
                    // The file's own frames: at another rate they aren't the
                    // window's, and would play another place in it. It's
                    // silent there till the reader comes, at the engine's rate.
                    let file = self.media.read(landing.source.clone()).ok()?;
                    (file.rate() == landing.window.info().rate).then_some(file)
                }
            };
            read(&landing.window, &file, frame);
        }
    }
}

/// How long media that couldn't be opened is left before it's tried again
/// (a file copied in afterwards plays from then).
const RETRY_MISSING: std::time::Duration = std::time::Duration::from_secs(5);

/// Media that couldn't be had, when it was asked for, and whether that's
/// because it isn't here (not that it doesn't read).
struct Missing {
    tried: std::time::Instant,
    not_here: bool,
}

/// Keep both schedules only while the editor retains the corresponding
/// parts. A regular follow (including a media change) invalidates them.
struct Prepared {
    part: std::sync::Weak<item::PlayerPart>,
    schedule: Schedule,
    landings: Arc<Vec<Landing>>,
    playing: Arc<HashSet<(ItemId, MediaId)>>,
}

/// Invalidate an unfinished prediction when a track or its media changes.
#[derive(Default)]
struct Anticipated {
    generation: u64,
    ready: Vec<Prepared>,
}

impl ItemPlayer for Follower {
    fn claim_landing(&self, claim: &mut dyn FnMut(usize) -> bool) -> bool {
        self.landings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .all(|landing| claim(Arc::as_ptr(&landing.window) as usize))
    }

    /// Each streamed window's landing read for where a locate to `seconds`
    /// lands: of its clips, the one under that point, else the next to
    /// start; read from the file, on this (the control) side.
    fn land(&self, seconds: f64) {
        // Only the first stretch needs synchronous reads. Clips further
        // away have time for their ordinary streaming requests.
        self.land_each(seconds, media::LANDING, |window, file, frame| {
            if !window.ready_to_land(frame)
                && let Some(mut file) = file()
            {
                window.land(file.as_mut(), frame);
            }
        });
    }

    /// The loop's start is come back to every pass, further back than a
    /// window keeps: read once, for as long as it's looped.
    fn land_loop(&self, seconds: f64) {
        self.land_each(seconds, u64::MAX, |window, file, frame| {
            let sounds = window.way().looped || frame < window.info().frames;
            if sounds
                && !window.waits()
                && !window.loops_from(frame)
                && let Some(mut file) = file()
            {
                window.land_loop(file.as_mut(), frame);
            }
        });
    }

    /// Audio plays in seconds at rate 1, so the song's tempo isn't needed yet.
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        let mut retained = self.retained.lock().unwrap_or_else(PoisonError::into_inner);
        retained.clear();
        {
            let mut slot = self.anticipated.lock().unwrap_or_else(PoisonError::into_inner);
            slot.generation = slot.generation.wrapping_add(1);
            slot.ready.clear();
        }
        self.prepare(items, song, None);
    }

    fn prepare_parts(&self) -> Option<item::PrepareParts> {
        let slot = self.anticipated.clone();
        let generation = slot.lock().unwrap_or_else(PoisonError::into_inner).generation;
        let (media, rate, tuner) = (self.media.clone(), self.rate, self.tuner.clone());
        Some(Box::new(move |after, before| {
            // Private controller, no output or render callback. The two sides
            // can share read-ahead windows but never move a live reader.
            let (controller, processor) = AudioItemPlayer::pair();
            let spare = Self::new(controller, processor.cursor.clone(), media, rate, tuner);
            let mut ready = Vec::with_capacity(2);
            for part in [after, before] {
                if Arc::strong_count(&slot) == 1 {
                    return;
                }
                let items = part.pieces.iter().collect::<Vec<_>>();
                if let Some(entry) = spare.prepare(&items, &part.song.as_song(), Some(part)) {
                    ready.push(entry);
                }
            }
            let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
            if slot.generation == generation {
                slot.ready = ready;
            }
        }))
    }

    fn follow_part(&self, part: &Arc<item::PlayerPart>) {
        // Audio reads absolute seconds and item curves only. The identity
        // includes the curves, even if none of the cuts themselves moved.
        let mut retained = self.retained.lock().unwrap_or_else(PoisonError::into_inner);
        retained.retain(|entry| entry.part.strong_count() != 0);
        {
            let mut slot = self.anticipated.lock().unwrap_or_else(PoisonError::into_inner);
            let ready = &mut slot.ready;
            if ready.iter().any(|entry| std::ptr::eq(entry.part.as_ptr(), Arc::as_ptr(part))) {
                *retained = std::mem::take(ready);
            }
        }
        if let Some(entry) = retained
            .iter_mut()
            .find(|entry| std::ptr::eq(entry.part.as_ptr(), Arc::as_ptr(part)))
        {
            *self.landings.lock().unwrap_or_else(PoisonError::into_inner) = entry.landings.clone();
            *self.playing.lock().unwrap_or_else(PoisonError::into_inner) = entry.playing.clone();
            self.prime();
            // Each publication gets fresh gap history, including at a loop wrap.
            self.controller.resume(&mut entry.schedule);
            return;
        }
        let song = part.song.as_song();
        let items = part.pieces.iter().collect::<Vec<_>>();
        if let Some(entry) = self.prepare(&items, &song, Some(part)) {
            if retained.len() == 2 {
                retained.remove(0);
            }
            retained.push(entry);
        }
    }
}

impl Follower {
    fn prepare(&self, items: &[&Item], song: &Song<'_>, part: Option<&Arc<item::PlayerPart>>) -> Option<Prepared> {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let old_shared = RefCell::new(std::mem::take(&mut *shared));
        let kept_shared: RefCell<HashMap<MediaId, Vec<Shared>>> = RefCell::default();
        let landings: RefCell<Vec<Landing>> = RefCell::new(Vec::new());
        let made = std::cell::Cell::new(0_usize);
        let was_playing = std::mem::take(&mut *self.playing.lock().unwrap_or_else(PoisonError::into_inner));
        let playing: RefCell<HashSet<(ItemId, MediaId)>> = RefCell::default();
        let mut voices = self.voices.lock().unwrap_or_else(PoisonError::into_inner);
        let old_voices = std::mem::take(&mut *voices);
        let mut takes = self.tuned.lock().unwrap_or_else(PoisonError::into_inner);
        let mut old_takes = std::mem::take(&mut *takes);
        let (open, kept) = (RefCell::new(std::mem::take(&mut *windows)), RefCell::new(HashMap::new()));
        let missing = RefCell::new(std::mem::take(&mut *self.missing.lock().unwrap_or_else(PoisonError::into_inner)));
        missing
            .borrow_mut()
            // Nothing to play: another song may be next, with a recording of
            // the same name that is there.
            .retain(|source, missing: &mut Missing| {
                !items.is_empty()
                    && missing.tried.elapsed() < RETRY_MISSING
                    // Come since: what this follow was called for.
                    && !(missing.not_here && self.media.availability(source.clone()) != media::Availability::Offline)
            });
        let mut pending_guide = false;
        let mut clips: Vec<Clip> = items
            .iter()
            .filter_map(|item| {
                let tuned = (item.kind == KIND)
                    .then(|| self.tuned(item, old_takes.remove(&item.id)))
                    .flatten()
                    .map(|take| {
                        takes.insert(item.id, (item.data.clone(), take.clone()));
                        Tuned {
                            take,
                            room: self.room.get_or_init(|| Arc::new(Room::new())).clone(),
                        }
                    });
                // A window of its own opens on the first frame read: a tuned
                // take's by as much sooner as a note there can be moved,
                // whatever is asked of it now, so an edit opens no other.
                let sooner = match Tuning::from_data(&item.data).is_some_and(|tuning| tuning.is_heard()) {
                    true => ((vocal_tuning::MAX_MOVE + 0.05) * f64::from(self.rate.hz())) as i64,
                    false => 0,
                };
                let first = first_frame(item, self.rate) + if item.reversed { sooner } else { -sooner };
                let from = u64::try_from(first).unwrap_or(0);
                let own = AudioItem::from_data(&item.data).map(|audio| audio.source);
                let guide_loading = std::cell::Cell::new(false);
                let media = |audio: &AudioItem| -> Option<Source> {
                    let source = audio.source.clone();
                    if missing.borrow().contains_key(&source) {
                        return None;
                    }
                    // Its guide is read forward through, never looped.
                    let way = if own.as_ref() == Some(&source) {
                        media::Way {
                            reversed: item.reversed,
                            looped: item.loop_source,
                        }
                    } else {
                        media::Way::FORWARD
                    };
                    if !way.reversed {
                        // The file's first window, shared: opened once,
                        // at its start (its head the file's first frames);
                        // which of the file's it's read through is worked
                        // out below, from every clip of it. A looped item
                        // that never reaches the file's end shares them
                        // too (REAPER loops every item it imports: the
                        // Coco mix's 2,900 slices opened a window and read
                        // a second of head each).
                        let first =
                            |kept: &HashMap<MediaId, Vec<Shared>>| kept.get(&source).and_then(|all| all.first()).map(Shared::window);
                        let mut window = first(&kept_shared.borrow());
                        if window.is_none() {
                            // One whose file was written over since is let go.
                            let before = old_shared.borrow_mut().remove(&source).map(|before| {
                                let kept = before.into_iter().filter(|one| !one.window().is_outdated());
                                kept.map(Shared::again).collect::<Vec<Shared>>()
                            });
                            let opened: Option<Vec<Shared>> = match before.filter(|before| !before.is_empty()) {
                                Some(before) => Some(before),
                                None => self
                                    .media
                                    .stream(source.clone(), 0, media::Way::FORWARD)
                                    .map(|window| vec![Shared::new(window)]),
                            };
                            if let Some(opened) = opened {
                                kept_shared.borrow_mut().insert(source.clone(), opened);
                                window = first(&kept_shared.borrow());
                            }
                        }
                        if let Some(window) = window.filter(|window| !way.looped || ends_inside(item, self.rate, window.info().frames)) {
                            return Some(Source::Streamed(window));
                        }
                    }
                    let window = match open.borrow_mut().remove(&item.id) {
                        Some((id, at, window)) if id == source && at == from && window.way() == way && !window.is_outdated() => {
                            Some(window)
                        }
                        _ => self.media.stream(source.clone(), from, way),
                    };
                    if let Some(window) = window {
                        kept.borrow_mut().insert(item.id, (source, from, window.clone()));
                        return Some(Source::Streamed(window));
                    }
                    // Held whole: asked for, never decoded here. While it loads
                    // the item is silent; the store wakes whoever follows
                    // ([`media::MediaStore::on_loaded`]) and it plays from the
                    // next follow. Media that can't be loaded leaves its item
                    // silent too, asked about again after a while.
                    match self.media.load_later(source.clone()) {
                        media::Loading::Ready => self.media.audio(source).map(Source::Resident),
                        media::Loading::Pending => {
                            guide_loading.set(own.as_ref() != Some(&source));
                            None
                        }
                        media::Loading::Failed { why } => {
                            let not_here = matches!(why, media::MediaError::NotFound { .. });
                            let tried = std::time::Instant::now();
                            missing.borrow_mut().insert(source, Missing { tried, not_here });
                            None
                        }
                    }
                };
                let mut clip = clip_with(item, self.rate, media, old_voices.get(&item.id), song.envelopes.get(&item.id))?;
                clip.tuned = tuned;
                // Silent until its guide is loaded too: a song that plays as
                // it opens starts as it always does. One playing already goes
                // on, and one tuned plays by its own sound.
                let source = own.map(|source| (item.id, source));
                let goes_on = source.as_ref().is_some_and(|source| was_playing.contains(source));
                pending_guide |= guide_loading.get();
                if guide_loading.get() && clip.tuned.is_none() && !goes_on {
                    return None;
                }
                playing.borrow_mut().extend(source);
                // Streamed: where a locate lands in it can be read ahead.
                if let Source::Streamed(window) = &clip.media
                    && let Some(source) = AudioItem::from_data(&item.data).map(|audio| audio.source)
                {
                    landings.borrow_mut().push(Landing {
                        item: item.id,
                        clip: made.get(),
                        guide: false,
                        start: clip.start,
                        length: clip.length,
                        from: clip.from,
                        later: 0,
                        how: clip.how.clone(),
                        source,
                        window: window.clone(),
                        tuned: clip.tuned.clone(),
                    });
                }
                if let Some((Source::Streamed(window), later)) = &clip.guide
                    && let Some(guide) = AudioItem::from_data(&item.data).and_then(|audio| audio.guide)
                {
                    landings.borrow_mut().push(Landing {
                        item: item.id,
                        clip: made.get(),
                        guide: true,
                        start: clip.start,
                        length: clip.length,
                        from: clip.from,
                        later: *later,
                        how: clip.how.clone(),
                        source: guide.source,
                        window: window.clone(),
                        tuned: None,
                    });
                }
                if let How::Vocoder(voice) = &clip.how {
                    voices.insert(item.id, voice.clone());
                }
                made.set(made.get() + 1);
                Some(clip)
            })
            .collect();
        let mut kept_shared = kept_shared.into_inner();
        shared::share(&mut kept_shared, &mut landings.borrow_mut(), &self.media, i64::from(self.rate.hz()));
        for landing in landings.borrow().iter() {
            let Some(clip) = clips.get_mut(landing.clip) else { continue };
            let read = if landing.guide {
                clip.guide.as_mut().map(|(guide, _)| guide)
            } else {
                Some(&mut clip.media)
            };
            if let Some(read) = read {
                *read = Source::Streamed(landing.window.clone());
            }
        }
        *windows = kept.into_inner();
        *shared = kept_shared;
        let playing = Arc::new(playing.into_inner());
        let landings = Arc::new(landings.into_inner());
        *self.playing.lock().unwrap_or_else(PoisonError::into_inner) = playing.clone();
        *self.landings.lock().unwrap_or_else(PoisonError::into_inner) = landings.clone();
        let missing = missing.into_inner();
        let complete = part.is_some()
            && missing.is_empty()
            && clips.len() == items.iter().filter(|item| !item.muted).count()
            && !pending_guide
            && clips.iter().all(|clip| clip.tuned.is_none());
        *self.missing.lock().unwrap_or_else(PoisonError::into_inner) = missing;
        self.prime();
        if let Some(part) = part.filter(|_| complete) {
            let mut contents = Contents::default();
            contents.fill(clips);
            let mut schedule = Schedule {
                contents: Arc::new(contents),
                activation: 0,
            };
            self.controller.resume(&mut schedule);
            return Some(Prepared {
                part: Arc::downgrade(part),
                schedule,
                playing,
                landings,
            });
        }
        self.controller.play(clips);
        None
    }

    // Keep the outgoing ring intact and prime only missing landings.
    fn prime(&self) {
        let cursor = self.cursor.load(Ordering::Relaxed);
        if cursor != i64::MIN {
            self.land(cursor as f64 / f64::from(self.rate.hz()));
        }
    }
}

#[cfg(test)]
mod tests;
