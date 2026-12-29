//! What stays on its beat when the tempo changes, as the items of a song on
//! beats do ([`timebase::Placed::retime`]): the later tempo changes, the
//! markers, regions and key changes. They go by the project's timebase; an
//! envelope goes by its track's (`Automation::retimed`).

use alloc::vec::Vec;

use marker::{Marker, Marks, Region};
use song_key::{KeyChange, SongKey};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TimeSignature};
use time::Seconds;

use crate::ProjectState;

/// Closer than this, two times are the same (seconds): one that didn't move
/// keeps the number it had.
const SAME: f64 = 1e-9;

fn keep_if_close(was: f64, now: f64) -> f64 {
    if (was - now).abs() <= SAME { was } else { now }
}

/// `edited`, which is `was` after an edit, each of its points on the beat
/// that was at its time.
pub(crate) fn on_their_beats(was: &TempoMap, edited: &TempoMap, action: &TempoAction) -> TempoMap {
    // An explicit edit pins its target, even if changing the end of a
    // ramp changes how many beats lead up to that point.
    let pinned = match *action {
        TempoAction::SetTempoAt { at, .. } | TempoAction::MoveTempoPoint { at, .. } => Some(at),
        TempoAction::AddTempoPoint { point } => Some(point.at),
        TempoAction::SetPointTempo { index, .. }
        | TempoAction::SetPointShape { index, .. }
        | TempoAction::SetPointSignature { index, .. } => was.points().get(index as usize).map(|point| point.at),
        _ => None,
    };
    let mut points: Vec<TempoPoint> = Vec::with_capacity(edited.points().len());
    // The song's own tempo is a change at its start.
    let mut before = TempoPoint::new(0.0, edited.bpm);
    let (mut at, mut beat) = (0.0, 0.0);
    for point in edited.points() {
        let on = was.beats_at(Seconds(point.at)).0;
        at = if pinned.is_some_and(|target| (target - point.at).abs() <= SAME) {
            point.at
        } else {
            keep_if_close(point.at, at + (on - beat) * 60.0 / mean_bpm(&before, point))
        };
        (before, beat) = (*point, on);
        points.push(TempoPoint { at, ..*point });
    }
    TempoMap::from_points(edited.bpm, edited.signature, points)
}

/// The tempo from one point to the next on average, however it gets there:
/// the beats of one second of it.
fn mean_bpm(from: &TempoPoint, to: &TempoPoint) -> f64 {
    let ends = [TempoPoint { at: 0.0, ..*from }, TempoPoint { at: 1.0, ..*to }];
    let second = TempoMap::from_points(from.bpm, TimeSignature::COMMON, ends);
    second.beats_at(Seconds(1.0)).0 * 60.0
}

/// Where what was `at` by the map `was` is by `now`, on the beat it was on.
/// Before the first beat there are none to keep.
pub(crate) fn on_its_beat(was: &TempoMap, now: &TempoMap, at: f64) -> f64 {
    if at <= 0.0 {
        at
    } else {
        keep_if_close(at, now.seconds_at(was.beats_at(Seconds(at))).0)
    }
}

impl ProjectState {
    /// Every comment's place in seconds and on its beat, by the tempo as it
    /// is: on its beat after an edit when the song's items stay on theirs
    /// (and the edit moves them, `follows`), else at its second.
    pub(crate) fn pin_comments(&mut self, follows: bool) {
        if !self.comments.is_empty() {
            let on_beats = follows && self.timebases.project.follows_beats();
            self.comments = core::mem::take(&mut self.comments).pinned(&self.tempo, on_beats);
        }
    }

    /// The marks and the keys that keep their beats, after a tempo edit
    /// (`was`: the map before it).
    pub(crate) fn keep_on_beats(&mut self, was: &TempoMap) {
        if *was == self.tempo || !self.timebases.project.follows_beats() {
            return;
        }
        let tempo = self.tempo.clone();
        let moved = |at: f64| on_its_beat(was, &tempo, at);
        let markers = self.marks.markers().iter().map(|marker| Marker {
            at: moved(marker.at),
            ..marker.clone()
        });
        let regions = self.marks.regions().iter().map(|region| Region {
            start: moved(region.start),
            end: moved(region.end),
            ..region.clone()
        });
        self.marks = Marks::from_parts(markers, regions, self.marks.lanes().iter().cloned());
        self.key = SongKey::from_changes(self.key.changes().iter().map(|change| KeyChange {
            at: moved(change.at),
            key: change.key,
        }));
    }
}
