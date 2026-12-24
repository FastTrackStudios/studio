//! Out of the Black made presses of a desk (#1149, the owner's "arrangement
//! items make palette selections instead of controlling lights themselves
//! so we can see that"): every clip of every lighting item a press of a
//! desk entry, and the song lighting the rig exactly as it does today.

use std::sync::Arc;

use lighting_item::LightingItem;
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::tests::out_of_the_black::imported;
use crate::tests::plays_as_old::at;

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
    let read: Vec<LightingItem> = lighting
        .iter()
        .map(|item| LightingItem::from_data(&item.data).expect("a lighting item reads"))
        .collect();
    let converted = desk_items::convert(&read, &project.show.palettes);

    // Nothing left that a press couldn't play.
    for (item, lit) in lighting.iter().zip(&converted.items) {
        assert!(
            desk_items::unreachable(lit, &converted.desk).is_empty(),
            "item {}: {:?}",
            item.id.0,
            desk_items::unreachable(lit, &converted.desk)
        );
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
            Some(n) => item::Item {
                data: converted.items[n].to_data(),
                ..item.clone()
            },
            None => item.clone(),
        })
        .collect();
    let played = desk_items::played(
        &as_presses,
        &show.desk,
        &playback::Live::default(),
        &show.palettes,
        &imported.tempo,
        DESK,
    );

    let today: Vec<item::Item> = project.items.all().to_vec();
    let mut before = lights(
        Stage::from_project(&project.patch, &project.fixtures, &project.show),
        &today,
        &imported.tempo,
    );
    let mut after = lights(
        Stage::from_project(&project.patch, &project.fixtures, &show),
        &played,
        &imported.tempo,
    );
    let mut differ = Vec::new();
    let mut lit = 0;
    for g in 0..12_960 {
        let t = at(imported.audio_start, g);
        let a = before.evaluate_at(g as u64, t, 0.0).universe(1).unwrap().to_vec();
        let b = after
            .evaluate_at(g as u64, t, 0.0)
            .universe(1)
            .map(|u| u.to_vec())
            .unwrap_or_default();
        lit += usize::from(a.iter().any(|v| *v > 0));
        if a != b {
            let first = (0..512).find(|c| a.get(*c) != b.get(*c));
            differ.push((g, first.map(|c| (c + 1, a[c], b.get(c).copied()))));
        }
    }
    assert!(lit > 10_000, "the song lights the rig ({lit} frames)");
    assert!(
        differ.is_empty(),
        "{} of 12,960 frames differ, the first: {:?}",
        differ.len(),
        &differ[..differ.len().min(8)]
    );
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
    show.palettes.palettes.push(palette::Palette::new(
        "Half",
        palette::Body::Intensity(palette::Intensity { level: 0.5 }),
    ));
    let half = playback::Entry {
        id: playback::EntryId(1),
        name: "Half".into(),
        content: playback::Content::Palette {
            palette: palette::PaletteRef {
                kind: palette::PaletteKind::Intensity,
                name: "Half".into(),
            },
        },
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let column = playback::Column {
        entries: vec![half],
        ..playback::Column::new(
            playback::ColumnId(1),
            "level",
            Some(palette::Target::Group(group)),
            playback::Family::Intensity,
        )
    };
    show.desk = playback::Desk::default()
        .apply(&playback::DeskAction::AddColumn { column, index: 0 })
        .unwrap();
    let press = Clip {
        fade_in: 4.0,
        ..Clip::new(ClipId(1), LaneId(1), 8.0, 8.0, ClipContent::Press { entry: "Half".into() })
    };
    let item = LightingItem {
        lanes: vec![Lane {
            column: Some(playback::ColumnId(1)),
            ..Lane::new(LaneId(1), "level")
        }],
        clips: [(press.id, press)].into_iter().collect(),
    }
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
    assert!(
        lit(&dark) < lit(&mid) && lit(&mid) < lit(&end),
        "dark {} < mid-fade {} < at Half {}",
        lit(&dark),
        lit(&mid),
        lit(&end)
    );
    assert!(
        mid.iter().zip(&seek).all(|(a, b)| a.abs_diff(*b) <= 1),
        "sought to mid-fade lands where playing does"
    );
}

