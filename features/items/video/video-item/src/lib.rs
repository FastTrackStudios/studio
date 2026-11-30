//! The video kind of item: picture on the timeline, recorded into the
//! session, lightly edited, and handed off to an editor. Not a video editor.
//!
//! Where it sits, how long, how far into its media it starts, its play rate
//! and its fades are [`item::Item`]'s, as for every kind; moving, trimming,
//! splitting, slipping and fading work as they do for audio. What's the
//! video kind's own lives in [`item::Item::data`], one field per fact, read
//! by [`VideoItem::from_data`]:
//!
//! - the media it plays, and what that media is ([`VideoInfo`]: frame rate,
//!   size, pixel aspect, length in frames, whether the file has sound). Not
//!   known until a decoder has looked (an item opened from a REAPER file
//!   hasn't been), so it's optional, and what needs it says so;
//! - the audio item that carries its sound ([`VideoItem::audio`]);
//! - simple picture edits: what a fade fades to, opacity, crop, how it fits
//!   the frame, flips and quarter turns ([`picture`]).
//!
//! **Picture and sound.** A video's sound is an ordinary audio item, on an
//! audio track, playing the same file (or the one recorded beside it); its
//! channel mode says which channels. The video item names it in `audio`:
//! the two are *linked*. Every action that moves time (move, trim, slip,
//! split, rate) applies to both by the same amount, whichever of the two it
//! names ([`action::keep_linked`]), so they stay in sync unless unlinked. A
//! link to an item that's gone reads as no link.
//!
//! **Time.** [`timing`] maps a time on the project's ruler to the source
//! frame showing then, and says which video item is on top.
//!
//! **Recording** ([`recording`]) and **hand-off** (`video-edit-list`) are
//! values here and pure functions; the recorder, the decoder and the player
//! are implementations.
//!
//! **Its player** (not built, so the kind isn't registered in the engine's
//! `item::ItemKinds`: it needs a decoder service, which doesn't exist). What
//! it must be, for when it does:
//!
//! - a `KindPlayer` whose `outputs` are one `video::Video` port, `out`; the
//!   engine's graph (`project-graph`) already sends it to the track's own
//!   video outlet (a picture input takes one source, so one per track), and
//!   connects the transport's `timeline` to its `timeline` input;
//! - its processor follows the timeline as `audio-item-player` does, and on
//!   each run sends a `video::FrameEvent` on the run's first frame and on
//!   every frame where the picture changes: the source frame showing is
//!   [`timing::source_frame`] at the playhead (so a seek shows the right
//!   frame on the seek's first frame), the item on top [`timing::showing_at`];
//! - its controller follows the track's video items (`ItemPlayer::follow`,
//!   with `item::Song` for when video items count in beats) and asks a
//!   **decoder service** (a new contract, `video-decoder`, with its fake) to
//!   have the frames near the playhead decoded into a pool allocated before
//!   the real-time thread starts; the processor passes `FrameHandle`s from
//!   the pool, never pixels, and a frame not ready yet repeats the last;
//! - tested with a fake decoder whose frames are solid and numbered by
//!   source index, through a seek: the first event after it carries the
//!   index worked out by hand.
//!
//! **Not here yet:** dissolves between items (a fade out over a fade in is
//! the nearest), titles, colour, effects, speed ramps, reverse, and
//! beats-based items (`rw/midi-timebase`; see [`timing`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod action;
pub mod picture;
pub mod recording;
pub mod timing;

use alloc::string::{String, ToString};

use item::{Item, ItemId, KindData, KindValue};
use media::MediaId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;
use video_device::FrameRate;

pub use action::{VideoItemAction, VideoItemError, action_schema, keep_linked};
pub use picture::{Crop, FadeTo, Fit, Orientation};
pub use recording::{RecordAction, RecordError};

/// What the video kind's items say they are.
pub const KIND: &str = "video";

