//! Time on the project's ruler, as frames of a video item's source, and
//! which item is on top.
//!
//! **The mapping.** At a time `t` inside an item, its content is at
//! `offset + (t − position) × rate` seconds, and the frame showing is the
//! last source frame to have started by then ([`FrameRate::frame_at`]). A
//! time within a millionth of a frame of a frame's start counts as on it,
//! so `n / rate` lands on frame `n` despite rounding. Past the end of its
//! media an item shows nothing (as audio is silent there).
//!
//! **At a rate mismatch** (24 fps media in a 30 fps project, say) no frame
//! is blended or interpolated: output frame `n` starts at `n / project
//! rate`, and shows the source frame showing then. 24 into 30 repeats every
//! fourth frame (0 0 1 2 3 4 4 5 …); 30 into 24 skips every fifth.
//!
//! **Beats.** Positions are seconds today. When an item's timebase can be
//! beats (`rw/midi-timebase`), its position and length become beats; the
//! project's tempo map turns `t` into seconds first and everything here is
//! unchanged, so through a tempo change the picture keeps its speed and the
//! item's ends follow the beat. A video item that should keep its place in
//! seconds whatever the tempo (the usual case) stays time-based.
//!
//! **On top.** Where several video items overlap, the one on the track
//! highest in the track list is on top (REAPER's rule, and a mixer's: the
//! top track wins); on one track, the one that started latest, then the
//! larger id. Muted items don't show.

use alloc::vec::Vec;

use item::Item;
use track::TrackId;
use video_device::FrameRate;

use crate::KIND;

/// Where `item`'s content is at `t`, in seconds of content, if `t` is
/// inside it.
pub fn content_at(item: &Item, t: f64) -> Option<f64> {
    (t >= item.position && t < item.end()).then(|| item.offset + (t - item.position) * item.rate)
}

/// The source frame `item` (whose media runs at `rate` for `frames`
/// frames) shows at `t` seconds on the ruler; `None` outside the item or
/// past its media's end.
pub fn source_frame(item: &Item, rate: FrameRate, frames: u64, t: f64) -> Option<u64> {
    let frame = rate.frame_at(content_at(item, t)?);
    u64::try_from(frame).ok().filter(|frame| *frame < frames)
}

/// The source frame shown on the project's output frame `n`, at `project`
/// frames a second: what's showing when that frame starts.
pub fn frame_for_output(item: &Item, rate: FrameRate, frames: u64, project: FrameRate, n: i64) -> Option<u64> {
    source_frame(item, rate, frames, project.seconds(n))
}

/// Where on the ruler source frame `frame` starts showing (it may be
/// outside the item).
pub fn frame_starts(item: &Item, rate: FrameRate, frame: i64) -> f64 {
    item.position + (rate.seconds(frame) - item.offset) / item.rate
}

/// Whether `t` is where one of `item`'s source frames starts.
pub fn is_frame_start(item: &Item, rate: FrameRate, t: f64) -> bool {
    rate.is_on_a_frame(item.offset + (t - item.position) * item.rate)
}

/// Where the source frame showing at `t` started: the time to split at to
/// cut just before the frame on screen. `t` itself if it's outside the item.
pub fn start_of_frame_at(item: &Item, rate: FrameRate, t: f64) -> f64 {
    content_at(item, t).map_or(t, |content| frame_starts(item, rate, rate.frame_at(content)))
}

/// The video items showing at `t`, top first: by the track list's order
/// (`tracks`, top track first), then on one track the latest-starting,
/// then the larger id. Muted items and items on unlisted tracks don't show.
pub fn showing_at<'a>(items: impl IntoIterator<Item = &'a Item>, tracks: &[TrackId], t: f64) -> Vec<&'a Item> {
    let mut showing: Vec<(usize, &Item)> = items
        .into_iter()
        .filter(|item| item.kind == KIND && !item.muted && content_at(item, t).is_some())
        .filter_map(|item| Some((tracks.iter().position(|track| *track == item.track)?, item)))
        .collect();
    showing.sort_by(|(a_track, a), (b_track, b)| {
        a_track
            .cmp(b_track)
            .then(b.position.total_cmp(&a.position))
            .then(b.id.cmp(&a.id))
    });
    showing.into_iter().map(|(_, item)| item).collect()
}
