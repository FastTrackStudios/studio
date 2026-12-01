//! The `analysis` contract's hit-detector parameters start where
//! `Settings::default()` does: trusting the trigger where it works, each mic
//! fitted to its trigger (no fixed gate), crest 5 dB, 40 ms between hits, a
//! trigger spike counted 24 dB under its loudest.

use analysis::{FIT_EACH_MIC_DB, Trust, id};
use hits_dsp::Settings;

#[test]
fn the_contracts_defaults_are_the_detectors() {
    let all = analysis::parameters();
    let default = |name: &str| all[analysis::position(name).expect("a hit setting")].default;
    let settings = Settings::default();
    assert_eq!(Trust::from_index(default(id::TRUST) as usize), settings.trust);
    assert_eq!(default(id::THRESHOLD) >= FIT_EACH_MIC_DB, settings.gate.is_none());
    assert_eq!(default(id::CREST), settings.crest_db);
    assert!((default(id::RETRIGGER) / 1000.0 - settings.retrig_secs).abs() < 1e-12);
    assert_eq!(default(id::TRIGGER_UNDER), settings.trigger_under_db);
}
