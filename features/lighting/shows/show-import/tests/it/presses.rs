//! Out of the Black made presses of a desk (#1149, the owner's "arrangement
//! items make palette selections instead of controlling lights themselves
//! so we can see that"): every clip of every lighting item a press of a
//! desk entry, and the song lighting the rig exactly as it does today.

use std::sync::Arc;

use lighting_item::LightingItem;
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::out_of_the_black::imported;
use crate::plays_as_old::at;

const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

fn lights(stage: Stage, items: &[item::Item], tempo: &tempo_map::TempoMap) -> ItemLights {
    ItemLights::build(&PlayingItems {
        stage: Arc::new(stage),
        lists: &show_cook::items::Lists::default(),
        items,
        tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    })
}

#[test]
fn out_of_the_black_as_presses_of_a_desk_plays_as_it_does_today() {
    let imported = imported();
    let project = &imported.project;
    let lighting: Vec<&item::Item> = project.items.all().iter().filter(|item| item.kind == lighting_item::KIND).collect();
    let read: Vec<LightingItem> = lighting.iter().map(|item| LightingItem::from_data(&item.data).expect("a lighting item reads")).collect();
    let converted = desk_items::convert(&read, &project.show.palettes);

    // Nothing left that a press couldn't play.
    for (item, lit) in lighting.iter().zip(&converted.items) {
        assert!(desk_items::unreachable(lit, &converted.desk).is_empty(), "item {}: {:?}", item.id.0, desk_items::unreachable(lit, &converted.desk));
        assert!(desk_items::presses(lit) || lit.clips.is_empty());
    }
    let columns = converted.desk.columns.len();
    let entries: usize = converted.desk.columns.iter().map(|c| c.entries.len()).sum();
    println!("{columns} columns, {entries} entries, {} FX palettes", converted.palettes.len());

    // The show with its desk and the FX palettes the entries name.
    let mut show = project.show.clone();
    show.palettes.palettes.extend(converted.palettes.iter().cloned());
    show.desk = converted.desk.clone();
    let as_presses: Vec<item::Item> = project
        .items
        .all()
        .iter()
        .map(|item| match lighting.iter().position(|l| l.id == item.id) {
            Some(n) => item::Item { data: converted.items[n].to_data(), ..item.clone() },
            None => item.clone(),
        })
        .collect();
    let played = desk_items::played(&as_presses, &show.desk, &playback::Live::default(), &show.palettes, &imported.tempo, DESK);

    let today: Vec<item::Item> = project.items.all().to_vec();
    let mut before = lights(Stage::from_project(&project.patch, &project.fixtures, &project.show), &today, &imported.tempo);
    let mut after = lights(Stage::from_project(&project.patch, &project.fixtures, &show), &played, &imported.tempo);
    let mut differ = Vec::new();
    let mut lit = 0;
    for g in 0..12_960 {
        let t = at(imported.audio_start, g);
        let a = before.evaluate_at(g as u64, t, 0.0).universe(1).unwrap().to_vec();
        let b = after.evaluate_at(g as u64, t, 0.0).universe(1).map(|u| u.to_vec()).unwrap_or_default();
        lit += usize::from(a.iter().any(|v| *v > 0));
        if a != b {
            let first = (0..512).find(|c| a.get(*c) != b.get(*c));
            differ.push((g, first.map(|c| (c + 1, a[c], b.get(c).copied()))));
        }
    }
    assert!(lit > 10_000, "the song lights the rig ({lit} frames)");
    assert!(differ.is_empty(), "{} of 12,960 frames differ, the first: {:?}", differ.len(), &differ[..differ.len().min(8)]);
}