/// What a piece of video media is, as a decoder (or the recorder that
/// wrote it) found it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VideoInfo {
    pub rate: FrameRate,
    /// In pixels, as stored.
    pub width: u32,
    pub height: u32,
    /// How wide a pixel is shown, against its height: 1 square, 0.9 for
    /// NTSC DV, 1.333 for anamorphic HDV.
    pub pixel_aspect: f64,
    /// How long it is, in frames.
    pub frames: u64,
    /// Whether the file has a sound track of its own.
    pub has_audio: bool,
}

impl VideoInfo {
    pub fn is_valid(&self) -> bool {
        self.rate.is_valid() && self.width > 0 && self.height > 0 && self.pixel_aspect > 0.0 && self.pixel_aspect <= 4.0 && self.frames > 0
    }

    /// How long it is, in seconds.
    pub fn seconds(&self) -> f64 {
        self.rate.seconds(self.frames as i64)
    }
}

/// A video item's own fields.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoItem {
    /// The media it plays.
    pub source: MediaId,
    /// What that media is, once known.
    pub info: Option<VideoInfo>,
    /// The audio item carrying its sound, if linked.
    pub audio: Option<ItemId>,
    pub fade_to: FadeTo,
    /// 1 opaque, 0 not seen.
    pub opacity: f64,
    pub crop: Crop,
    pub fit: Fit,
    pub orientation: Orientation,
}

const SOURCE: &str = "source";
const RATE_FRAMES: &str = "rate_frames";
const RATE_PER: &str = "rate_per";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const PIXEL_ASPECT: &str = "pixel_aspect";
const FRAMES: &str = "frames";
const HAS_AUDIO: &str = "has_audio";
const AUDIO: &str = "audio";
const FADE_TO: &str = "fade_to";
const OPACITY: &str = "opacity";
const CROP: [&str; 4] = ["crop_left", "crop_top", "crop_right", "crop_bottom"];
const FIT: &str = "fit";
const FLIP_HORIZONTAL: &str = "flip_horizontal";
const FLIP_VERTICAL: &str = "flip_vertical";
const QUARTER_TURNS: &str = "quarter_turns";
/// The fields that are all there or none: what the media is.
const INFO: [&str; 7] = [RATE_FRAMES, RATE_PER, WIDTH, HEIGHT, PIXEL_ASPECT, FRAMES, HAS_AUDIO];

impl VideoItem {
    /// Playing `source`, not yet looked at, as it is: opaque, uncropped,
    /// fitted, upright, fading to black, with no sound linked.
    pub fn new(source: impl Into<String>) -> VideoItem {
        VideoItem {
            source: MediaId(source.into()),
            info: None,
            audio: None,
            fade_to: FadeTo::Black,
            opacity: 1.0,
            crop: Crop::NONE,
            fit: Fit::Fit,
            orientation: Orientation::UPRIGHT,
        }
    }

    /// Whether every field is in range.
    pub fn is_valid(&self) -> bool {
        !self.source.0.is_empty()
            && self.info.is_none_or(|info| info.is_valid())
            && (0.0..=1.0).contains(&self.opacity)
            && self.crop.is_valid()
            && self.orientation.is_valid()
    }

