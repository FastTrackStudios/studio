//! A biased stage with nothing going in.

use crate::preamp::ClassAPreamp;

/// The bias never leaves the box, not at the first sample either: a patch
/// come to starts with no thump, new or reset.
#[test]
fn a_biased_stage_starts_silent() {
    let mut stage = ClassAPreamp::new(48_000.0);
    (stage.q_point, stage.drive) = (0.4, 2.0);
    for _ in 0..2 {
        for sample in 0..64 {
            let out = stage.process_wet(0, 0.0);
            assert!(out.abs() < 1e-6, "{out} at {sample}");
        }
        for _ in 0..64 {
            let _ = stage.process_wet(0, 0.5);
        }
        stage.reset();
    }
}