/// A level press replacing another on its column crossfades from it, as a
/// desk does (Sleeptalker's Tag faded up from black: the rig at 1-2%), in
/// one item and from one item to the next.
#[test]
fn a_level_press_fades_from_the_level_before_it() {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId};
    let imported = imported();
    let project = &imported.project;
    let group = project.patch.groups().iter().find(|g| !g.chans.is_empty()).unwrap().name.clone();
    let mut show = project.show.clone();
    let level = |name: &str, level: f32| palette::Palette::new(name, palette::Body::Intensity(palette::Intensity { level }));
    show.palettes.palettes.extend([level("Most", 0.8), level("Some", 0.4)]);
    let entry = |id: u32, name: &str| playback::Entry {
        id: playback::EntryId(id),
        name: name.into(),
        content: playback::Content::Palette {
            palette: palette::PaletteRef {
                kind: palette::PaletteKind::Intensity,
                name: name.into(),
            },
        },
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let column = playback::Column {
        entries: vec![entry(1, "Most"), entry(2, "Some")],
        ..playback::Column::new(
            playback::ColumnId(1),
            "level",
            Some(palette::Target::Group(group)),
            playback::Family::Intensity,
        )
    };
    show.desk = playback::Desk::default()
        .apply(&playback::DeskAction::AddColumn { column, index: 0 })
        .unwrap();
    let lane = || Lane {
        column: Some(playback::ColumnId(1)),
        ..Lane::new(LaneId(1), "level")
    };
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let stage = || Stage::from_project(&project.patch, &project.fixtures, &show);
    let lit = |frame: &[u8]| frame.iter().map(|b| u32::from(*b)).sum::<u32>();
    // "Most" from beat 0 to 8 (4 s), "Some" from 8 to 16 fading in over 2
    // beats (to 5 s); 40 frames a second.
    // Each press as written, or at an intensity of its own (the lens's
    // `intensity`: a level press's scale), which takes it out of the stack.
    // And placed from seconds (a section's time through the tempo map),
    // the first ending a hair before or after the second starts.
    let cases = [
        (1.0, 1.0, 0.0),
        (0.9, 1.0, 0.0),
        (1.0, 0.9, 0.0),
        (0.9, 0.9, 0.0),
        (1.0, 1.0, -1e-6),
        (1.0, 1.0, 1e-6),
        (0.9, 0.9, -1e-6),
    ]
    .into_iter()
    .flat_map(|(a, b, hair)| {
        let most = Clip {
            intensity: a,
            ..Clip::new(ClipId(1), LaneId(1), 0.0, 8.0 + hair, ClipContent::Press { entry: "Most".into() })
        };
        let some = |id: u32, start: f64| Clip {
            fade_in: 2.0,
            intensity: b,
            ..Clip::new(ClipId(id), LaneId(1), start, 8.0, ClipContent::Press { entry: "Some".into() })
        };
        let one = vec![
            LightingItem {
                lanes: vec![lane()],
                clips: [(ClipId(1), most.clone()), (ClipId(2), some(2, 8.0))].into_iter().collect(),
            }
            .item(item::ItemId(1), track::TrackId(1), 0.0, 8.0),
        ];
        let two = vec![
            LightingItem {
                lanes: vec![lane()],
                clips: [(ClipId(1), most)].into_iter().collect(),
            }
            .item(item::ItemId(1), track::TrackId(1), 0.0, 4.0),
            LightingItem {
                lanes: vec![lane()],
                clips: [(ClipId(1), some(1, 0.0))].into_iter().collect(),
            }
            .item(item::ItemId(2), track::TrackId(1), 4.0, 4.0),
        ];
        [
            (format!("in one item, at {a} then {b}, {hair} apart"), one),
            (format!("item to item, at {a} then {b}, {hair} apart"), two),
        ]
    });
    let mut failed = Vec::new();
    for (how, items) in cases {
        let played = desk_items::played(&items, &show.desk, &playback::Live::default(), &show.palettes, &tempo, DESK);
        let mut through = lights(stage(), &played, &tempo);
        let mut at = |k: u64| lit(through.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0).universe(1).unwrap());
        let mut levels = Vec::new();
        for k in 0..=240 {
            levels.push(at(k));
        }
        let (before, after) = (levels[150], levels[230]);
        assert!(before > after && after > 0, "{how}: Most {before} over Some {after}");
        if let Some((k, mid)) = levels
            .iter()
            .enumerate()
            .take(200)
            .skip(160)
            .find(|(_, mid)| **mid + 2 < after || **mid > before + 2)
        {
            failed.push(format!(
                "{how}: at {:.3} s the level {mid} left Most {before} .. Some {after}",
                k as f64 / 40.0
            ));
        }
        // Sought straight into the crossfade (a picture, the check): where
        // playing through lands.
        for k in [161_u64, 170, 180, 199] {
            let mut sought = lights(stage(), &played, &tempo);
            let seek = lit(sought.evaluate_at(0, time::Seconds(k as f64 / 40.0), 0.0).universe(1).unwrap());
            // As the lens reads a picture: one player for every picture, a
            // later one taken first, then a few frames up to this one.
            let mut lens = lights(stage(), &played, &tempo);
            let _ = lens.evaluate_at(1, time::Seconds(7.5), 0.0);
            let at = k as f64 / 40.0;
            for (n, back) in [0.5, 0.25, 0.1].into_iter().enumerate() {
                let _ = lens.evaluate_at(2 + n as u64, time::Seconds(at - back), 0.0);
            }
            let read = lit(lens.evaluate_at(5, time::Seconds(at), 0.0).universe(1).unwrap());
            if read.abs_diff(levels[usize::try_from(k).unwrap()]) > 2 + levels[usize::try_from(k).unwrap()] / 50 {
                failed.push(format!(
                    "{how}: read as the lens does at {at:.3} s the level {read}, played through {}",
                    levels[usize::try_from(k).unwrap()]
                ));
            }
            let played = levels[usize::try_from(k).unwrap()];
            if seek.abs_diff(played) > 2 + played / 50 {
                failed.push(format!(
                    "{how}: sought to {:.3} s the level {seek}, played through {played}",
                    k as f64 / 40.0
                ));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A level press on a column above the looks (a pin, a hit) fades from
/// what the looks show, and back to it as it fades out: a desk's fader,
/// not a rise from black (#1149, the recital pilots' Sleeptalker Tag: the
/// rig at 1-2% where the press began).
#[test]
fn a_level_press_above_the_looks_crossfades_from_them() {
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId};
    let imported = imported();
    let project = &imported.project;
    let group = project.patch.groups().iter().find(|g| !g.chans.is_empty()).unwrap().name.clone();
    let mut show = project.show.clone();
    let level = |name: &str, level: f32| palette::Palette::new(name, palette::Body::Intensity(palette::Intensity { level }));
    show.palettes.palettes.extend([level("Most", 0.8), level("Some", 0.4)]);
    let entry = |id: u32, name: &str| playback::Entry {
        id: playback::EntryId(id),
        name: name.into(),
        content: playback::Content::Palette {
            palette: palette::PaletteRef {
                kind: palette::PaletteKind::Intensity,
                name: name.into(),
            },
        },
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    for tier in [playback::Tier::Pin, playback::Tier::Hit] {
        let a = playback::Column {
            entries: vec![entry(1, "Most")],
            ..playback::Column::new(
                playback::ColumnId(1),
                "a",
                Some(palette::Target::Group(group.clone())),
                playback::Family::Intensity,
            )
        };
        let b = playback::Column {
            tier,
            entries: vec![entry(1, "Some")],
            ..playback::Column::new(
                playback::ColumnId(2),
                "b",
                Some(palette::Target::Group(group.clone())),
                playback::Family::Intensity,
            )
        };
        let mut show = show.clone();
        show.desk = playback::Desk::default()
            .apply(&playback::DeskAction::AddColumn { column: a, index: 0 })
            .unwrap()
            .apply(&playback::DeskAction::AddColumn { column: b, index: 1 })
            .unwrap();
        let most = Clip::new(ClipId(1), LaneId(1), 0.0, 16.0, ClipContent::Press { entry: "Most".into() });
        let some = Clip {
            fade_in: 2.0,
            fade_out: 2.0,
            ..Clip::new(ClipId(2), LaneId(2), 8.0, 6.0, ClipContent::Press { entry: "Some".into() })
        };
        let items = vec![
            LightingItem {
                lanes: vec![
                    Lane {
                        column: Some(playback::ColumnId(1)),
                        ..Lane::new(LaneId(1), "a")
                    },
                    Lane {
                        column: Some(playback::ColumnId(2)),
                        ..Lane::new(LaneId(2), "b")
                    },
                ],
                clips: [(ClipId(1), most), (ClipId(2), some)].into_iter().collect(),
            }
            .item(item::ItemId(1), track::TrackId(1), 0.0, 8.0),
        ];
        let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
        let played = desk_items::played(&items, &show.desk, &playback::Live::default(), &show.palettes, &tempo, DESK);
        let mut l = lights(Stage::from_project(&project.patch, &project.fixtures, &show), &played, &tempo);
        let lit = |frame: &[u8]| frame.iter().map(|b| u32::from(*b)).sum::<u32>();
        let v: Vec<u32> = (0..=320)
            .map(|k| lit(l.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0).universe(1).unwrap()))
            .collect();
        // Most to 4 s; Some fading in to 5 s, held, fading out from 6 s to
        // 7 s; Most again after.
        let (most, some) = (v[150], v[205]);
        assert!(most > some && some > 0, "{tier:?}: Most {most} over Some {some}");
        let between = |k: usize| v[k] + 2 >= some && v[k] <= most + 2;
        let wrong: Vec<(usize, u32)> = (160..=280).filter(|k| *k < v.len() && !between(*k)).map(|k| (k, v[k])).collect();
        assert!(wrong.is_empty(), "{tier:?}: frames left Most {most} .. Some {some}: {wrong:?}");
        assert!(v[180] < most && v[180] > some, "{tier:?}: mid-fade {} between", v[180]);
        assert!(v[300].abs_diff(most) <= 2, "{tier:?}: back to Most after, {}", v[300]);
    }
}
