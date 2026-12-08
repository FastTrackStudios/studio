//! The show as an Ignition folder of tracks, its scenes as items naming
//! the library's scenes: laid out as a light show is made in the
//! arrangement, and playing exactly as the one item it was cut from.

use std::sync::Arc;

use lighting_item::{ClipContent, LightingItem, PresetKind};
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::out_of_the_black::imported;
use crate::plays_as_old::at;

fn lights(imported: &show_import::Imported, items: &[item::Item]) -> ItemLights {
    ItemLights::build(&PlayingItems {
        stage: Arc::new(imported.stage.clone()),
        lists: &show_cook::items::Lists::default(),
        items,
        tempo: &imported.tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    })
}

#[test]
fn the_show_is_an_ignition_folder_of_tracks_with_its_scenes_as_items() {
    let imported = imported();
    let project = &imported.project;
    let tracks = project.tracks.all();
    assert_eq!(
        (tracks[0].id, tracks[0].name.as_str(), tracks[0].parent),
        (show_import::project::IGNITION, "Ignition", None)
    );
    // The lighting layers, then the drums' hit tracks in their folder.
    let drums = tracks
        .iter()
        .find(|t| t.name == show_import::drum_markers::DRUM_HITS)
        .expect("the Drum hits folder");
    assert_eq!(drums.parent, Some(show_import::project::IGNITION));
    let layers: Vec<&track::Track> = tracks[1..]
        .iter()
        .filter(|t| t.id != drums.id && t.parent != Some(drums.id))
        .collect();
    assert!(layers.iter().all(|t| t.parent == Some(show_import::project::IGNITION)));
    let names: Vec<&str> = layers.iter().map(|t| t.name.as_str()).collect();
    // A track per target the show aims at: a role, roles together (the
    // trees as one colour layer), or a part of one (a mover by where it is).
    assert_eq!(
        &names[..8],
        ["Looks", "Movers", "Key + Fill", "Wash", "Back", "Floor", "Bars", "Audience"]
    );
    assert!(names.contains(&"Movers (x < -2.8)"), "{names:?}");
    // The hits' tracks last.
    let first_hits = names.iter().position(|n| n.starts_with("Hits ")).expect("hits tracks");
    assert!(names[first_hits..].iter().all(|n| n.starts_with("Hits ")), "{names:?}");
    // On the ruler, the sections and the band's notes; the drums' onsets
    // are hit items (#1149) and the cues the scenes, not markers.
    assert!(project.marks.markers().iter().all(|m| !m.name.is_empty()));
    assert_eq!(project.marks.markers().len(), 5);
    assert_eq!(project.marks.regions().len(), 21);
    // Every scene is an item on its track, none overlapping another there.
    for track in &layers {
        let mut on: Vec<&item::Item> = project.items.all().iter().filter(|i| i.track == track.id).collect();
        assert!(!on.is_empty(), "{} holds no scene", track.name);
        on.sort_by(|a, b| a.position.total_cmp(&b.position));
        assert!(
            on.windows(2).all(|w| w[0].end() <= w[1].position + 1e-9),
            "scenes overlap on {}",
            track.name
        );
    }
}

/// A myDMX super scene's blocks play the bank's scenes: changed in the
/// bank, changed everywhere. Every palettes set is the library's scene by
/// name; one played again is the same scene.
#[test]
fn every_set_names_a_library_scene_and_a_repeated_one_is_shared() {
    let imported = imported();
    let library = &imported.project.show.library.scenes;
    let mut sets = 0;
    for item in imported.project.items.all().iter().filter(|i| i.kind == lighting_item::KIND) {
        let read = LightingItem::from_data(&item.data).unwrap();
        for clip in read.clips.values() {
            if let ClipContent::Preset {
                kind: PresetKind::Set,
                name,
                palettes,
            } = &clip.content
            {
                sets += 1;
                assert!(palettes.is_empty(), "{name} carries its own palettes");
                assert!(library.contains_key(name), "{name} isn't in the library");
                assert!(imported.stage.scenes.contains_key(name));
            }
        }
    }
    println!("{sets} sets play {} library scenes", library.len());
    assert!(library.len() < sets, "no scene is played twice");
}

/// The folder plays as the one item it was cut from: the show's one cue
/// stack across every track (`show_cook::items::folded`), the hits on
/// theirs. Every other frame of the song, byte for byte.
#[test]
fn the_folder_plays_exactly_as_the_one_item_it_was_cut_from() {
    let imported = imported();
    let whole = imported.translation.item.item(
        item::ItemId(1),
        track::TrackId(1),
        0.0,
        imported.tempo.seconds_at(time::Beats(imported.translation.end_beat)).0,
    );
    let mut one = lights(&imported, &[whole]);
    let mut folder = lights(&imported, imported.project.items.all());
    let mut differ = Vec::new();
    for g in (0..12_965).step_by(2) {
        let t = at(imported.audio_start, g);
        let a = one.evaluate_at(g as u64, t, 0.0).universe(1).unwrap().to_vec();
        let b = folder.evaluate_at(g as u64, t, 0.0).universe(1).unwrap().to_vec();
        if a != b {
            differ.push((g, (0..512).find(|c| a[*c] != b[*c]).map(|c| (c + 1, a[c], b[c]))));
        }
    }
    assert!(
        differ.is_empty(),
        "{} frames differ, the first: {:?}",
        differ.len(),
        &differ[..differ.len().min(8)]
    );
}
