//! Handing the timeline's picture edit to other software: the edit as a
//! list of events ([`EditList`]), worked out from the project by one pure
//! function ([`edit_list`]), and written as a CMX3600 EDL ([`cmx3600`]),
//! the plain text list every editor reads.
//!
//! **What's in it.** One video track, flattened: at each project frame, the
//! item that's on top there ([`video_item::timing::showing_at`]) is what
//! the list says plays. Each run of frames with the same item on top is one
//! clip: its source in and out (frames of its media), its record in and
//! out (frames of the project), its play rate, and its fades (when the run
//! begins or ends where the item does). Gaps are black: no event.
//!
//! **Sound.** A clip whose item has its sound linked (an audio item playing
//! the same file in sync: `video_item::keep_linked`) is written on channel
//! `B`, picture and the first audio channel together, so the editor takes
//! both from the same source; one without is picture only, `V`.
//!
//! **What isn't.** Opacity, crop, fit and turns (an EDL has nowhere to put
//! them: OTIO or FCPXML would, and neither is small), what's underneath a
//! see-through item, sound not linked to a picture, and items whose media hasn't been looked at yet (their frames
//! aren't known: listed in [`EditList::left_out`]). Fading to transparent
//! is written as fading to black, the one fade an EDL has. Timecode counts
//! without dropping frames (`FCM: NON-DROP FRAME`), at 30 a second for 29.97.

use std::fmt::Write as _;

use item::{Item, ItemId};
use media::MediaId;
use track::TrackId;
use video::{FrameRate, ON_A_FRAME, floor, round};
use video_item::{FadeTo, VideoItem, timing::showing_at};

/// One clip of the edit.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// The item it comes from.
    pub item: ItemId,
    pub source: MediaId,
    /// The source's own rate: its in and out are frames at this rate.
    pub source_rate: FrameRate,
    /// The first source frame played, and the one after the last.
    pub source_in: u64,
    pub source_out: u64,
    /// The first project frame it's on, and the one after the last.
    pub record_in: u64,
    pub record_out: u64,
    /// How fast it plays: 1 as recorded.
    pub rate: f64,
    /// Project frames of fade at its start and its end.
    pub fade_in: u64,
    pub fade_out: u64,
    pub fade_to: FadeTo,
    /// Its item's sound is linked (and still there): written as picture
    /// and sound, channel `B`.
    pub sound: bool,
}

/// A timeline's picture edit, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct EditList {
    pub title: String,
    /// The project's frame rate: record in and out are frames at this rate.
    pub rate: FrameRate,
    pub clips: Vec<Clip>,
    /// Video items that couldn't be placed: their media hasn't been looked at.
    pub left_out: Vec<ItemId>,
}

/// The first project frame starting at or after `seconds`.
fn first_frame_from(rate: FrameRate, seconds: f64) -> i64 {
    -(floor(-rate.frames_in(seconds) + ON_A_FRAME) as i64)
}

/// The project's picture edit at `rate` frames a second: the video items
/// in `items`, stacked by the track list `tracks` (top first).
pub fn edit_list(title: &str, items: &[Item], tracks: &[TrackId], rate: FrameRate) -> EditList {
    let video: Vec<(&Item, VideoItem)> = items.iter().filter_map(|item| Some((item, VideoItem::of(item)?))).collect();
    let left_out = video
        .iter()
        .filter(|(_, video)| video.info.is_none())
        .map(|(item, _)| item.id)
        .collect();
    let placed: Vec<&Item> = video
        .iter()
        .filter(|(_, video)| video.info.is_some())
        .map(|(item, _)| *item)
        .collect();
    // The top item only changes where an item starts or ends.
    let mut edges: Vec<i64> = placed
        .iter()
        .flat_map(|item| [first_frame_from(rate, item.position), first_frame_from(rate, item.end())])
        .map(|frame| frame.max(0))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut clips: Vec<Clip> = Vec::new();
    for pair in edges.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let Some(top) = showing_at(placed.iter().copied(), tracks, rate.seconds(from)).first().copied() else {
            continue;
        };
        if let Some(last) = clips
            .last_mut()
            .filter(|last| last.item == top.id && last.record_out == from as u64)
        {
            last.record_out = to as u64;
            continue;
        }
        clips.push(clip(top, rate, from, to));
    }
    for clip in &mut clips {
        let item = placed.iter().find(|item| item.id == clip.item).expect("a clip is of a placed item");
        let video = VideoItem::of(item).expect("placed items are video");
        let info = video.info.expect("placed items are looked at");
        let seconds = (clip.record_out - clip.record_in) as f64 / rate.fps();
        clip.source_out = clip.source_in + round(seconds * info.rate.fps() * item.rate) as u64;
        let starts = clip.record_in as i64 == first_frame_from(rate, item.position);
        let ends = clip.record_out as i64 == first_frame_from(rate, item.end());
        clip.fade_in = if starts {
            round(rate.frames_in(item.fade_in.seconds)) as u64
        } else {
            0
        };
        clip.fade_out = if ends {
            round(rate.frames_in(item.fade_out.seconds)) as u64
        } else {
            0
        };
        clip.fade_to = video.fade_to;
        clip.sound = video.audio.is_some_and(|audio| items.iter().any(|item| item.id == audio));
    }
    EditList {
        title: title.into(),
        rate,
        clips,
        left_out,
    }
}

