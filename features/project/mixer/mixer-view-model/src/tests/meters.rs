//! How the meters move: their fall and their pace, with plain values.

use mixer::{Levels, StripId};
use track::TrackId;

use crate::meters::{DEFAULT_HZ, FALL_DB_PER_S, Pace, fall, rate, shown_all};

fn db(gain: f32) -> f32 {
    20.0 * gain.log10()
}

#[test]
fn a_meter_rises_with_its_reading_at_once() {
    assert_eq!(fall(0.1, 0.8, 1.0 / 60.0), 0.8);
}

#[test]
fn a_meter_falls_at_its_rate_and_never_under_the_reading() {
    let fallen = fall(1.0, 0.0, 0.5);
    assert!((db(fallen) - -FALL_DB_PER_S * 0.5).abs() < 0.01, "half a second: {} dB", db(fallen));
    assert_eq!(fall(1.0, 0.9, 0.5), 0.9, "the reading holds it up");
}

#[test]
fn a_meter_falling_comes_to_rest_and_then_stays_there() {
    let mut shown = 1.0;
    let mut frames = 0;
    while shown > 0.0 {
        shown = fall(shown, 0.0, 1.0 / 60.0);
        frames += 1;
        assert!(frames < 60 * 5, "at rest within five seconds");
    }
    assert_eq!(fall(shown, 0.0, 1.0 / 60.0), 0.0, "at rest: no more changes");
    assert_eq!(fall(0.0, 1e-5, 1.0 / 60.0), 0.0, "a reading under the scale is silence");
}

#[test]
fn each_strip_falls_from_its_own_last_levels() {
    let (a, b) = (StripId::Track(TrackId(1)), StripId::Track(TrackId(2)));
    let loud = Levels {
        peak_left: 1.0,
        peak_right: 1.0,
        ..Levels::default()
    };
    let before = vec![(a, loud), (b, Levels::default())];
    // Read in another order, both silent now.
    let now = shown_all(&before, &[(b, Levels::default()), (a, Levels::default())], 0.1);
    assert_eq!(now[0], (b, Levels::default()));
    assert_eq!(now[1].0, a);
    assert!(now[1].1.peak_left > 0.5 && now[1].1.peak_left < 1.0, "a falls from where it was");
    let new = StripId::Track(TrackId(3));
    assert_eq!(
        shown_all(&before, &[(new, loud)], 0.1),
        vec![(new, loud)],
        "a new strip shows its reading"
    );
}

/// Frames every `frame_ms` (each `jitter_ms` early or late in turn) for a
/// second, and how many of them read the meters at `hz`.
fn readings(frame_ms: f64, jitter_ms: f64, hz: u32) -> usize {
    let mut pace = Pace::default();
    (0..(1_000.0 / frame_ms).round() as usize)
        .filter(|n| {
            let wobble = if n % 2 == 0 { jitter_ms } else { -jitter_ms };
            pace.due(*n as f64 * frame_ms + wobble, hz)
        })
        .count()
}

#[test]
fn the_meters_are_read_at_their_rate_and_never_more_than_once_a_frame() {
    assert_eq!(
        readings(1_000.0 / 60.0, 0.0, DEFAULT_HZ),
        60,
        "60 Hz on a 60 Hz window: every frame"
    );
    assert_eq!(
        readings(1_000.0 / 60.0, 1.0, DEFAULT_HZ),
        60,
        "frames a little early or late still each read"
    );
    assert_eq!(
        readings(1_000.0 / 120.0, 0.0, DEFAULT_HZ),
        60,
        "60 Hz on a 120 Hz window: every other frame"
    );
    assert_eq!(readings(1_000.0 / 60.0, 0.0, 120), 60, "faster than the window: once a frame");
    assert_eq!(readings(1_000.0 / 60.0, 0.0, 15), 15);
    let at_144 = readings(1_000.0 / 144.0, 0.0, DEFAULT_HZ);
    assert!((58..=62).contains(&at_144), "60 Hz on a 144 Hz window: {at_144}");
}

#[test]
fn a_reading_after_a_pause_starts_the_grid_again() {
    let mut pace = Pace::default();
    assert!(pace.due(0.0, 60));
    assert!(pace.due(5_000.0, 60), "after five seconds of no frames");
    assert!(!pace.due(5_005.0, 60), "and not again five ms later");
}

#[test]
fn a_rate_is_kept_to_what_settings_allows() {
    assert_eq!((rate(1), rate(60), rate(1_000)), (15, 60, 120));
}
