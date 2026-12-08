//! The patch change contract's rules, run against the fake mapping: its
//! fields, the rule that makes its points, and how a profile answers a sound.

use item::{ItemId, KindValue};
use patch_change::{KIND, PatchChange, place_value, points, resolve_in_profile, sounds_in_profile};
use patch_change_fake::FakeTarget;
use track::TrackId;

#[test]
fn its_fields_read_back_as_written_and_one_without_a_sound_isnt_one() {
    let mut change = PatchChange::of("Verse clean");
    change.values.push(("Drive".into(), 0.7));
    assert_eq!(PatchChange::from_data(&change.to_data()), Some(change.clone()));
    let item = change.item(ItemId(4), TrackId(2), 8.0, 4.0);
    assert_eq!((item.kind.as_str(), item.position, item.length), (KIND, 8.0, 4.0));
    let mut data = change.to_data();
    data.insert("sound".into(), KindValue::Text(String::new()));
    assert_eq!(PatchChange::from_data(&data), None, "an empty sound");
    let mut data = change.to_data();
    data.insert("value.Drive".into(), KindValue::Text("loud".into()));
    assert_eq!(PatchChange::from_data(&data), None, "a value that isn't a number");
}

/// At each item's start, its sound's value, held: in time order, muted
/// items and sounds the rig hasn't left out, other kinds ignored.
#[test]
fn a_tracks_patch_changes_are_stepped_points_on_what_they_resolve_to() {
    let target = FakeTarget::with(9, &["Intro", "Verse clean", "Chorus drive"]);
    let at = |id, sound: &str, position| PatchChange::of(sound).item(ItemId(id), TrackId(1), position, 2.0);
    let mut muted = at(4, "Intro", 3.0);
    muted.muted = true;
    let mut audio = at(5, "Intro", 5.0);
    audio.kind = "audio".into();
    let items = [
        at(1, "Chorus drive", 8.0),
        at(2, "Verse clean", 0.0),
        at(3, "Unknown", 4.0),
        muted,
        audio,
    ];
    let lanes = points(&items, &target);
    assert_eq!(lanes.len(), 1, "one parameter");
    let (_, lane) = lanes.iter().next().unwrap();
    let got: Vec<(f64, f64)> = lane.iter().map(|point| (point.at, point.value)).collect();
    assert_eq!(
        got,
        [(0.0, place_value(1)), (8.0, place_value(2))],
        "the first item at the song's start: nothing before it"
    );
    let later = [at(6, "Chorus drive", 4.0)];
    let lanes = points(&later, &target);
    let got: Vec<(f64, f64)> = lanes.values().next().unwrap().iter().map(|point| (point.at, point.value)).collect();
    assert_eq!(
        got,
        [(0.0, place_value(0)), (4.0, place_value(2))],
        "before the first item: what the rig opens on"
    );
    assert!(lane.iter().all(|point| point.shape == curve::Shape::Square), "held, not ramped");
}

#[test]
fn a_profile_answers_a_sound_by_its_patch_name_else_its_id() {
    let profile = signal_performance::worship_bass("/made/up/captures");
    let sounds = sounds_in_profile(&profile);
    let (name, place, colour) = sounds[2].clone();
    assert_eq!(resolve_in_profile(&profile, &name), Some((place, name.clone(), colour.clone())));
    let stack = &profile.stacks[2];
    let id = signal_performance::patch_id(&stack.id.0, &stack.patches[0].id.0);
    assert_eq!(
        resolve_in_profile(&profile, &id).map(|(place, ..)| place),
        Some(place),
        "by its id too"
    );
    assert_eq!(resolve_in_profile(&profile, "No Such Patch"), None);
    assert_eq!(colour, stack.colour, "its stack's colour");
}

// The fake keeps the mapping's promises.
patch_change_conformance::suite!(|| FakeTarget::with(7, &["Verse clean", "Chorus drive"]));
