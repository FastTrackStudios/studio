//! The `transient` contract's defaults are the shaper's own `Settings`: a
//! new block and a new shaper start at the same place.

use transient::{default, id};
use transient_dsp::Settings;

#[test]
fn the_contracts_defaults_are_the_shapers() {
    let settings = Settings::default();
    assert_eq!(default(id::ATTACK), Some(settings.attack_db));
    assert_eq!(default(id::SUSTAIN), Some(settings.sustain_db));
    assert_eq!(default(id::ATTACK_TIME), Some(settings.attack_ms));
    assert_eq!(default(id::SUSTAIN_TIME), Some(settings.sustain_ms));
    assert_eq!(default(id::KEY_WINDOW), Some(settings.key_window_ms));
}
