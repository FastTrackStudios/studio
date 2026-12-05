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

/// A press's fade in fades when sought into, as the engine plays it (#1149;
/// the engine's own test is `seeking_mid_press_lands_where_playing_to_it_does`):
/// on Out of the Black's rig, a level column on its first group pressed to
/// Half from beat 8, fading in over 4 beats, nothing else playing. Read
/// mid-fade it's between dark and Half; sought to straight, it's where
/// playing through to it is.
#[test]
fn a_press_fades_in_when_sought_into() {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId};
    let imported = imported();
    let project = &imported.project;
    let group = project.patch.groups().iter().find(|g| !g.chans.is_empty()).unwrap().name.clone();
    let mut show = project.show.clone();
    show.palettes.palettes.push(palette::Palette::new("Half", palette::Body::Intensity(palette::Intensity { level: 0.5 })));
    let half = playback::Entry { id: playback::EntryId(1), name: "Half".into(), content: playback::Content::Palette { palette: palette::PaletteRef { kind: palette::PaletteKind::Intensity, name: "Half".into() } }, mode: playback::Mode::Latch, releases_all: false };
    let column = playback::Column { entries: vec![half], ..playback::Column::new(playback::ColumnId(1), "level", Some(palette::Target::Group(group)), playback::Family::Intensity) };
    show.desk = playback::Desk::default().apply(&playback::DeskAction::AddColumn { column, index: 0 }).unwrap();
    let press = Clip { fade_in: 4.0, ..Clip::new(ClipId(1), LaneId(1), 8.0, 8.0, ClipContent::Press { entry: "Half".into() }) };
    let item = LightingItem { lanes: vec![Lane { column: Some(playback::ColumnId(1)), ..Lane::new(LaneId(1), "level") }], clips: [(press.id, press)].into_iter().collect() }
        .item(item::ItemId(1), track::TrackId(1), 0.0, 10.0);
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let played = desk_items::played(&[item], &show.desk, &playback::Live::default(), &show.palettes, &tempo, DESK);
    let stage = || Stage::from_project(&project.patch, &project.fixtures, &show);
    let frame = |lights: &mut ItemLights, k: u64, t: f64| lights.evaluate_at(k, time::Seconds(t), 0.0).universe(1).unwrap().to_vec();
    // The press from beat 8 (4 s: the item at 0 s, 120 BPM) to beat 16
    // (8 s), its fade over 4 beats to 6 s. Played through: 40 frames a
    // second from 0 to 5 s (mid-fade), on to 6.5 s (faded in).
    let mut through = lights(stage(), &played, &tempo);
    let mut at = |k: u64| frame(&mut through, k, k as f64 / 40.0);
    let dark = at(120);
    let mut mid = Vec::new();
    for k in 121..=200 {
        mid = at(k);
    }
    let mut end = Vec::new();
    for k in 201..=260 {
        end = at(k);
    }
    // Sought to 5 s straight.
    let mut sought = lights(stage(), &played, &tempo);
    let seek = frame(&mut sought, 0, 5.0);
    let lit = |frame: &[u8]| frame.iter().map(|b| u32::from(*b)).sum::<u32>();
    assert!(lit(&dark) < lit(&mid) && lit(&mid) < lit(&end), "dark {} < mid-fade {} < at Half {}", lit(&dark), lit(&mid), lit(&end));
    assert!(mid.iter().zip(&seek).all(|(a, b)| a.abs_diff(*b) <= 1), "sought to mid-fade lands where playing does");
}

