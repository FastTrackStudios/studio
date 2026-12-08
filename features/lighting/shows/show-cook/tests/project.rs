//! The profile in the project: a venue folder and a profile, imported as
//! the project's fixture types, patch (with the venue's role bindings) and
//! the show's library, play a real show exactly as the venue-based stage
//! does, frame for frame; and a show or patch saved before any of this
//! still loads, carrying none.

use std::sync::Arc;

use show_cook::Stage;
use show_cook::live::{Lights, Playing};
use show_cook::stage::venue_project;
use tempo_map::{TempoMap, TimeSignature};
use time::SampleRate;

const RATE: SampleRate = SampleRate::constant(48_000);

fn documents() -> light_fixture::Library {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    library
}

#[test]
fn a_show_carried_in_the_project_plays_as_it_does_at_the_venue() {
    let data = lighting_data::root().join("data");
    let (dir, profile) = (data.join("venues/norco"), data.join("profiles/ignition.ig-profile"));
    let venue = Stage::from_venue(&dir, &profile, &documents()).unwrap();
    let imported = venue_project(&dir, &profile, &documents()).unwrap();
    assert!(imported.not_carried.is_empty(), "Norco patches no fixture lamp by lamp");
    assert!(
        !imported.library.effects.is_empty() && !imported.patch.bindings().roles.is_empty(),
        "the profile and the bindings came along"
    );
    let show = show::ShowDocument {
        library: imported.library.clone(),
        ..show::ShowDocument::default()
    };
    let project = Stage::from_project(&imported.patch, &imported.fixtures, &show);
    for (chan, want) in venue.table.iter() {
        let got = project.table.by_chan(chan).unwrap_or_else(|| panic!("fixture {chan} is patched"));
        assert_eq!(got.map, want.map, "fixture {chan}'s map");
        let differ: Vec<_> = got.profile.wheel.iter().zip(&want.profile.wheel).filter(|(a, b)| a != b).collect();
        assert!(
            differ.is_empty() && got.profile.wheel.len() == want.profile.wheel.len(),
            "fixture {chan}'s wheel: {differ:?} ({} against {})",
            got.profile.wheel.len(),
            want.profile.wheel.len()
        );
        assert_eq!(got, want, "fixture {chan}");
    }
    assert_eq!(project.table, venue.table, "the same bytes for every fixture");

    // Bye Bye Bye, every cue a bar after the one before.
    let text = std::fs::read_to_string(data.join("songs/bye-bye-bye.json")).unwrap();
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    for (i, cue) in list.cues.iter_mut().enumerate() {
        cue.at = Some(show::Position::Absolute(show::Bars::bar(1 + u32::try_from(i).unwrap())));
    }
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let play = |stage: &Stage| {
        Lights::build(&Playing {
            stage: Arc::new(stage.clone()),
            list: Some(&list),
            tempo: &tempo,
            rate: RATE,
            hz: 40,
            master: 1.0,
        })
    };
    let (mut want, mut got) = (play(&venue), play(&project));
    let mut lit = 0;
    for k in 0..600 {
        let a = want.evaluate(k, 0.025).clone();
        assert_eq!(&a, got.evaluate(k, 0.025), "frame {k}");
        lit += usize::from(a.levels.iter().any(|u| u.iter().any(|l| *l > 0)));
    }
    assert!(lit > 500, "the show lights the room ({lit} frames)");

    // Without the library and the bindings (as a show opened before them),
    // the effects and roles it names don't play: the frames differ.
    let bare = Stage::from_project(
        &imported.patch.set_bindings(&patch::Bindings::default()).unwrap(),
        &imported.fixtures,
        &show::ShowDocument::default(),
    );
    assert_ne!(play(&bare).evaluate(300, 0.0).levels, play(&venue).evaluate(300, 0.0).levels);
}

