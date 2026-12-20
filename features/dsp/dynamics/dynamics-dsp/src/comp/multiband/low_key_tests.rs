use super::*;

fn low_band() -> MultibandConfig {
    let mut cfg = MultibandConfig {
        count: 2,
        lookahead_ms: 1.0,
        ..Default::default()
    };
    cfg.edges[0] = 120.0;
    cfg.bands[1].bypass = true;
    cfg.bands[0].controls = ProCControls {
        threshold_db: -50.16,
        ratio: 3.0,
        range_db: 6.0,
        attack_ms: 0.8,
        release_ms: 30.0,
        sc_source: SidechainSource::External,
        sidechain_lp_hz: 137.87,
        ..Default::default()
    };
    cfg
}

#[test]
fn open_key_passes_sub_bass_and_rolls_off_at_the_requested_corner() {
    let mut bank = MultiBandCompressor::new(48_000.0);
    let mut cfg = low_band();
    bank.apply(cfg);
    let cell = &bank.processors[0];
    assert!(cell.sidechain_magnitude_db(20.0).abs() < 0.01);
    assert!((cell.sidechain_magnitude_db(137.87) + 3.01).abs() < 0.02);
    assert!(cell.sidechain_magnitude_db(275.74) < -23.0);

    cfg.bands[0].controls.sidechain_hp_hz = 60.0;
    bank.apply(cfg);
    assert!(bank.processors[0].sidechain_magnitude_db(20.0) < -9.0);
}

fn release_after_burst(frames: usize) -> f64 {
    let mut bank = MultiBandCompressor::new(48_000.0);
    bank.apply(low_band());
    // At 48 kHz a 60 Hz sine lasts 800 frames per cycle.
    let tone = |i: usize| 0.2 * (std::f64::consts::TAU * i as f64 / 800.0).sin();
    for i in 0..frames {
        bank.process_frame([tone(i); 2], [tone(i); 2]);
    }
    assert!(bank.reduction[0] > 5.0);
    for i in frames..frames + 4800 {
        bank.process_frame([tone(i); 2], [0.0; 2]);
    }
    bank.reduction[0]
}

#[test]
fn short_keys_recover_faster_than_sustained_keys_after_100_ms() {
    let short = release_after_burst(960);
    let sustained = release_after_burst(28_800);
    assert!(short < 1.8, "{short}");
    assert!((2.5..4.0).contains(&sustained), "{sustained}");
}

#[test]
fn low_key_reconfiguration_and_reset_are_allocation_free() {
    let mut bank = MultiBandCompressor::new(48_000.0);
    let mut cfg = low_band();
    dsp_core::golden::assert_no_alloc(|| {
        bank.apply(cfg);
        for _ in 0..4800 {
            bank.process_frame([0.1; 2], [0.2; 2]);
        }
        cfg.bands[0].controls.release_ms = 40.0;
        bank.apply(cfg);
        bank.reset();
        for i in 0..4800 {
            let out = bank.process_frame([0.1; 2], [0.0; 2]);
            assert_eq!(out, [if i < 48 { 0.0 } else { 0.1 }; 2]);
        }
        cfg.bands[0].controls.sc_source = SidechainSource::Internal;
        bank.apply(cfg);
        bank.process_frame([0.1; 2], [0.0; 2]);
    });
}
