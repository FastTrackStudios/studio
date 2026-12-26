//! The open song's tempo changes, worked out on the control side for the
//! real-time one: what the timeline says the tempo and the beat are.

use tempo_map::{TempoMap, TempoShape};
use time::{Beats, Seconds};
use transport::{MAX_BPM, MIN_BPM};

/// A song whose tempo changes: its map, and the beats passed at each point.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    map: TempoMap,
    beats: Vec<f64>,
    /// The tempo it starts at, as the transport is set to it.
    opening: f64,
}

impl Song {
    /// `None` for a song at one tempo: the transport's own is all it needs.
    pub(crate) fn of(map: &TempoMap) -> Option<Song> {
        let opening = map.tempo_at(Seconds(0.0));
        if map.points().iter().all(|point| point.bpm == opening) {
            return None;
        }
        Some(Song {
            beats: map.points().iter().map(|point| map.beats_at(Seconds(point.at)).0).collect(),
            opening: opening.clamp(MIN_BPM, MAX_BPM),
            map: map.clone(),
        })
    }

    /// The tempo of the `long` seconds from `from`, and the quarter notes
    /// passed at `from` beyond what that tempo makes of its time. `bpm` is
    /// the transport's: one set by hand, not the song's opening one, stands.
    /// Real-time safe.
    ///
    /// Across a change, or on a ramp, it's the mean: the next stretch
    /// starts on the beat this one ends on.
    pub(crate) fn at(&self, from: f64, long: f64, bpm: f64) -> (f64, f64) {
        if bpm != self.opening {
            return (bpm, 0.0);
        }
        let points = self.map.points();
        let next = points.partition_point(|point| point.at <= from);
        let holds = |n: usize| n == points.len() || n == 0 || points[n - 1].shape == TempoShape::Hold;
        let steady = holds(next) && points.get(next).is_none_or(|point| point.at >= from + long);
        let passed = self.beats_at(from).0;
        let tempo = if steady || long <= 0.0 {
            self.map.tempo_at(Seconds(from))
        } else {
            (self.beats_at(from + long).0 - passed) * 60.0 / long
        };
        (tempo, passed - from * tempo / 60.0)
    }

    /// As [`TempoMap::beats_at`], going on from the last point; before the
    /// start, on at the opening tempo.
    fn beats_at(&self, at: f64) -> Beats {
        let points = self.map.points();
        let next = points.partition_point(|point| point.at <= at);
        let Some(last) = next.checked_sub(1) else {
            return Beats(at * self.map.bpm / 60.0);
        };
        let since = at - points[last].at;
        let mean = match points[last].shape {
            _ if next == points.len() => points[last].bpm,
            TempoShape::Hold => points[last].bpm,
            // A straight ramp's mean is halfway between its ends.
            TempoShape::Linear => (points[last].bpm + self.map.tempo_at(Seconds(at))) / 2.0,
            TempoShape::Bezier => return self.map.beats_at(Seconds(at)),
        };
        Beats(self.beats[last] + since * mean / 60.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempo_map::{TempoPoint, TimeSignature};

    fn song(points: &[(f64, f64, TempoShape)]) -> Song {
        let points = points.iter().map(|&(at, bpm, shape)| TempoPoint {
            shape,
            ..TempoPoint::new(at, bpm)
        });
        Song::of(&TempoMap::from_points(120.0, TimeSignature::COMMON, points)).expect("its tempo changes")
    }

    #[test]
    fn a_song_at_one_tempo_needs_no_map() {
        assert_eq!(Song::of(&TempoMap::constant(93.0, TimeSignature::COMMON)), None);
    }

    #[test]
    fn each_stretch_starts_on_the_beat_the_last_ended_on() {
        use TempoShape::{Bezier, Hold, Linear};
        let song = song(&[(2.0, 90.0, Hold), (4.0, 100.0, Linear), (8.0, 60.0, Bezier), (10.0, 140.0, Hold)]);
        let long = 512.0 / 48_000.0;
        let mut ended: Option<f64> = None;
        for n in 0..1_200 {
            let from = f64::from(n) * long;
            let (bpm, past) = song.at(from, long, 120.0);
            let starts = from * bpm / 60.0 + past;
            assert!((starts - song.map.beats_at(Seconds(from)).0).abs() < 1e-6, "at {from}: {starts}");
            if let Some(ended) = ended {
                assert!((starts - ended).abs() < 1e-6, "at {from}: {ended} then {starts}");
            }
            ended = Some(starts + long * bpm / 60.0);
        }
        assert_eq!(song.at(3.0, long, 120.0).0, 90.0, "a held tempo is itself, not nearly");
        assert_eq!(song.at(11.0, long, 120.0).0, 140.0);
    }

    #[test]
    fn a_tempo_set_by_hand_stands() {
        assert_eq!(song(&[(2.0, 90.0, TempoShape::Hold)]).at(3.0, 0.01, 77.0), (77.0, 0.0));
    }
}
