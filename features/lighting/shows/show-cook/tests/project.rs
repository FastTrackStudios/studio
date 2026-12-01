//! The profile in the project: a venue folder and a profile, imported as
//! the project's fixture types, patch (with the venue's role bindings) and
//! the show's library, play a real show exactly as the venue-based stage
//! does, frame for frame; and a show or patch saved before any of this
//! still loads, carrying none.

use show_cook::list::{ListCook, cook_list};
use show_cook::stage::venue_project;
use show_cook::{MAX_UNIVERSES, Stage};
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
    assert!(!imported.library.effects.is_empty() && !imported.patch.bindings().roles.is_empty(), "the profile and the bindings came along");
    let show = show::ShowDocument {
        library: imported.library.clone(),
        ..show::ShowDocument::default()
    };
    let project = Stage::from_project(&imported.patch, &imported.fixtures, &show);
    for (chan, want) in venue.table.iter() {
        let got = project.table.by_chan(chan).unwrap_or_else(|| panic!("fixture {chan} is patched"));
        assert_eq!(got.map, want.map, "fixture {chan}'s map");
        let differ: Vec<_> = got.profile.wheel.iter().zip(&want.profile.wheel).filter(|(a, b)| a != b).collect();
        assert!(differ.is_empty() && got.profile.wheel.len() == want.profile.wheel.len(), "fixture {chan}'s wheel: {differ:?} ({} against {})", got.profile.wheel.len(), want.profile.wheel.len());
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
    let cook = |stage: &Stage| {
        cook_list(
            ListCook {
                stage,
                list: &list,
                tempo: &tempo,
                rate: RATE,
                hz: 40,
                master: 1.0,
                song: None,
            },
            0,
            600,
        )
    };
    let (want, got) = (cook(&venue), cook(&project));
    let (mut a, mut b) = ([[0; 512]; MAX_UNIVERSES], [[0; 512]; MAX_UNIVERSES]);
    let mut lit = 0;
    for k in 0..600 {
        want.state_into(k, &mut a);
        got.state_into(k, &mut b);
        assert_eq!(a, b, "frame {k}");
        lit += usize::from(a.iter().any(|u| u.iter().any(|l| *l > 0)));
    }
    assert!(lit > 500, "the show lights the room ({lit} frames)");

    // Without the library and the bindings (as a show opened before them),
    // the effects and roles it names don't play: the frames differ.
    let bare = Stage::from_project(&imported.patch.set_bindings(&patch::Bindings::default()).unwrap(), &imported.fixtures, &show::ShowDocument::default());
    assert_ne!(cook(&bare).changes(300), want.changes(300));
}

#[test]
fn a_show_and_a_patch_saved_before_carry_none_and_load() {
    let show: show::ShowDocument = serde_json::from_str(r#"{"name": "Sunday", "profile": "../profiles/ignition.ig-profile", "lists": []}"#).unwrap();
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
    assert_eq!(serde_json::from_str::<patch::Patch>(&text).unwrap().bindings(), imported.patch.bindings());
}

#[test]
fn a_nameless_entry_or_role_is_refused() {
    let mut library = show::Library::default();
    library.effects.insert(" ".into(), show::Json("{}".into()));
    assert_eq!(show::ShowDocument::default().set_library(&library), Err(show::ShowError::UnnamedInLibrary));
    let mut bindings = patch::Bindings::default();
    bindings.roles.insert(String::new(), patch::Selection::Group("Washers".into()));
    assert_eq!(patch::Patch::default().set_bindings(&bindings), Err(patch::PatchError::UnnamedRole));
}
