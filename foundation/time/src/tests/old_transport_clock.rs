//! Old Studio's transport clock tests, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/transport_engine/clock.rs`
//! (`SampleClock`), against [`SampleRate`], which now turns samples into
//! seconds and back for everyone.

use crate::{SampleRate, Samples, Seconds};

/// Old `samples_seconds_roundtrip_48k`.
#[test]
fn samples_seconds_roundtrip_48k() {
    let rate = SampleRate::constant(48_000);
    for s in [0i64, 1, 48_000, 96_000, 1_234_567] {
        let back = rate.samples(rate.seconds(Samples(s)));
        assert_eq!(back.0, s, "roundtrip failed at {s}");
    }
}

/// Old `samples_seconds_roundtrip_44_1k`.
#[test]
fn samples_seconds_roundtrip_44_1k() {
    let rate = SampleRate::constant(44_100);
    for s in [0i64, 1, 44_100, 88_200, 1_234_567] {
        assert_eq!(rate.samples(rate.seconds(Samples(s))).0, s);
    }
}

/// Old `negative_samples`: before the start is negative time.
#[test]
fn negative_samples() {
    let Seconds(s) = SampleRate::constant(48_000).seconds(Samples(-48_000));
    assert!((s - -1.0).abs() < 1e-9);
}
