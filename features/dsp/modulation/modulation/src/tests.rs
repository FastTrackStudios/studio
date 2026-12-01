use alloc::vec::Vec;

use parameters::ParameterId;

use super::profiles::{CATEGORIES, Chain, Circuit, PROFILES, category_of, profile_by_id, profile_index, rail_click_target};
use super::*;

#[test]
fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
    let all = parameters();
    for p in &all {
        assert_eq!(p.check(), Ok(()), "{:?}", p.id);
    }
    let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "an id is repeated");
    assert_eq!(all.len(), PARAMETER_COUNT);
    assert_eq!(position(id::PROFILE), Some(0));
    assert_eq!(position(id::RATE_NOTE), Some(PARAMETER_COUNT - 1));
    assert_eq!(position("feedback"), None);
}

#[test]
fn the_circuit_is_a_choice_of_every_profile_opening_on_the_juno() {
    let circuit = &parameters()[0];
    assert_eq!(circuit.step_count(), Some(PROFILES.len() as u32));
    assert_eq!(PROFILES[circuit.default as usize].id, DEFAULT_PROFILE);
    assert_eq!(circuit.text(circuit.default), "Juno");
}

#[test]
fn a_synced_rate_picks_one_of_the_note_values_starting_on_a_quarter() {
    let note = &parameters()[PARAMETER_COUNT - 1];
    assert_eq!(note.step_count(), Some(NOTE_VALUES));
    assert_eq!(note.default, 6.0);
}

#[test]
fn profile_ids_are_unique_and_each_is_in_exactly_one_category() {
    let mut ids: Vec<&str> = PROFILES.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), PROFILES.len());
    for profile in PROFILES {
        let homes = CATEGORIES.iter().filter(|c| c.profiles.contains(&profile.id)).count();
        assert_eq!(homes, 1, "{} is in {homes} categories", profile.id);
    }
    for category in CATEGORIES {
        for id in category.profiles {
            assert!(profile_by_id(id).is_some(), "{} names {id}, which isn't a profile", category.id);
        }
    }
}

#[test]
fn a_category_holds_one_chain() {
    for category in CATEGORIES {
        let chains: Vec<Chain> = category
            .profiles
            .iter()
            .filter_map(|id| profile_by_id(id))
            .map(|p| p.voicing.circuit.chain())
            .collect();
        assert!(chains.windows(2).all(|w| w[0] == w[1]), "{} mixes chains", category.id);
    }
}

#[test]
fn only_a_vibrato_is_wet_only() {
    for profile in PROFILES {
        let vibrato = matches!(
            profile.voicing.circuit,
            Circuit::Delay {
                effect: EffectType::Vibrato,
                ..
            }
        );
        assert_eq!(profile.voicing.wet_only, vibrato, "{}", profile.id);
    }
}

#[test]
fn the_rail_walks_round_its_own_category_and_lands_on_anothers_first() {
    let juno = profile_index("juno").unwrap();
    let chorus = category_of("juno").unwrap().0;
    assert_eq!(PROFILES[rail_click_target(juno, chorus)].id, "ce2");
    let last = profile_index("cubic").unwrap();
    assert_eq!(PROFILES[rail_click_target(last, chorus)].id, "juno", "it wraps");
    let wah = category_of("wah_auto").unwrap().0;
    assert_eq!(PROFILES[rail_click_target(juno, wah)].id, "wah_auto");
    assert_eq!(rail_click_target(juno, CATEGORIES.len()), juno, "no such category");
}

#[test]
fn an_engines_index_is_its_place_and_back() {
    for (i, engine) in EngineType::ALL.iter().enumerate() {
        assert_eq!(engine.index(), i);
        assert_eq!(EngineType::from_index(i), *engine);
    }
    assert_eq!(EngineType::from_index(99), EngineType::Cubic);
}

#[test]
fn the_style_and_shape_tables_are_in_their_enums_order() {
    for (i, style) in profiles::ANALOG_STYLES.iter().enumerate() {
        assert_eq!(*style as usize, i);
    }
    for (i, shape) in profiles::WAH_SHAPES.iter().enumerate() {
        assert_eq!(*shape as usize, i);
    }
}
