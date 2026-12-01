//! The table's own rules, moved with it from `saturation-dsp`'s
//! `profiles/mod.rs`. Those that run the engine stay there.

use alloc::vec::Vec;

use super::*;

#[test]
fn every_profile_has_a_unique_id_that_round_trips() {
    let mut seen = Vec::new();
    for profile in PROFILES {
        assert!(!seen.contains(&profile.id), "duplicate id {}", profile.id);
        seen.push(profile.id);
        assert_eq!(profile_by_id(profile.id).map(|p| p.id), Some(profile.id));
    }
    assert_eq!(profile_by_id("germanium"), None);
}

#[test]
fn every_profile_is_in_exactly_one_family() {
    for profile in PROFILES {
        let found: Vec<_> = CATEGORIES
            .iter()
            .filter(|c| c.profiles.contains(&profile.id))
            .map(|c| c.id)
            .collect();
        assert_eq!(found.len(), 1, "{} is in {found:?}", profile.id);
    }
}

#[test]
fn every_family_names_profiles_that_exist() {
    for category in CATEGORIES {
        assert!(!category.profiles.is_empty(), "{} is empty", category.id);
        for id in category.profiles {
            assert!(profile_by_id(id).is_some(), "{} names {id}", category.id);
        }
    }
}

/// The whole point of the tube family, asserted on the engine rather
/// than on a name: a single-ended stage is asymmetric, and asymmetry is
/// where even harmonics come from. Two identical shapers with no skew and
/// no bias would be a class-AB stage wearing a valve's label.
#[test]
fn the_tube_family_is_asymmetric_in_the_engine_and_not_just_in_the_voice() {
    for id in CATEGORIES.iter().find(|c| c.id == "tube").unwrap().profiles {
        let v = profile_by_id(id).unwrap().voicing;
        assert!(
            v.positive != v.negative || v.skew != 0.0 || v.q_point != 0.0,
            "{id} is symmetric: it cannot make even harmonics",
        );
    }
}

/// …and the transistor's is the mirror claim. A push-pull pair is two
/// matched halves; matched halves make odd harmonics only. Fuzz is the
/// stated exception — it is the circuit failing, not working.
#[test]
fn the_transistor_proper_is_symmetric() {
    let v = profile_by_id("transistor").unwrap().voicing;
    assert_eq!(v.positive, v.negative);
    assert_eq!(v.skew, 0.0);
    assert_eq!(v.q_point, 0.0);
}

/// Triode and Pentode were the same settings under two names for a
/// while. They are different valves; if they are ever the same point in
/// the engine again, one of them is a lie.
#[test]
fn no_two_profiles_are_the_same_voicing() {
    for (i, a) in PROFILES.iter().enumerate() {
        for b in &PROFILES[i + 1..] {
            // a measured model's variants share a panel drawing but not
            // an engine
            assert_ne!(
                (a.voicing, a.engine),
                (b.voicing, b.engine),
                "{} and {} are the same circuit under two names",
                a.id,
                b.id,
            );
        }
    }
}

/// Only the digital family runs the quantiser, and all of it does.
#[test]
fn the_quantiser_runs_exactly_where_the_rail_says_digital() {
    for profile in PROFILES {
        let family = category_of(profile.id).map(|(c, _)| CATEGORIES[c].id).unwrap();
        assert_eq!(
            profile.voicing.digital,
            family == "digital",
            "{} is in {family} but digital = {}",
            profile.id,
            profile.voicing.digital,
        );
    }
}

/// A circuit knob wired to nothing is the drift this table exists to
/// stop: the panels draw `character_a`/`character_b` on every family and
/// name them per profile, so every profile has to say what they do.
#[test]
fn every_profile_wires_both_of_its_circuit_knobs() {
    for profile in PROFILES {
        let v = profile.voicing;
        assert_ne!(v.character_a, Character::None, "{} has no A", profile.id);
        assert_ne!(v.character_b, Character::None, "{} has no B", profile.id);
        assert_ne!(v.character_a, v.character_b, "{}'s two knobs do the same thing", profile.id,);
    }
}

/// Bits and Rate are quantiser settings; wiring them on an analogue
/// circuit would be a knob that does nothing at all.
#[test]
fn quantiser_knobs_only_appear_on_a_profile_that_has_a_quantiser() {
    for profile in PROFILES {
        for role in [profile.voicing.character_a, profile.voicing.character_b] {
            if matches!(role, Character::Bits | Character::Rate) {
                assert!(profile.voicing.digital, "{} offers {role:?} without a quantiser", profile.id,);
            }
        }
    }
}

/// The transformer's character is that the LOWS reach the core first.
/// It is the only profile whose tilt leans that way, and if it ever
/// stops doing so it has become a second tape machine.
#[test]
fn only_the_transformer_drives_its_lows_hardest() {
    for profile in PROFILES {
        if profile.id == "transformer" {
            assert!(profile.voicing.tilt_db < 0.0, "the core must see lows first");
        } else {
            assert!(
                profile.voicing.tilt_db >= 0.0,
                "{} also leans low — what makes it not a transformer?",
                profile.id,
            );
        }
    }
}

/// Every curve the simple `saturation_dsp::Saturator` path implements is
/// reachable from some profile.
///
/// The reverse does **not** hold: that path has four curves and this rail
/// offers nine profiles, so several share one. Nothing is lost by it any
/// more — `curve` is the coarse answer for callers that want a saturator
/// rather than a preamp, and [`Profile::voicing`] is where a Triode and a
/// Pentode actually stop being the same thing.
#[test]
fn every_curve_the_dsp_has_is_reachable() {
    for curve in [
        SaturationCurve::Tanh,
        SaturationCurve::Tape,
        SaturationCurve::Tube,
        SaturationCurve::Hard,
    ] {
        assert!(
            PROFILES.iter().any(|p| p.curve == curve),
            "{curve:?} is implemented and unreachable",
        );
    }
}

/// The mechanisms do not blur into each other: whatever the DSP grows,
/// a tube profile must never be built on the symmetric curve, because
/// asymmetry is the entire reason tubes make even harmonics.
#[test]
fn the_tube_family_is_asymmetric_and_the_digital_one_is_not_soft() {
    for id in CATEGORIES.iter().find(|c| c.id == "tube").unwrap().profiles {
        assert_eq!(profile_by_id(id).unwrap().curve, SaturationCurve::Tube);
    }
    for id in CATEGORIES.iter().find(|c| c.id == "digital").unwrap().profiles {
        assert_eq!(profile_by_id(id).unwrap().curve, SaturationCurve::Hard);
    }
}

#[test]
fn clicking_a_family_lands_on_it_and_clicking_again_cycles_inside_it() {
    let tube = CATEGORIES.iter().position(|c| c.id == "tube").unwrap();
    let first = rail_click_target(profile_index("tape").unwrap(), tube);
    assert_eq!(PROFILES[first].id, "triode");
    let second = rail_click_target(first, tube);
    assert_eq!(PROFILES[second].id, "pentode");
    let wrapped = rail_click_target(second, tube);
    assert_eq!(PROFILES[wrapped].id, "triode");
}
