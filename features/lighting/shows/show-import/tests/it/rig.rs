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

/// A set lit as one (#1149, `setlist_lighting.copy_to_set`): one song's rig,
/// palettes and desk given to another, written as its session text and
/// read back; the other song's own show stays; a second copy changes
/// nothing.
#[test]
fn a_songs_lighting_is_given_to_another_and_kept_through_its_text() {
    let room = venue("room138-cbu");
    let (patch, _) = room.patch.buildable();
    let empty = project::ProjectState::default();
    let mut source = empty.apply_all(&empty.rig_actions(&room.fixtures, &patch)).unwrap();
    source.show.palettes = palette::Palettes { palettes: vec![palette::Palette::new("Red", palette::Body::Colour(palette::Colour::rgb(1.0, 0.0, 0.0)))], ..palette::Palettes::default() };
    let column = playback::Column::new(playback::ColumnId(1), "Front colour", Some(palette::Target::Group(patch.groups()[0].name.clone())), playback::Family::Colour);
    source.show.desk = playback::Desk::default().apply(&playback::DeskAction::AddColumn { column, index: 0 }).unwrap();
    let other = project::ProjectState { show: show::ShowDocument { name: "The other song".into(), ..show::ShowDocument::default() }, ..project::ProjectState::default() };
    let actions = other.lighting_actions_from(&source);
    assert!(!actions.is_empty());
    let lit = other.apply_all(&actions).expect("the lighting applies");
    assert_eq!((&lit.patch, &lit.fixtures, &lit.show.palettes, &lit.show.desk), (&source.patch, &source.fixtures, &source.show.palettes, &source.show.desk));
    assert_eq!(lit.show.name, "The other song", "its own show stays");
    assert!(lit.lighting_actions_from(&source).is_empty(), "the same: nothing to do");
    let read = session_text::from_text(&session_text::to_text(&lit)).expect("its text reads");
    assert_eq!((&read.patch, &read.show.palettes, &read.show.desk), (&lit.patch, &lit.show.palettes, &lit.show.desk), "what's written is what the song opens with");
}

/// The venue's palettes and library come with its rig: a fresh song has
/// colours (and the venue's focus points, beams) to press, and the
/// profile's effects and looks; a song with a library of its own keeps it,
/// and a palette it has by name is never replaced.
#[test]
fn a_venue_brings_its_palettes_and_library_with_its_rig() {
    let room = venue("room138-cbu");
    let fresh = project::ProjectState::default();
    let made = show_import::venue::venue_actions(&fresh, &room).unwrap();
    assert!(made.library, "a fresh song takes the profile's library");
    let lit = fresh.apply_all(&made.actions).expect("it applies");
    let colours = lit.show.palettes.palettes.iter().filter(|p| p.kind() == palette::PaletteKind::Colour).count();
    assert!(colours >= 5, "colours to press: {:?}", made.palettes);
    assert!(lit.show.palettes.palettes.iter().any(|p| p.kind() == palette::PaletteKind::Position), "focus points as palettes");
    assert!(!lit.show.library.is_empty());
    // Again over itself: nothing new, the library kept.
    let again = show_import::venue::venue_actions(&lit, &room).unwrap();
    assert!(again.palettes.is_empty() && !again.library, "{:?}", again.palettes);
    assert!(again.notes.iter().any(|n| n.contains("library kept")), "{:?}", again.notes);
}
