//! A whole rig into a session (#927's import, `patch_import.import_venue`):
//! a venue folder's fixture types, patch, groups, focus points and role
//! bindings, as the actions the engine applies.

use show_cook::stage::venue_project;

fn documents() -> light_fixture::Library {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    library
}

fn venue(name: &str) -> show_cook::stage::VenueProject {
    let data = lighting_data::root().join("data");
    venue_project(&data.join("venues").join(name), &data.join("profiles/ignition.ig-profile"), &documents()).unwrap()
}

#[test]
fn a_venue_becomes_the_sessions_rig_and_another_replaces_it() {
    let room = venue("room138-cbu");
    assert!(room.patch.fixtures().count() > 10, "Room 138 patches its rig");
    assert!(!room.patch.focus_points().is_empty(), "its focus points come with it");
    assert!(!room.patch.groups().is_empty() && !room.patch.bindings().is_empty(), "its groups and role bindings");
    let (room_patch, notes) = room.patch.buildable();
    assert!(notes.is_empty(), "Room 138's files are consistent: {notes:?}");
    let empty = project::ProjectState::default();
    let lit = empty.apply_all(&empty.rig_actions(&room.fixtures, &room_patch)).expect("the rig applies");
    assert_eq!(lit.patch, room.patch, "the patch exactly as the venue's files have it");
    assert_eq!(lit.fixtures.types().count(), room.fixtures.types().count());
    let norco = venue("norco");
    let (norco_patch, notes) = norco.patch.buildable();
    assert!(notes.iter().any(|n| n.contains("second group Pars Odd")) && notes.iter().any(|n| n.contains("not patched")), "Norco's files name a group twice and fixtures not patched, said: {notes:?}");
    let moved = lit.apply_all(&lit.rig_actions(&norco.fixtures, &norco_patch)).expect("another rig replaces it");
    assert_eq!(moved.patch, norco_patch, "Norco's, none of Room 138's left");
    assert_eq!(moved.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>(), norco.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>());
}
