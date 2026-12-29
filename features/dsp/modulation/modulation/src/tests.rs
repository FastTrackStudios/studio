use alloc::vec::Vec;

use parameters::ParameterId;

use super::profiles::{
    ADDED, ADDED_CATEGORIES, ADDED_PLACES, CATEGORIES, Chain, Circuit, PROFILES, category_of, circuit, circuit_index, circuits, picked,
    picking, profile_by_id, profile_index, rail_click_target,
};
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
    assert_eq!(position(id::ADDED), Some(PARAMETER_COUNT - 1));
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
    let note = &parameters()[position(id::RATE_NOTE).unwrap()];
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

/// A song has its circuit as a share of a list of 22: a longer list would
/// open a flanger as something else.
#[test]
fn a_saved_song_keeps_its_circuit() {
    let circuit = &parameters()[0];
    for (at, profile) in PROFILES.iter().enumerate() {
        let saved = at as f64 / 21.0;
        assert_eq!(circuit.text(circuit.plain(parameters::Normalized::new(saved))), profile.name);
    }
    let added = &parameters()[position(id::ADDED).unwrap()];
    assert_eq!(added.default, 0.0, "a song that doesn't know it has none");
    assert_eq!(added.step_count(), Some(16));
}

#[test]
fn each_circuits_parameters_pick_it() {
    assert!(ADDED.len() < ADDED_PLACES as usize);
    for (n, profile) in circuits().enumerate() {
        let (of_the_list, added) = picking(n);
        for before in [0.0, 21.0] {
            assert_eq!(picked(of_the_list.unwrap_or(before), added), n, "{}", profile.id);
        }
        assert_eq!(circuit_index(profile.id), Some(n));
        assert_eq!(circuit(n), profile);
        assert_eq!(profile_by_id(profile.id), Some(profile));
    }
    let last = circuits().count() - 1;
    assert_eq!(picked(3.0, 15.0), last, "a circuit this build hasn't is its last");
    assert_eq!(picked(-1.0, 0.0), 0);
}

#[test]
fn an_added_circuit_is_in_one_family_of_its_own_chain() {
    for profile in ADDED {
        let homes = ADDED_CATEGORIES.iter().filter(|c| c.profiles.contains(&profile.id)).count();
        assert_eq!(homes, 1, "{}", profile.id);
        assert_eq!(profile_index(profile.id), None, "the closed list hasn't it");
        assert_eq!(profile.voicing.circuit.chain(), Chain::Phaser);
        assert!(!profile.voicing.wet_only);
    }
}
