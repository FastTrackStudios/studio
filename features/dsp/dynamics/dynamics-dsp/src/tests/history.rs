//! A trace keeps time at any block size and rate, and loses no peak.

use crate::history::{History, NO_LEVEL_DB, POINTS, Pace, Point, SECONDS};

fn block(db: f32) -> Point {
    Point {
        input_db: db,
        output_db: db - 6.0,
        reduction_db: 6.0,
    }
}

/// One loud block, then quiet ones in blocks of `frames`: how many seconds
/// it stays in the trace.
fn seen_for(rate: f64, frames: usize) -> f64 {
    let (mut pace, history) = (Pace::new(rate), History::default());
    // Not at a point's edge.
    for _ in 0..7 {
        history.play(pace.begun(frames), block(-60.0));
    }
    history.play(pace.begun(frames), block(-3.0));
    let mut played = 0;
    while history.read().iter().any(|p| p.input_db == -3.0) {
        history.play(pace.begun(frames), block(-60.0));
        played += frames;
    }
    played as f64 / rate
}

#[test]
fn the_trace_covers_the_same_time_at_every_block_size_and_rate() {
    for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        for frames in [1, 16, 64, 256, 480, 1_024, 2_048, 8_192] {
            let (seconds, block_s) = (seen_for(rate, frames), frames as f64 / rate);
            // A point and a block: where in its point the peak fell.
            let slack = SECONDS / POINTS as f64 + 2.0 * block_s;
            assert!(
                (seconds - SECONDS).abs() <= slack,
                "{frames} frames at {rate} Hz: {seconds} s"
            );
        }
    }
}

#[test]
fn a_long_run_of_blocks_keeps_exact_time() {
    for (rate, frames) in [(44_100.0, 441), (48_000.0, 256), (48_000.0, 4_096)] {
        let mut pace = Pace::new(rate);
        let blocks = (rate * 640.0) as usize / frames;
        let begun: usize = (0..blocks).map(|_| pace.begun(frames)).sum();
        let wanted = 640.0 * POINTS as f64 / SECONDS;
        let block = (frames as f64 / rate * POINTS as f64 / SECONDS).max(1.0) + 1.0;
        assert!((begun as f64 - wanted).abs() <= block, "{begun} points, wanted {wanted}");
    }
}

#[test]
fn a_point_keeps_the_loudest_and_the_largest_change_of_its_blocks() {
    let history = History::default();
    let point = |input_db, output_db, reduction_db| Point {
        input_db,
        output_db,
        reduction_db,
    };
    history.play(0, point(-20.0, -30.0, 1.0));
    history.play(0, point(-3.0, -9.0, -8.0));
    history.play(0, point(-40.0, -5.0, 2.0));
    assert_eq!(history.read()[POINTS - 1], point(-3.0, -5.0, -8.0));
    history.play(1, point(-50.0, -50.0, 0.0));
    let read = history.read();
    assert_eq!(read[POINTS - 2], point(-3.0, -5.0, -8.0));
    assert_eq!(read[POINTS - 1], point(-50.0, -50.0, 0.0));
    assert_eq!(read[0].input_db, NO_LEVEL_DB);
}

#[test]
fn a_block_longer_than_the_whole_trace_fills_it() {
    let history = History::default();
    history.play(3 * POINTS + 5, block(-12.0));
    assert!(history.read().iter().all(|p| *p == block(-12.0)));
    assert_eq!(history.newest(), 3 * POINTS + 5);
}