#[test]
fn a_show_and_a_patch_saved_before_carry_none_and_load() {
    let show: show::ShowDocument =
        serde_json::from_str(r#"{"name": "Sunday", "profile": "../profiles/ignition.ig-profile", "lists": []}"#).unwrap();
    assert!(show.library.is_empty());
    let patch: patch::Patch = serde_json::from_str(r#"{"venue": "norco", "fixtures": {}}"#).unwrap();
    assert!(patch.bindings().is_empty());
    // And what's carried round-trips as JSON, and isn't written when empty.
    assert!(!serde_json::to_string(&show).unwrap().contains("library"));
    let data = lighting_data::root().join("data");
    let imported = venue_project(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &documents()).unwrap();
    let carried = show::ShowDocument::default().set_library(&imported.library).unwrap();
    let text = serde_json::to_string(&carried).unwrap();
    assert_eq!(serde_json::from_str::<show::ShowDocument>(&text).unwrap(), carried);
    let text = serde_json::to_string(&imported.patch).unwrap();
    assert_eq!(
        serde_json::from_str::<patch::Patch>(&text).unwrap().bindings(),
        imported.patch.bindings()
    );
}

#[test]
fn a_nameless_entry_or_role_is_refused() {
    let mut library = show::Library::default();
    library.effects.insert(" ".into(), show::Json("{}".into()));
    assert_eq!(
        show::ShowDocument::default().set_library(&library),
        Err(show::ShowError::UnnamedInLibrary)
    );
    let mut bindings = patch::Bindings::default();
    bindings.roles.insert(String::new(), patch::Selection::Group("Washers".into()));
    assert_eq!(patch::Patch::default().set_bindings(&bindings), Err(patch::PatchError::UnnamedRole));
}

/// A set's `position` names what the room and the show have (#1149, from an
/// agent's proof): the patch's focus point (a look's `"Centre"` aimed at
/// nothing before), else the show's direction palette (every beam
/// parallel), else its pan and tilt palette (each fixture's pan and tilt,
/// degrees from the middle, as written).
#[test]
fn a_sets_position_names_a_focus_point_of_the_room_a_direction_or_pan_and_tilt() {
    use palette::{Body, Palette, Position};
    let data = lighting_data::root().join("data");
    let imported = venue_project(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &documents()).unwrap();
    let centre = patch::Vec3 { x: 0.0, y: 2.0, z: 0.0 };
    let patch = imported
        .patch
        .apply(
            &imported.fixtures,
            &patch::PatchAction::SetFocusPoint {
                point: patch::FocusPoint {
                    name: "Centre".into(),
                    at: centre,
                },
            },
        )
        .unwrap();
    let show = show::ShowDocument {
        library: imported.library.clone(),
        palettes: palette::Palettes {
            palettes: vec![
                Palette::new("Straight", Body::Position(Position::PanTilt { pan: 30.0, tilt: -10.0 })),
                Palette::new("Down", Body::Position(Position::Direction { x: 0.0, y: 0.0, z: -1.0 })),
            ],
            ..palette::Palettes::default()
        },
        ..show::ShowDocument::default()
    };
    let stage = Stage::from_project(&patch, &imported.fixtures, &show);
    assert_eq!(
        stage.palettes.focus("Centre").map(|f| f.target),
        Some(centre),
        "the room's focus point is the show's to aim at"
    );
    let speeds = light_show::SpeedMasters::default();
    let played = stage.show(&speeds);
    let everyone = patch::Selection::Chans(played.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = |position: &str| {
        show_cook::items::palettes_cue(
            &lighting_item::Palettes {
                position: Some(position.into()),
                ..lighting_item::Palettes::default()
            },
            everyone.clone(),
            0.0,
            &played,
            &stage,
        )
    };
    assert!(format!("{:?}", cue("Centre").recipes).contains("FocusPoint"), "a point by name");
    let down = cue("Down");
    assert!(
        format!("{:?}", down.recipes).contains("FocusDirection") && !format!("{:?}", down.recipes).contains("FocusPoint"),
        "a direction: {:?}",
        down.recipes
    );
    let aimed = cue("Straight");
    let fixtures = played.rig.fixtures().len();
    assert_eq!(
        aimed
            .values
            .iter()
            .filter(|v| v.attr == fixture::Attribute::Pan && v.value == 30.0)
            .count(),
        fixtures,
        "every fixture's pan"
    );
    assert_eq!(
        aimed
            .values
            .iter()
            .filter(|v| v.attr == fixture::Attribute::Tilt && v.value == -10.0)
            .count(),
        fixtures,
        "and tilt"
    );
    assert!(aimed.recipes.is_empty(), "pan and tilt are values, not an aim");
}
