//! What the shipped library holds to, ported with the effects from the Rust
//! library's own tests: plain names, a note in a known family, roles only,
//! named masters, more than one step, bundles of effects that exist.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "integration test — see docs/ops/clippy.md"
)]

use std::collections::{BTreeSet, HashSet};

use light_effect_library::Library;
use light_patch::Selection;
use light_show::profile::{Profile, RoleKind};
use light_show::{RecipeApply, Speed};

const FAMILIES: [&str; 7] = ["intensity", "movement", "colour", "beam", "strip", "matrix", "one-shot"];
const MOMENTS: [&str; 8] = ["intro", "verse", "build", "chorus", "drop", "bridge", "breakdown", "outro"];

fn names(sel: &Selection, roles: &mut Vec<String>, venue: &mut Vec<String>) {
    match sel {
        Selection::Role(r) => roles.push(r.clone()),
        Selection::Chans(_) => {}
        Selection::Group(n) => venue.push(format!("group {n:?}")),
        Selection::Tag(t) => venue.push(format!("tag {t:?}")),
        Selection::Model(m) => venue.push(format!("model {m:?}")),
        Selection::Union(parts) | Selection::Intersect(parts) => parts.iter().for_each(|p| names(p, roles, venue)),
        Selection::Except { of, minus } => {
            names(of, roles, venue);
            names(minus, roles, venue);
        }
        Selection::Where { of, .. } | Selection::Order { of, .. } | Selection::Layout { of, .. } => names(of, roles, venue),
    }
}

// r[verify effects.library.by-name]
#[test]
fn every_name_is_plain_and_every_file_loads() {
    let library = Library::shipped();
    assert_eq!(library.errors().count(), 0, "{:?}", library.errors().collect::<Vec<_>>());
    let effects: Vec<_> = library.effects().collect();
    assert!(effects.len() >= 139, "the library shrank: {}", effects.len());
    for effect in effects {
        assert!(
            effect.name.chars().all(|c| c.is_ascii_lowercase() || c == ' ') && !effect.name.trim().is_empty(),
            "{:?}: plain lower-case words",
            effect.name
        );
    }
}

// r[verify effects.library.categories]
#[test]
fn every_effect_has_a_note_in_a_known_family() {
    let library = Library::shipped();
    for effect in library.effects() {
        assert!(
            FAMILIES.contains(&effect.family.as_str()),
            "{:?} is in unknown family {:?}",
            effect.name,
            effect.family
        );
        assert!(
            effect.about.split_whitespace().count() >= 6,
            "{:?}: the note is not a sentence",
            effect.name
        );
        assert!(
            effect.about.contains(" — "),
            "{:?}: what it looks like — and where it belongs",
            effect.name
        );
    }
    let used: BTreeSet<String> = library.families();
    assert_eq!(used.len(), FAMILIES.len(), "a family is empty: {used:?}");
}

// r[verify effects.library.roles-only]
#[test]
fn every_effect_names_only_roles_the_profile_declares() {
    let profile: Profile = serde_json::from_str(lighting_data::IGNITION_PROFILE).unwrap_or_default();
    let declared = profile.vocabulary(RoleKind::Group);
    for (name, recipe) in Library::shipped().recipes() {
        let (mut roles, mut venue) = (Vec::new(), Vec::new());
        names(&recipe.target, &mut roles, &mut venue);
        assert!(venue.is_empty(), "{name:?} reaches for venue names: {venue:?}");
        for role in roles {
            assert!(
                profile.roles.is_empty() || declared.contains(&role.as_str()),
                "{name:?} targets undeclared role {role:?}"
            );
        }
    }
}

// r[verify recipes.timing-in-musical-terms]
// r[verify effects.masters.registry]
#[test]
fn every_effect_is_slaved_to_a_named_master() {
    for (name, recipe) in Library::shipped().recipes() {
        match &recipe.timing.speed {
            Speed::Master(m) => assert!(m == "Song" || m == "Tap", "{name:?} runs on unknown master {m:?}"),
            other => panic!("{name:?} has a hard-coded rate: {other:?}"),
        }
    }
}

// r[verify recipes.steps-are-the-switch]
#[test]
fn every_effect_has_more_than_one_step() {
    for (name, recipe) in Library::shipped().recipes() {
        let picture = recipe
            .steps
            .iter()
            .any(|s| s.apply.iter().any(|a| matches!(a, RecipeApply::Canvas { .. })));
        assert!(recipe.steps.len() > 1 || picture, "{name:?} has one step and cannot move");
        assert!(recipe.timing.measure > 0.0, "{name:?} has no measure");
    }
}

// r[verify effects.bundle]
#[test]
fn every_bundle_member_exists() {
    let library = Library::shipped();
    let effects = library.recipes();
    let bundles = library.bundles().unwrap();
    assert!((8..=12).contains(&bundles.len()), "{} bundles", bundles.len());
    for (key, bundle) in &bundles {
        assert_eq!(key, &bundle.name);
        assert!(
            MOMENTS.contains(&bundle.family.as_str()),
            "{key:?} is filed under unknown moment {:?}",
            bundle.family
        );
        assert!(bundle.about.contains(" — "), "{key:?}: note needs a — where");
        assert!(bundle.recipes.len() >= 2, "{key:?} is not a bundle");
        let mut seen = HashSet::new();
        for member in &bundle.recipes {
            assert!(
                effects.contains_key(member),
                "{key:?} names {member:?}, which the library does not have"
            );
            assert!(seen.insert(member), "{key:?} lists {member:?} twice");
        }
        assert!(!effects.contains_key(key), "bundle {key:?} shadows an effect");
    }
}

/// The default profile ships the library: every effect is in it.
// r[verify effects.library.profile-ships-it]
#[test]
fn the_default_profile_ships_the_library() {
    let profile = Profile::load(lighting_data::root().join("data/profiles/ignition.ig-profile")).unwrap();
    for name in Library::shipped().recipes().keys() {
        assert!(profile.effects.contains_key(name), "the shipped profile is missing `{name}`");
    }
}

const KINDS: [&str; 8] = ["hit", "fill", "build", "stop", "ending", "transition", "move", "continuous"];
const WEIGHTS: [&str; 3] = ["light", "medium", "heavy"];

/// Ignition picks live FX by kind, weight and tags (docs/ignition): every
/// shipped effect says all three, in the vocabulary the guide documents,
/// and each kind of live action has light to heavy choices.
#[test]
fn every_effect_has_a_kind_a_weight_and_plain_tags() {
    let library = Library::shipped();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for effect in library.effects() {
        assert!(
            KINDS.contains(&effect.kind.as_str()),
            "{:?}: kind {:?} isn't one of {KINDS:?}",
            effect.name,
            effect.kind
        );
        assert!(
            WEIGHTS.contains(&effect.weight.as_str()),
            "{:?}: weight {:?} isn't one of {WEIGHTS:?}",
            effect.name,
            effect.weight
        );
        assert!(!effect.tags.is_empty(), "{:?} has no tags", effect.name);
        for tag in &effect.tags {
            assert!(
                !tag.is_empty() && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{:?}: tag {tag:?} is lower-case words joined by -",
                effect.name
            );
        }
        if let Some(why) = &effect.not_portable {
            assert!(why.split_whitespace().count() >= 4, "{:?}: say why it isn't portable", effect.name);
        }
        seen.insert((effect.kind.clone(), effect.weight.clone()));
    }
    for kind in ["hit", "fill", "build"] {
        for weight in WEIGHTS {
            assert!(
                seen.contains(&(kind.to_owned(), weight.to_owned())),
                "no {weight} {kind} in the library"
            );
        }
    }
}
