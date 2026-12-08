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
    venue_project(
        &data.join("venues").join(name),
        &data.join("profiles/ignition.ig-profile"),
        &documents(),
    )
    .unwrap()
}

#[test]
fn a_venue_becomes_the_sessions_rig_and_another_replaces_it() {
    let room = venue("room138-cbu");
    assert!(room.patch.fixtures().count() > 10, "Room 138 patches its rig");
    assert!(!room.patch.focus_points().is_empty(), "its focus points come with it");
    assert!(
        !room.patch.groups().is_empty() && !room.patch.bindings().is_empty(),
        "its groups and role bindings"
    );
    let (room_patch, notes) = room.patch.buildable();
    assert!(notes.is_empty(), "Room 138's files are consistent: {notes:?}");
    let empty = project::ProjectState::default();
    let lit = empty
        .apply_all(&empty.rig_actions(&room.fixtures, &room_patch))
        .expect("the rig applies");
    assert_eq!(lit.patch, room.patch, "the patch exactly as the venue's files have it");
    assert_eq!(lit.fixtures.types().count(), room.fixtures.types().count());
    let norco = venue("norco");
    let (norco_patch, notes) = norco.patch.buildable();
    assert!(
        notes.iter().any(|n| n.contains("second group Pars Odd")) && notes.iter().any(|n| n.contains("not patched")),
        "Norco's files name a group twice and fixtures not patched, said: {notes:?}"
    );
    let moved = lit
        .apply_all(&lit.rig_actions(&norco.fixtures, &norco_patch))
        .expect("another rig replaces it");
    assert_eq!(moved.patch, norco_patch, "Norco's, none of Room 138's left");
    assert_eq!(
        moved.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>(),
        norco.fixtures.types().map(|t| t.name.clone()).collect::<Vec<_>>()
    );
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
    source.show.palettes = palette::Palettes {
        palettes: vec![palette::Palette::new(
            "Red",
            palette::Body::Colour(palette::Colour::rgb(1.0, 0.0, 0.0)),
        )],
        ..palette::Palettes::default()
    };
    let column = playback::Column::new(
        playback::ColumnId(1),
        "Front colour",
        Some(palette::Target::Group(patch.groups()[0].name.clone())),
        playback::Family::Colour,
    );
    source.show.desk = playback::Desk::default()
        .apply(&playback::DeskAction::AddColumn { column, index: 0 })
        .unwrap();
    let other = project::ProjectState {
        show: show::ShowDocument {
            name: "The other song".into(),
            ..show::ShowDocument::default()
        },
        ..project::ProjectState::default()
    };
    let actions = other.lighting_actions_from(&source);
    assert!(!actions.is_empty());
    let lit = other.apply_all(&actions).expect("the lighting applies");
    assert_eq!(
        (&lit.patch, &lit.fixtures, &lit.show.palettes, &lit.show.desk),
        (&source.patch, &source.fixtures, &source.show.palettes, &source.show.desk)
    );
    assert_eq!(lit.show.name, "The other song", "its own show stays");
    assert!(lit.lighting_actions_from(&source).is_empty(), "the same: nothing to do");
    let read = session_text::from_text(&session_text::to_text(&lit)).expect("its text reads");
    assert_eq!(
        (&read.patch, &read.show.palettes, &read.show.desk),
        (&lit.patch, &lit.show.palettes, &lit.show.desk),
        "what's written is what the song opens with"
    );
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
    let colours = lit
        .show
        .palettes
        .palettes
        .iter()
        .filter(|p| p.kind() == palette::PaletteKind::Colour)
        .count();
    assert!(colours >= 5, "colours to press: {:?}", made.palettes);
    assert!(
        lit.show
            .palettes
            .palettes
            .iter()
            .any(|p| p.kind() == palette::PaletteKind::Position),
        "focus points as palettes"
    );
    assert!(!lit.show.library.is_empty());
    // Again over itself: nothing new, the library kept.
    let again = show_import::venue::venue_actions(&lit, &room).unwrap();
    assert!(again.palettes.is_empty() && !again.library, "{:?}", again.palettes);
    assert!(again.notes.iter().any(|n| n.contains("library kept")), "{:?}", again.notes);
}

