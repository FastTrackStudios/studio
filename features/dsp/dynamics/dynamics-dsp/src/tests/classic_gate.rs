//! The plain gate: its hold.

use crate::gate::classic::{Gate, GateConfig};

/// A note dying away over the close point, dipping under it for less than
/// the hold again and again: each dip has the whole hold, and it stays open.
#[test]
fn every_dip_has_the_whole_hold() {
    let cfg = GateConfig {
        threshold_db: -20.0,
        hysteresis_db: 6.0,
        hold_ms: 30.0,
        ..GateConfig::default()
    };
    let mut gate = Gate::new(48_000.0, cfg);
    let mut run = |level: f64, ms: usize| (0..ms * 48).map(|_| gate.process_sample(level) / level).last().expect("samples");
    // Over the threshold (0.1), then between it and the close point (0.05).
    assert!(run(0.5, 50) > 0.99);
    for dip in 0..6 {
        assert!(run(0.07, 20) > 0.99, "shut before dip {dip}");
        assert!(run(0.03, 15) > 0.99, "shut in dip {dip}");
    }
    assert!(run(0.03, 400) < 0.1, "and shut once it stays under");
}
