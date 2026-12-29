//! The trace a panel draws across its whole width: it keeps time with the
//! song, and says where the beats fell.

use dynamics_dsp::history::{FINE_POINTS, FINE_SECONDS, Point};
use time::Samples;
use transport::{Meter, Run};

use crate::beats::beat_in;
use dynamics_dsp::trace::{Trace, pace};

const RATE: f64 = 48_000.0;

/// `seconds` of a song in `meter` at `bpm`, in blocks of 256 frames.
fn played(seconds: f64, bpm: f64, meter: Meter) -> Vec<f64> {
    let (trace, mut pace) = (Trace::default(), pace(RATE));
    let mut position = 0;
    while (position as f64) < seconds * RATE {
        let run = Run {
            frames: 256,
            position: Samples(position),
            playing: true,
            bpm,
            meter,
            ..Run::default()
        };
        trace.play(pace.begun(256), Point::default(), beat_in(&[run], RATE));
        position += 256;
    }
    let feeds = trace.feeds();
    feeds.into_iter().find(|(name, _)| name == "beat_trace").expect("beats").1
}

#[test]
fn beats_and_bars_stand_where_they_were_played() {
    let meter = Meter {
        numerator: 3,
        ..Meter::COMMON
    };
    let beats = played(12.0, 120.0, meter);
    let point = FINE_SECONDS / FINE_POINTS as f64;
    let marks: Vec<(f64, f64)> = beats
        .iter()
        .enumerate()
        .filter(|(_, v)| **v > 0.0)
        .map(|(i, v)| (12.0 - (FINE_POINTS - i) as f64 * point, *v))
        .collect();
    assert_eq!(marks.len(), 14, "half a second apart: {marks:?}");
    for (at, kind) in marks {
        let beat = (at / 0.5).round();
        assert!((at - beat * 0.5).abs() <= 2.0 * point, "a mark at {at} s");
        assert_eq!(kind, if beat as i64 % 3 == 0 { 2.0 } else { 1.0 }, "at {at} s");
    }
}

#[test]
fn a_song_that_stands_still_has_no_beats() {
    let run = Run {
        frames: 256,
        playing: false,
        ..Run::default()
    };
    assert_eq!(beat_in(&[run], RATE), 0);
}
