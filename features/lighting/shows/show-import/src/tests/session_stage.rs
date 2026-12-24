//! The session plays as the venue does: the engine builds its stage from
//! the project (patch, fixture types, show library), the importer from the
//! venue's folder; the translated items must light the rig the same way
//! through either.

use std::sync::Arc;

use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::tests::out_of_the_black::imported;
use crate::tests::plays_as_old::at;

fn lights(stage: Stage, imported: &crate::Imported) -> ItemLights {
    let items: Vec<item::Item> = imported.project.items.all().to_vec();
    ItemLights::build(&PlayingItems {
        stage: Arc::new(stage),
        lists: &show_cook::items::Lists::default(),
        items: &items,
        tempo: &imported.tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    })
}

#[test]
fn the_sessions_stage_plays_the_frames_the_venues_does() {
    let imported = imported();
    let project = &imported.project;
    let from_project = Stage::from_project(&project.patch, &project.fixtures, &project.show);
    let mut venue = lights(imported.stage.clone(), &imported);
    let mut session = lights(from_project, &imported);
    let mut differ = Vec::new();
    // A second in every ten, through the song.
    for g in (0..12_960).filter(|g| g % 400 < 40) {
        let t = at(imported.audio_start, g);
        let a = venue.evaluate_at(g as u64, t, 0.0).universe(1).unwrap().to_vec();
        let b = session
            .evaluate_at(g as u64, t, 0.0)
            .universe(1)
            .map(|u| u.to_vec())
            .unwrap_or_default();
        if a != b {
            let first = (0..512).find(|c| a.get(*c) != b.get(*c));
            differ.push((g, first.map(|c| (c + 1, a[c], b.get(c).copied()))));
        }
    }
    assert!(
        differ.is_empty(),
        "{} frames differ, the first: {:?}",
        differ.len(),
        &differ[..differ.len().min(8)]
    );
}

/// With the safety stage at a 3 Hz venue ceiling (a school's), the translated show
/// has no fixture flashing faster than the ceiling anywhere in the song;
/// without it, old Studio's show did in 18 stretches (light-frames' safety
/// test).
#[test]
fn with_the_safety_stage_no_fixture_flashes_faster_than_three_hertz() {
    let imported = imported();
    let mut safe = lights(imported.stage.clone(), &imported).with_safety(
        &light_safety::SafetyRules::default()
            .apply(&light_safety::SafetyAction::SetVenueCeiling {
                hz: light_safety::BROADCAST_MAX_HZ,
            })
            .unwrap(),
    );
    let mut raw = Vec::new();
    for g in 0..12_965 {
        raw.extend_from_slice(safe.evaluate_at(g as u64, at(imported.audio_start, g), 0.0).universe(1).unwrap());
    }
    let frames = light_frames::Golden::from_raw(&raw, 40, &[1]).unwrap();
    let kinds = light_frames::Kinds::of_patch(&imported.stage.table);
    let over: Vec<_> = light_frames::flashing(&frames, &kinds, light_frames::STROBE_CEILING_HZ)
        .into_iter()
        .filter(|f| f.channel.is_some())
        .collect();
    assert!(over.is_empty(), "{over:?}");
}
