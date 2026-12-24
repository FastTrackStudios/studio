//! Old Studio's transport tempo-map tests, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/transport_engine/tempo_map.rs`
//! (`StaticTempoMap`, `DynamicTempoMap`, `build_dynamic_from_time_bpm`),
//! against [`TempoMap`], which now holds the song's tempo for everyone
//! (`TempoMap::from_points` is `build_dynamic_from_time_bpm`). Samples are
//! the old tests' unit: seconds at 48 kHz, through `time::SampleRate`.

extern crate std;
#[allow(unused_imports)]
use std::{
    borrow::ToOwned,
    boxed::Box,
    eprintln, format, println,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use crate::{TempoMap, TempoPoint, TimeSignature};
use time::{Beats, SampleRate, Samples};

const RATE: SampleRate = SampleRate::constant(48_000);

fn map(bpm: f64, points: &[(f64, f64)]) -> TempoMap {
    TempoMap::from_points(bpm, TimeSignature::COMMON, points.iter().map(|&(at, bpm)| TempoPoint::new(at, bpm)))
}

/// Beat `beats` in samples (the old `musical_to_samples`).
fn samples_at(map: &TempoMap, beats: f64) -> i64 {
    RATE.samples(map.seconds_at(Beats(beats))).0
}

/// Old `static_map_roundtrip`: 120 BPM, a beat is half a second.
#[test]
fn static_map_roundtrip() {
    let map = TempoMap::constant(120.0, TimeSignature::COMMON);
    let Beats(beats) = map.beats_at(RATE.seconds(Samples(24_000)));
    assert!((beats - 1.0).abs() < 1e-9);
    assert_eq!(samples_at(&map, beats), 24_000);
}

// Old `static_map_varispeed` (at twice the speed a beat passes in 12,000
// samples) is the transport's now, whose play rate it is:
// `transport-engine/tests/old_transport_engine.rs: static_map_varispeed`.

/// Old `build_from_time_bpm_handles_origin_point`: 120 from 0 s, 60 from
/// 2 s.
#[test]
fn build_from_time_bpm_handles_origin_point() {
    let map = map(120.0, &[(0.0, 120.0), (2.0, 60.0)]);
    assert_eq!(samples_at(&map, 4.0), 96_000, "2 s at 120 is 4 beats");
    assert_eq!(samples_at(&map, 5.0), 144_000, "one more at 60 is a second more");
}

/// Old `build_from_time_bpm_takes_a_step_as_the_last_point_at_its_moment`:
/// a step written as two points at one time (the tempo left, the tempo
/// taken), and a pair at the origin too.
#[test]
fn build_from_time_bpm_takes_a_step_as_the_last_point_at_its_moment() {
    let map = map(120.0, &[(0.0, 120.0), (0.0, 160.0), (3.0, 160.0), (3.0, 116.0)]);
    // 3 s at 160 = 8 beats; 116 more at 116 = +60 s.
    assert_eq!(samples_at(&map, 8.0 + 116.0), 63 * 48_000);
}

/// Old `build_from_time_bpm_prepends_synthetic_when_first_offset`: before
/// the first point (60 at 1 s) the song's own tempo (120) plays.
#[test]
fn build_from_time_bpm_prepends_synthetic_when_first_offset() {
    let map = map(120.0, &[(1.0, 60.0)]);
    // 1 s at 120 = 2 beats, then a beat at 60 = 2 s in all.
    assert_eq!(samples_at(&map, 3.0), 96_000);
}

/// Old `build_from_time_bpm_takes_points_in_time_order`.
#[test]
fn build_from_time_bpm_takes_points_in_time_order() {
    let map = map(120.0, &[(2.0, 60.0), (0.0, 120.0)]);
    assert_eq!(samples_at(&map, 5.0), 144_000);
}

/// Old `build_from_time_bpm_keeps_the_later_of_points_at_one_time`.
#[test]
fn build_from_time_bpm_keeps_the_later_of_points_at_one_time() {
    let later = map(120.0, &[(0.0, 120.0), (2.0, 60.0), (2.0, 90.0)]);
    // 2 s at 120 = 4 beats; 3 more at 90 = +2 s.
    assert_eq!(samples_at(&later, 7.0), 192_000);
    // Two at the origin as well: the later (120) from the start.
    let origin = map(100.0, &[(0.0, 100.0), (0.0, 120.0), (1.0, 60.0)]);
    assert_eq!(origin.points().len(), 2);
    assert_eq!(samples_at(&origin, 2.0), 48_000, "the first second at 120");
}

/// Old `dynamic_map_two_segments`: beats 0 to 4 at 120 (half a second
/// each), then 60. The old map placed its keyframes in beats (beat 4); a
/// point now sits at its time (2 s, where beat 4 falls at 120).
#[test]
fn dynamic_map_two_segments() {
    let map = map(120.0, &[(0.0, 120.0), (2.0, 60.0)]);
    let at_4 = samples_at(&map, 4.0);
    assert_eq!(at_4, 96_000, "beat 4 is 2.0 s");
    let at_5 = samples_at(&map, 5.0);
    assert_eq!(at_5, 144_000, "beat 5 is 3.0 s");
    let Beats(back) = map.beats_at(RATE.seconds(Samples(at_5)));
    assert!((back - 5.0).abs() < 1e-9, "round trip: {back}");
}
