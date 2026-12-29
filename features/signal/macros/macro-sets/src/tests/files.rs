//! The files: every one of them reads, and one that isn't right says why.

use std::path::{Path, PathBuf};

use super::*;
use crate::BadFile;
use crate::library::{FACTORY, MACROS, SET_LOW_CUT, SET_REGIONS};

/// The files of `library/`, by their names without `.styx`.
fn library() -> Vec<(String, PathBuf)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("library");
    let files = std::fs::read_dir(folder).expect("the library is there");
    let files = files.map(|file| file.expect("it lists").path());
    let named = files.map(|path| (path.file_stem().expect("a name").to_string_lossy().into_owned(), path));
    named.collect()
}

#[test]
fn every_set_in_the_library_comes_with_the_app() {
    let there: BTreeSet<String> = library().into_iter().map(|(id, _)| id).filter(|id| !id.starts_with('_')).collect();
    let named: BTreeSet<String> = FACTORY.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(there, named);
    let sets = Sets::factory();
    assert_eq!(sets.iter().map(|set| set.id.clone()).collect::<BTreeSet<_>>(), named);
}

#[test]
fn every_file_of_macros_in_the_library_is_read() {
    for (id, path) in library() {
        let is_of_macros = id.starts_with('_') && !["_phases", "_effects"].contains(&id.as_str());
        let text = std::fs::read_to_string(path).expect("it reads");
        assert!(!is_of_macros || MACROS.contains(&text.as_str()), "{id} is left out");
    }
}

#[test]
fn every_set_names_macros_there_are() {
    let sets = Sets::factory();
    for set in sets.iter() {
        assert!(!set.macros.is_empty(), "{} has none", set.id);
        for id in &set.macros {
            let is_known = id == SET_LOW_CUT || id == SET_REGIONS || sets.recipe(id).is_some();
            assert!(is_known, "{}: {id}", set.id);
        }
    }
}

/// Two sets with one name between them: which one a track gets would hang on
/// the order of the files.
#[test]
fn no_two_sets_are_of_the_same_name() {
    let sets = Sets::factory();
    let mut of: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for set in sets.iter() {
        for name in &set.tracks {
            of.entry(name).or_default().insert(&set.id);
        }
    }
    of.retain(|_, sets| sets.len() > 1);
    assert!(of.is_empty(), "{of:?}");
}

/// A set only shows regions its instrument has, and a macro is only about
/// such a one: any other is left out without a word.
#[test]
fn every_region_that_is_named_is_the_instruments() {
    let sets = Sets::factory();
    let mut wrong = Vec::new();
    for set in sets.iter() {
        // As a track by the set's own name is read.
        let profile = sets.profiles.choose(set.profile.as_deref(), [set.name.as_str()]);
        let recipes = set.macros.iter().filter_map(|id| sets.recipe(id));
        let moves = recipes.flat_map(|recipe| &recipe.moves);
        for name in set.regions.iter().chain(moves.filter_map(|moved| moved.region.as_ref())) {
            if profile.region(name).is_none() {
                wrong.push(format!("{}: {} has no {name}", set.id, profile.id));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Both ends on one side of what is set now: unless it says so (`bend`), the
/// end that comes back is held where the middle is.
#[test]
fn a_move_that_turns_back_says_so() {
    let sets = Sets::factory();
    let mut wrong = Vec::new();
    for recipe in &sets.recipes {
        for moved in recipe.moves.iter().filter(|moved| !moved.bend && moved.off.is_none()) {
            let turns_back = |ends: &[f64], now: f64| matches!(ends, [low, high] if (low - now) * (high - now) > 0.0);
            if turns_back(&moved.by, 0.0) || turns_back(&moved.times, 1.0) {
                wrong.push(format!("{}: {}", recipe.id, moved.param));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_persons_own_file_adds_a_set_or_takes_ones_place() {
    let mut sets = Sets::factory();
    let count = sets.iter().len();
    let tambourine = "name Tambourine\ntracks (Tambourine)\nmacros (punch)";
    sets.add("tambourine", tambourine).expect("it reads");
    assert_eq!(sets.iter().len(), count + 1);
    let named = |sets: &Sets, name: &str| sets.choose(None, false, [name]).id.clone();
    assert_eq!(named(&sets, "tambourine L"), "tambourine");
    sets.add("kick", "name \"My kick\"\nprofiles (kick)\nmacros (drive)")
        .expect("it reads");
    assert_eq!(sets.iter().len(), count + 1);
    assert_eq!(sets.find("kick").expect("there").name, "My kick");
    assert_eq!(names(&song().track("Kick").page(&sets, "Kick")), ["Drive"]);
}

#[test]
fn a_file_that_isnt_a_set_says_why_and_changes_nothing() {
    let mut sets = Sets::factory();
    let before: Vec<crate::Set> = sets.iter().cloned().collect();
    let mut why = |text: &str| sets.add("kick", text).expect_err(text);
    assert!(matches!(why("name Mine\nmacros (punch"), BadFile::Unreadable { .. }));
    assert!(matches!(why("name Mine"), BadFile::Unreadable { .. }), "it names no macros");
    assert_eq!(why("name \" \"\nmacros (punch)"), BadFile::NoName);
    let no_macro = BadFile::NoSuchMacro { id: "wobble".into() };
    assert_eq!(why("name Mine\nmacros (punch wobble)"), no_macro);
    let twice = BadFile::Twice { id: "punch".into() };
    assert_eq!(why("name Mine\nmacros (punch drive punch)"), twice);
    let no_profile = BadFile::NoSuchProfile { id: "kazoo".into() };
    assert_eq!(why("name Mine\nprofile kazoo\nmacros (punch)"), no_profile);
    assert_eq!(why("name Mine\nprofiles (kick kazoo)\nmacros (punch)"), no_profile);
    assert_eq!(sets.iter().cloned().collect::<Vec<_>>(), before);
}
