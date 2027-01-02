use alloc::{vec, vec::Vec};

use parameters::Reading;

use super::*;

/// An effect with one setting of each kind.
fn all() -> Vec<Parameter> {
    let root = core::f64::consts::SQRT_2;
    vec![
        Parameter::toggle("on_1", "B1 On", false),
        Parameter::choice("type_1", "B1 Type", &["Bell", "Low Shelf", "High Shelf"]),
        Parameter::new("gain_1", "B1 Gain", Unit::Decibels, -30.0, 30.0, 0.0),
        Parameter::new("gain_2", "B2 Gain", Unit::Decibels, -30.0, 30.0, 0.0),
        Parameter::new("q_1", "B1 Q", Unit::Number { decimals: 2 }, 0.025 * root, 40.0 * root, 1.0)
            .with_reading(Reading::Times(1.0 / root)),
        Parameter::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 1.0),
        Parameter::new("steps", "Steps", Unit::Number { decimals: 0 }, 1.0, 16.0, 16.0).with_steps(16),
        Parameter::toggle("a", "Same", false),
        Parameter::toggle("b", "Same", false),
    ]
}

fn ask(json: &str) -> Result<Vec<(usize, f64)>, SettingRefused> {
    let settings: BTreeMap<String, Setting> = serde_json::from_str(json).unwrap();
    settle("EQ", &all(), &settings).map(|settled| settled.into_iter().map(|one| (one.at, one.held)).collect())
}

#[test]
fn a_choice_is_set_by_name_or_by_its_place() {
    assert_eq!(ask(r#"{"type_1": "low shelf"}"#), Ok(vec![(1, 1.0)]));
    assert_eq!(ask(r#"{"type_1": 1}"#), Ok(vec![(1, 1.0)]));
    assert_eq!(ask(r#"{"type_1": "1"}"#), Ok(vec![(1, 1.0)]));
    for wrong in [
        r#"{"type_1": "shelf"}"#,
        r#"{"type_1": 3}"#,
        r#"{"type_1": 0.5}"#,
        r#"{"type_1": true}"#,
    ] {
        let why = ask(wrong).unwrap_err();
        assert!(
            matches!(&why, SettingRefused::NotAChoice { choices, .. } if choices.len() == 3),
            "{wrong}: {why}"
        );
    }
}

#[test]
fn numbers_are_in_the_unit_the_editor_shows() {
    let set = ask(r#"{"mix": 35, "gain_1": "-6 dB", "q_1": 0.5, "on_1": true}"#).unwrap();
    let root = core::f64::consts::SQRT_2;
    for ((at, held), (place, meant)) in set.iter().zip([(0, 1.0), (2, -6.0), (4, 0.5 * root), (5, 0.35)]) {
        assert_eq!(*at, place);
        assert!((held - meant).abs() < 1e-12, "{place}: {held}");
    }
    // The ends as they're shown are taken.
    assert_eq!(ask(r#"{"q_1": 40}"#), Ok(vec![(4, 40.0 * root)]));
    assert_eq!(ask(r#"{"q_1": 0.025}"#), Ok(vec![(4, 0.025 * root)]));
}

#[test]
fn one_named_by_what_its_called_is_found_if_only_one_is() {
    assert_eq!(ask(r#"{"b1 gain": 3}"#), Ok(vec![(2, 3.0)]));
    assert!(matches!(ask(r#"{"same": true}"#), Err(SettingRefused::NoSuchSetting { .. })));
    assert!(matches!(
        ask(r#"{"gain_1": 3, "B1 Gain": 4}"#),
        Err(SettingRefused::NamedTwice { .. })
    ));
}

#[test]
fn what_it_doesnt_take_is_refused_and_says_what_it_does() {
    for (wrong, says) in [
        (r#"{"gain_1": 31}"#, "gain_1 goes from -30.0 dB to 30.0 dB, not 31"),
        (r#"{"q_1": 50}"#, "q_1 goes from 0.03 to 40.00, not 50"),
        (r#"{"mix": "half"}"#, "mix can't be half: it takes a number in %"),
        (r#"{"on_1": "maybe"}"#, "on_1 can't be maybe: it takes on or off"),
        (r#"{"on_1": 2}"#, "on_1 can't be 2: it takes on or off"),
        (r#"{"steps": 4.5}"#, "steps can't be 4.5: it takes whole steps: 5 is the nearest"),
        (r#"{"gain": 3}"#, "EQ has no setting gain (near it: gain_#)"),
        (r#"{"B9 Gain": 3}"#, "EQ has no setting B9 Gain (near it: gain_#)"),
        (r#"{}"#, "nothing to set"),
    ] {
        assert_eq!(ask(wrong).unwrap_err().to_string(), says);
    }
}

#[test]
fn the_action_reads_as_json() {
    let json = r#"{"action":"set_effect_settings","slot":12,"settings":{"on_1":true,"q_1":0.7,"type_1":"low shelf"}}"#;
    let action: EffectSettingsAction = serde_json::from_str(json).unwrap();
    let EffectSettingsAction::SetEffectSettings { slot, settings } = &action else {
        panic!("{action:?}");
    };
    assert_eq!(*slot, 12);
    assert_eq!(settings["on_1"], Setting::Switch(true));
    assert_eq!(settings["q_1"], Setting::Number(0.7));
    assert_eq!(settings["type_1"], Setting::Text("low shelf".into()));
    assert_eq!(serde_json::to_string(&action).unwrap(), json);
}