/// A clip of `item` from project frame `from` to `to`; its source out and
/// fades are filled in once its run is whole.
fn clip(item: &Item, rate: FrameRate, from: i64, to: i64) -> Clip {
    let video = VideoItem::of(item).expect("only video is placed");
    let info = video.info.expect("only looked-at video is placed");
    let content = item.offset + (rate.seconds(from) - item.position) * item.rate;
    Clip {
        item: item.id,
        source: video.source,
        source_rate: info.rate,
        source_in: info.rate.frame_at(content).max(0) as u64,
        source_out: 0,
        record_in: from as u64,
        record_out: to as u64,
        rate: item.rate,
        fade_in: 0,
        fade_out: 0,
        fade_to: video.fade_to,
        sound: false,
    }
}

/// `frames` as timecode counting `base` frames a second, without dropping.
pub fn timecode(frames: u64, base: u32) -> String {
    let base = u64::from(base.max(1));
    let (seconds, frame) = (frames / base, frames % base);
    format!("{:02}:{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60, frame)
}

/// The reel every file-based clip has in an EDL: "AX", auxiliary source.
const REEL: &str = "AX";
/// Black, the other side of a fade.
const BLACK: &str = "BL";

/// One event line.
fn event(out: &mut String, number: usize, reel: &str, channel: &str, transition: &str, source: (String, String), record: (String, String)) {
    let (kind, frames) = transition.split_once(' ').unwrap_or((transition, ""));
    let _ = writeln!(
        out,
        "{number:03}  {reel:<8} {channel:<5} {kind:<4} {frames:>3} {} {} {} {}",
        source.0, source.1, record.0, record.1
    );
}

/// The list as a CMX3600 EDL, with record timecode starting at
/// `record_start` project frames (an hour, by custom: `rate.timecode_base()
/// × 3600`). A fade in is a dissolve from black; a fade out, one to black.
pub fn cmx3600(list: &EditList, record_start: u64) -> String {
    let base = list.rate.timecode_base();
    let rec = |frames: u64| timecode(record_start + frames, base);
    let mut out = format!("TITLE: {}\nFCM: NON-DROP FRAME\n", list.title);
    let mut number = 0;
    for clip in &list.clips {
        let src = |frames: u64| timecode(frames, clip.source_rate.timecode_base());
        // Source frames played over `frames` project frames.
        let source_frames = |frames: u64| {
            ((clip.source_out - clip.source_in) * frames)
                .checked_div(clip.record_out - clip.record_in)
                .unwrap_or(0)
        };
        let cut_at = clip.record_out - clip.fade_out;
        let source_cut = clip.source_out - source_frames(clip.fade_out);
        let channel = if clip.sound { "B" } else { "V" };
        out.push('\n');
        number += 1;
        if clip.fade_in > 0 {
            event(
                &mut out,
                number,
                BLACK,
                channel,
                "C",
                (src(0), src(0)),
                (rec(clip.record_in), rec(clip.record_in)),
            );
            let transition = format!("D {:03}", clip.fade_in);
            event(
                &mut out,
                number,
                REEL,
                channel,
                &transition,
                (src(clip.source_in), src(source_cut)),
                (rec(clip.record_in), rec(cut_at)),
            );
        } else {
            event(
                &mut out,
                number,
                REEL,
                channel,
                "C",
                (src(clip.source_in), src(source_cut)),
                (rec(clip.record_in), rec(cut_at)),
            );
        }
        if clip.rate != 1.0 {
            let fps = clip.source_rate.fps() * clip.rate;
            let _ = writeln!(out, "M2   {REEL:<8} {fps:05.1}                {}", src(clip.source_in));
        }
        let _ = writeln!(out, "* FROM CLIP NAME: {}", clip.source.0);
        if clip.fade_out > 0 {
            number += 1;
            out.push('\n');
            event(
                &mut out,
                number,
                REEL,
                channel,
                "C",
                (src(source_cut), src(source_cut)),
                (rec(cut_at), rec(cut_at)),
            );
            let transition = format!("D {:03}", clip.fade_out);
            event(
                &mut out,
                number,
                BLACK,
                channel,
                &transition,
                (src(0), src(clip.fade_out)),
                (rec(cut_at), rec(clip.record_out)),
            );
            let _ = writeln!(out, "* FROM CLIP NAME: {}", clip.source.0);
            let _ = writeln!(out, "* TO CLIP NAME: BLACK");
        }
    }
    out
}

#[cfg(test)]
mod tests;