    /// The fields, read from an item's data. `None` when there's no source,
    /// a field is the wrong type or out of range, or what the media is is
    /// only partly there. A missing edit is the default.
    pub fn from_data(data: &KindData) -> Option<VideoItem> {
        let number = |key| match data.get(key) {
            None => Some(None),
            Some(KindValue::Number(n)) => Some(Some(*n)),
            Some(_) => None,
        };
        let flag = |key| match data.get(key) {
            None => Some(false),
            Some(KindValue::Flag(on)) => Some(*on),
            Some(_) => None,
        };
        let text = |key| match data.get(key) {
            None => Some(None),
            Some(KindValue::Text(text)) => Some(Some(text.as_str())),
            Some(_) => None,
        };
        let whole = |n: f64| (n >= 0.0 && n == (n as u64) as f64).then_some(n as u64);
        let info = match INFO.iter().filter(|key| data.contains_key(**key)).count() {
            0 => None,
            n if n == INFO.len() => Some(VideoInfo {
                rate: FrameRate::new(
                    u32::try_from(whole(number(RATE_FRAMES)??)?).ok()?,
                    u32::try_from(whole(number(RATE_PER)??)?).ok()?,
                ),
                width: u32::try_from(whole(number(WIDTH)??)?).ok()?,
                height: u32::try_from(whole(number(HEIGHT)??)?).ok()?,
                pixel_aspect: number(PIXEL_ASPECT)??,
                frames: whole(number(FRAMES)??)?,
                has_audio: flag(HAS_AUDIO)?,
            }),
            _ => return None,
        };
        let audio = match number(AUDIO)? {
            None => None,
            Some(id) => Some(ItemId(whole(id)?)),
        };
        let video = VideoItem {
            source: MediaId(text(SOURCE)??.into()),
            info,
            audio,
            fade_to: text(FADE_TO)?.map_or(Some(FadeTo::Black), FadeTo::named)?,
            opacity: number(OPACITY)?.unwrap_or(1.0),
            crop: Crop {
                left: number(CROP[0])?.unwrap_or(0.0),
                top: number(CROP[1])?.unwrap_or(0.0),
                right: number(CROP[2])?.unwrap_or(0.0),
                bottom: number(CROP[3])?.unwrap_or(0.0),
            },
            fit: text(FIT)?.map_or(Some(Fit::Fit), Fit::named)?,
            orientation: Orientation {
                flip_horizontal: flag(FLIP_HORIZONTAL)?,
                flip_vertical: flag(FLIP_VERTICAL)?,
                quarter_turns: u8::try_from(whole(number(QUARTER_TURNS)?.unwrap_or(0.0))?).ok()?,
            },
        };
        video.is_valid().then_some(video)
    }

    /// The fields as an item's data.
    pub fn to_data(&self) -> KindData {
        let number = |key: &str, n: f64| (key.to_string(), KindValue::Number(n));
        let flag = |key: &str, on: bool| (key.to_string(), KindValue::Flag(on));
        let text = |key: &str, text: &str| (key.to_string(), KindValue::Text(text.to_string()));
        let mut data = KindData::from([
            text(SOURCE, &self.source.0),
            text(FADE_TO, self.fade_to.name()),
            number(OPACITY, self.opacity),
            number(CROP[0], self.crop.left),
            number(CROP[1], self.crop.top),
            number(CROP[2], self.crop.right),
            number(CROP[3], self.crop.bottom),
            text(FIT, self.fit.name()),
            flag(FLIP_HORIZONTAL, self.orientation.flip_horizontal),
            flag(FLIP_VERTICAL, self.orientation.flip_vertical),
            number(QUARTER_TURNS, f64::from(self.orientation.quarter_turns)),
        ]);
        if let Some(info) = self.info {
            data.extend([
                number(RATE_FRAMES, f64::from(info.rate.frames)),
                number(RATE_PER, f64::from(info.rate.per)),
                number(WIDTH, f64::from(info.width)),
                number(HEIGHT, f64::from(info.height)),
                number(PIXEL_ASPECT, info.pixel_aspect),
                number(FRAMES, info.frames as f64),
                flag(HAS_AUDIO, info.has_audio),
            ]);
        }
        if let Some(audio) = self.audio {
            data.insert(AUDIO.to_string(), KindValue::Number(audio.0 as f64));
        }
        data
    }

    /// A video item playing this, on `track` at `position` for `length` seconds.
    pub fn item(&self, id: ItemId, track: TrackId, position: f64, length: f64) -> Item {
        Item {
            data: self.to_data(),
            ..Item::new(id, track, KIND, position, length)
        }
    }

    /// The video fields of `item`, if it's a readable video item.
    pub fn of(item: &Item) -> Option<VideoItem> {
        (item.kind == KIND).then(|| VideoItem::from_data(&item.data)).flatten()
    }
}

#[cfg(test)]
mod tests;