/// A starting desk from Room 138's rig (#1149 step 10's generator): a level
/// and a hits column for every group, a colour column where the fixtures
/// colour, a position column only where they move; every entry of a
/// palette plays something.
#[test]
fn a_starting_desk_is_made_from_the_rig_and_its_palettes() {
    let room = venue("room138-cbu");
    let fresh = project::ProjectState::default();
    let lit = fresh
        .apply_all(&show_import::venue::venue_actions(&fresh, &room).unwrap().actions)
        .unwrap();
    let effects: Vec<(String, bool)> = light_show::contract::library_from_contract(&lit.show.library)
        .unwrap()
        .0
        .effects
        .iter()
        .map(|(n, r)| (n.clone(), r.timing.once))
        .collect();
    let made = desk_items::starting_desk(
        &lit.patch,
        &lit.fixtures,
        &lit.show.palettes,
        &effects,
        &lit.show.library.scenes.keys().cloned().collect::<Vec<_>>(),
    );
    let names: Vec<&str> = made.desk.columns.iter().map(|c| c.name.as_str()).collect();
    println!("{} columns: {names:?}", names.len());
    let groups: Vec<&str> = lit
        .patch
        .groups()
        .iter()
        .filter(|g| !g.chans.is_empty())
        .map(|g| g.name.as_str())
        .collect();
    for group in &groups {
        assert!(
            names.contains(&format!("{group} level").as_str()) && names.contains(&format!("{group} hits").as_str()),
            "{group}: {names:?}"
        );
    }
    assert!(names.iter().any(|n| n.ends_with(" colour")), "{names:?}");
    let movers: Vec<&str> = names.iter().filter(|n| n.ends_with(" position")).copied().collect();
    assert!(
        !movers.is_empty() && movers.len() < groups.len(),
        "position only where things move: {movers:?}"
    );
    assert!(made.palettes.iter().any(|p| p.name == "Full") && made.palettes.iter().any(|p| p.name == "Half"));
    let mut book = lit.show.palettes.clone();
    book.palettes.extend(made.palettes.iter().cloned());
    for column in &made.desk.columns {
        for entry in column
            .entries
            .iter()
            .filter(|e| matches!(e.content, playback::Content::Palette { .. }))
        {
            assert!(
                desk_items::content(entry, column.family, &book).is_some(),
                "{} / {} plays nothing",
                column.name,
                entry.name
            );
        }
    }
}

/// Room 138, checked (#1149): every fixture of its files patched with a
/// type Studio knows (88: 12 fixtures and 76 lamps patched lamp by lamp),
/// none in conflict, every one placed, and its moving heads movers (their
/// documents' pan and tilt ranges carried into the type: they weren't).
#[test]
fn room_138_patches_every_fixture_and_its_heads_move() {
    let room = venue("room138-cbu");
    assert!(room.unknown.is_empty(), "left out for lack of a type: {:?}", room.unknown);
    assert_eq!(room.patch.fixtures().count(), 88);
    assert!(room.patch.conflicts(&room.fixtures).is_empty() && room.patch.problems(&room.fixtures).is_empty());
    assert!(room.patch.fixtures().all(|p| p.placement.is_some()), "every fixture placed");
    let heads = room.fixtures.get("Mini Gobo Moving Head Light").expect("its heads' type");
    assert_eq!(heads.movement.map(|m| (m.pan_deg, m.tilt_deg)), Some((540.0, 180.0)));
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// A venue folder anywhere, read as an installed Studio reads it (#1149):
/// by its path, the fixture types and the profile Studio carries in itself
/// (`lighting_data::FIXTURES`, `IGNITION_PROFILE`); the rig the same as the
/// checkout's files give.
#[test]
fn a_venue_folder_by_path_reads_with_the_types_studio_carries() {
    let data = lighting_data::root().join("data");
    let elsewhere = std::env::temp_dir().join(format!("venue-by-path-{}", std::process::id()));
    copy_dir(&data.join("venues/room138-cbu"), &elsewhere.join("Room 138"));
    let carried = light_fixture::Library::from_texts(lighting_data::FIXTURES, lighting_data::ALIASES);
    let read = show_cook::stage::venue_project_text(&elsewhere.join("Room 138"), lighting_data::IGNITION_PROFILE, &carried).unwrap();
    std::fs::remove_dir_all(&elsewhere).ok();
    let checkout = venue("room138-cbu");
    assert!(read.unknown.is_empty(), "{:?}", read.unknown);
    assert_eq!(
        read.patch.fixtures().collect::<Vec<_>>(),
        checkout.patch.fixtures().collect::<Vec<_>>()
    );
    assert_eq!(
        (read.patch.groups(), read.patch.focus_points(), read.patch.bindings()),
        (checkout.patch.groups(), checkout.patch.focus_points(), checkout.patch.bindings())
    );
    assert_eq!(read.fixtures, checkout.fixtures);
    assert_eq!(read.library, checkout.library);
}
