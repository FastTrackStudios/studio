//! Which set a track gets.

use super::*;

/// The set of a track called `names[0]` in the folders after it, from the
/// inside out.
fn set_of(names: &[&str]) -> String {
    let (own, folders) = names.split_first().expect("a name");
    let song = folders.iter().rev().fold(song(), |song, folder| song.folder(folder));
    song.track(own).page(&Sets::factory(), own).set
}

#[test]
fn a_track_gets_the_set_its_name_says() {
    for (name, set) in [
        ("Kick In", "kick"),
        ("Snare Top", "snare"),
        ("Tom 1", "toms"),
        ("OH L", "cymbals"),
        ("Room", "rooms"),
        ("Drums", "drums"),
        ("Bass DI", "bass"),
        ("Rhythm", "rhythm-guitar"),
        ("GTR L", "electric-guitar"),
        ("Lead Vox", "lead-vocal"),
        ("BGV 2", "backing-vocal"),
        ("Keys", "keys"),
        ("MIX BUS", "mix-bus"),
        ("Bass Bus", "bus"),
        ("Theremin", "general"),
    ] {
        assert_eq!(set_of(&[name]), set, "{name}");
    }
}

#[test]
fn a_track_that_says_nothing_gets_its_folders_set() {
    assert_eq!(set_of(&["In", "Kick"]), "kick");
    assert_eq!(set_of(&["In", "Kick", "Drums", "Mix Bus"]), "kick");
}

#[test]
fn its_own_name_comes_before_its_folders() {
    assert_eq!(set_of(&["OH L", "Drums"]), "cymbals");
    assert_eq!(set_of(&["Snare", "Drums", "Mix Bus"]), "snare");
    assert_eq!(set_of(&["Room", "Drums"]), "rooms");
}

/// What several tracks share on one fader isn't one of those tracks'.
#[test]
fn a_track_that_says_nothing_isnt_the_whole_it_is_in() {
    for folder in ["Mix Bus", "Bus", "Master", "Drums"] {
        assert_eq!(set_of(&["Theremin", folder]), "general", "in {folder}");
    }
}

/// As the EQ's own instruments have it (`eq_regions::nearest`): `BD 1` is a
/// breakdown among the vocals, and a bass drum among the drums.
#[test]
fn two_letters_count_when_nothing_says_it_in_full() {
    assert_eq!(set_of(&["BD 1", "Drums"]), "kick");
    assert_eq!(set_of(&["BD 1", "Vocals"]), "lead-vocal");
    assert_eq!(set_of(&["Oh 1", "BGVs"]), "backing-vocal");
}

#[test]
fn the_master_has_the_masters() {
    let song = song();
    let place = Place::of(&song.project, Owner::Master).expect("there is one");
    assert!(place.names.is_empty() && place.is_master());
    assert_eq!(Sets::factory().page(&place).set, "master");
}

#[test]
fn one_chosen_by_hand_comes_first() {
    let sets = Sets::factory();
    let page = |set: &str| song().track("Kick").chosen(set).page(&sets, "Kick");
    assert_eq!(page("bass").set, "bass");
    // One that isn't there (a set of somebody else's): what its name says.
    assert_eq!(page("somebody-elses").set, "kick");
}
