//! A song's arrangement as the apps that follow a song show it (Ignition,
//! Signal): the shared base on the shared timeline (`timeline-lanes`), the
//! reference's waveform (`reference-lane`) as its first lane, the sections
//! and markers on the bands over it, and under it **the app's own lanes**:
//! Ignition's lighting (`lighting-lane`), Signal's patch changes. A small
//! transport over it plays, pauses, loops the section under the playhead
//! and zooms; a click seeks.
//!
//! - [`Arrangement`]: what is drawn, built from the song base, its markers
//!   and the app's lanes ([`Arrangement::of`]).
//! - [`SongArrangement`]: the view. It asks; the app's transport does
//!   ([`Ask`]).
//! - [`section_at`], [`loop_press`], [`zoomed`], [`followed`]: every
//!   gesture's maths, as pure functions.

pub mod keys;
mod view;

use std::sync::Arc;

use media::MediaPeaks;
use song_base::SongBase;
use timeline::View;
use timeline_lanes::bands::Marker;
use timeline_lanes::{Lane, Song};

pub use self::view::SongArrangement;

/// One zoom button's step.
pub const ZOOM_STEP: f64 = 1.5;

/// What the arrangement draws: the song's bands and bars, the reference
/// lane, then the app's lanes in the order given.
#[derive(Clone, Default)]
pub struct Arrangement {
    pub song: Song,
    pub lanes: Vec<Lane>,
}

/// Never equal: what's painted (a waveform, a lighting item's clips) has
/// no equality, so an arrangement made again is a new one. A memo of one
/// (`use_memo(|| Rc::new(Arrangement::of(…)))`) tells the view each time
/// it's made, which is only when what it reads changed.
impl PartialEq for Arrangement {
    fn eq(&self, _: &Arrangement) -> bool {
        false
    }
}

impl Arrangement {
    /// `base` drawn: its sections and tempo on the bands, `markers` on the
    /// markers band, the reference's clips (their waveforms from `peaks`,
    /// asked by source) as the first lane, `lanes` (the app's) under it.
    #[must_use]
    pub fn of(base: &SongBase, markers: Vec<Marker>, peaks: &dyn Fn(&str) -> Option<Arc<MediaPeaks>>, lanes: Vec<Lane>) -> Arrangement {
        let song = Song { markers, ..Song::of(base) };
        let lanes = std::iter::once(reference_lane::lane(base, peaks)).chain(lanes).collect();
        Arrangement { song, lanes }
    }

    /// Where it ends, seconds: the song's end, else its last section's.
    #[must_use]
    pub fn end(&self) -> f64 {
        let last = self.song.regions.iter().map(|region| region.end).fold(0.0, f64::max);
        self.song.end.max(last).max(1.0)
    }
}

/// What the view asks of the app's transport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    Seek(f64),
    Play,
    Pause,
    /// Loop `start..end` and play inside it.
    Loop {
        start: f64,
        end: f64,
    },
    /// Stop looping.
    Unloop,
    /// Move the lights `ms` later (negative: earlier) against what's heard:
    /// following an outside player, its follow offset; on the app's own
    /// clock, a seek by as much. For syncing by hand.
    Nudge {
        ms: f64,
    },
}

/// The nudge's amounts, ms: the amount button steps through them.
pub const NUDGE_STEPS: [f64; 5] = [5.0, 10.0, 20.0, 50.0, 100.0];

/// The nudge's amount at first, ms.
pub const NUDGE_FIRST: f64 = 20.0;

/// The nudge amount after `now` (the next of [`NUDGE_STEPS`], round to the first).
#[must_use]
pub fn next_nudge(now: f64) -> f64 {
    NUDGE_STEPS
        .iter()
        .copied()
        .find(|step| *step > now + 1e-9)
        .unwrap_or(NUDGE_STEPS[0])
}

/// How far into a section the section-back button goes to its start
/// rather than the one before, seconds.
pub const BACK_TO_START_S: f64 = 1.0;

/// Where a section step from `at` goes: forward (`by` > 0), the next
/// section's start; back, the start of the section `at` is in when more
/// than [`BACK_TO_START_S`] into it, else the one before's. None: no
/// section that way.
#[must_use]
pub fn section_step(song: &Song, at: f64, by: isize) -> Option<f64> {
    let starts: Vec<f64> = song.regions.iter().map(|region| region.start).collect();
    if by > 0 {
        return starts.iter().copied().find(|start| *start > at + 1e-6);
    }
    let before: Vec<f64> = starts.iter().copied().filter(|start| *start <= at + 1e-6).collect();
    match before.as_slice() {
        [] => None,
        [.., last] if at - last > BACK_TO_START_S => Some(*last),
        [.., previous, _] => Some(*previous),
        [only] => Some(*only),
    }
}

/// The section (its start and end) `at` falls in, if any.
#[must_use]
pub fn section_at(song: &Song, at: f64) -> Option<(f64, f64)> {
    song.regions
        .iter()
        .find(|region| region.start <= at && at < region.end)
        .map(|region| (region.start, region.end))
}

/// What the Loop button asks with the playhead `at`: looping already, stop;
/// else loop the section under the playhead (none there: nothing).
#[must_use]
pub fn loop_press(song: &Song, at: f64, looping: bool) -> Option<Ask> {
    if looping {
        return Some(Ask::Unloop);
    }
    section_at(song, at).map(|(start, end)| Ask::Loop { start, end })
}

/// `view` zoomed by `factor` (over 1: in) keeping the second `about` where
/// it is on screen; `None` for the view means fitted, `end` seconds across
/// `width` pixels.
#[must_use]
pub fn zoomed(view: Option<&View>, end: f64, width: f64, factor: f64, about: f64) -> View {
    let now = view.cloned().unwrap_or_else(|| View {
        zoom: timeline_lanes::gesture::fit(end, width),
        ..View::default()
    });
    let zoom = (now.zoom * factor).clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
    let x = (about - now.scroll) * now.zoom;
    let scroll = (about - x / zoom).max(0.0);
    View { zoom, scroll, ..now }
}

/// While playing, the view paged on when the playhead `at` leaves it (a
/// page: the playhead at a tenth from the left); `None` when it's in view
/// or the view is fitted.
#[must_use]
pub fn followed(view: Option<&View>, width: f64, at: f64) -> Option<View> {
    let view = view?;
    let seen = width / view.zoom.max(f64::EPSILON);
    if width <= 0.0 || (view.scroll..view.scroll + seen).contains(&at) {
        return None;
    }
    Some(View {
        scroll: (at - seen * 0.1).max(0.0),
        ..view.clone()
    })
}

/// `seconds` as `m:ss.t`.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

#[cfg(test)]
mod tests;
