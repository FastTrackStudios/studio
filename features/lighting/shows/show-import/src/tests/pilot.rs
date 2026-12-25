//! What the pilot agent found lighting a real song for Room 138 (#1149):
//! a fresh song given the venue and a desk from its rig, as the agent did,
//! pressed, and read back as the stage reads the wire.

use std::sync::Arc;

use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

/// A fresh song with Room 138's rig, palettes and library, and its
/// starting desk.
pub fn room() -> project::ProjectState {
    let data = lighting_data::root().join("data");
    let mut docs = light_fixture::Library::load_dir(data.join("fixtures"));
    docs.load_aliases(data.join("gdtf/aliases.json"));
    let venue =
        show_cook::stage::venue_project(&data.join("venues/room138-cbu"), &data.join("profiles/ignition.ig-profile"), &docs).unwrap();
    let fresh = project::ProjectState::default();
    let mut lit = fresh
        .apply_all(&crate::venue::venue_actions(&fresh, &venue).unwrap().actions)
        .unwrap();
    let library = light_show::contract::library_from_contract(&lit.show.library).unwrap().0.effects;
    let effects: Vec<(String, bool)> = library.iter().map(|(n, r)| (n.clone(), r.timing.once)).collect();
    // As the engine's desk_from_rig makes it: each FX column what its group can show.
    let needs = |name: &str| {
        let (moves, beam, strobe) = library.get(name).map(show_cook::items::effect_needs).unwrap_or_default();
        desk_items::Needs { moves, beam, strobe }
    };
    let made = desk_items::starting_desk_needing(
        &lit.patch,
        &lit.fixtures,
        &lit.show.palettes,
        &effects,
        &needs,
        &lit.show.library.scenes.keys().cloned().collect::<Vec<_>>(),
    );
    lit.show.palettes.palettes.extend(made.palettes);
    for (name, palettes) in &made.scenes {
        lit.show
            .library
            .scenes
            .insert(name.clone(), show::Json(serde_json::to_string(palettes).unwrap()));
    }
    lit.show.desk = made.desk;
    lit
}

/// The column named `name`.
pub fn column(project: &project::ProjectState, name: &str) -> playback::ColumnId {
    project
        .show
        .desk
        .columns
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no column {name}"))
        .id
}

/// An item of presses, from 0 s for 8 beats: `(column, entry, intensity)`,
/// a lane each.
pub fn pressing(presses: &[(playback::ColumnId, &str, f64)]) -> item::Item {
    let mut lit = LightingItem::default();
    for (n, (column, entry, intensity)) in presses.iter().enumerate() {
        let lane = LaneId(u32::try_from(n + 1).unwrap());
        lit.lanes.push(Lane {
            column: Some(*column),
            ..Lane::new(lane, format!("lane {n}"))
        });
        let clip = Clip {
            intensity: *intensity,
            ..Clip::new(ClipId(lane.0), lane, 0.0, 8.0, ClipContent::Press { entry: (*entry).into() })
        };
        lit.clips.insert(clip.id, clip);
    }
    lit.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0)
}

/// What the rig shows at 2 s with `items` playing, as the stage reads it.
pub fn shown(project: &project::ProjectState, items: &[item::Item]) -> Vec<stage_picture::Reading> {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let played = desk_items::played(
        items,
        &project.show.desk,
        &playback::Live::default(),
        &project.show.palettes,
        &tempo,
        DESK,
    );
    let stage = Arc::new(Stage::from_project(&project.patch, &project.fixtures, &project.show));
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let mut frame = Vec::new();
    for k in 0..=80 {
        frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0).levels.to_vec();
    }
    let numbers = lights.evaluate_at(80, time::Seconds(2.0), 0.0).numbers;
    stage_picture::readings(&project.patch, &project.fixtures, |u| {
        numbers.iter().position(|n| *n == u && u != 0).map(|i| &frame[i])
    })
}

/// Universe 1's bytes at 2 s with `items` playing.
pub fn bytes(project: &project::ProjectState, items: &[item::Item]) -> Vec<u8> {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let played = desk_items::played(
        items,
        &project.show.desk,
        &playback::Live::default(),
        &project.show.palettes,
        &tempo,
        DESK,
    );
    let stage = Arc::new(Stage::from_project(&project.patch, &project.fixtures, &project.show));
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let mut frame = Vec::new();
    for k in 0..=80 {
        frame = lights
            .evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0)
            .universe(1)
            .unwrap()
            .to_vec();
    }
    frame
}

/// The readings of group `name`'s fixtures.
pub fn of_group<'r>(
    project: &project::ProjectState,
    readings: &'r [stage_picture::Reading],
    name: &str,
) -> Vec<&'r stage_picture::Reading> {
    let chans = &project
        .patch
        .groups()
        .iter()
        .find(|g| g.name == name)
        .unwrap_or_else(|| panic!("no group {name}"))
        .chans;
    readings.iter().filter(|r| chans.contains(&r.fixture.chan)).collect()
}

/// The colour Wall Bars show (at full) and their level, the first of them.
fn wall_bars_lit(room: &project::ProjectState, presses: &[(playback::ColumnId, &str, f64)]) -> ([u8; 3], f32) {
    let read = shown(room, &[pressing(presses)]);
    let bar = &of_group(room, &read, "Wall Bars")[0].fixture;
    (bar.colour, bar.intensity)
}

/// The colour Wall Bars show, at full.
fn wall_bars(room: &project::ProjectState, presses: &[(playback::ColumnId, &str, f64)]) -> [u8; 3] {
    wall_bars_lit(room, presses).0
}

/// A press's intensity scales its level and changes nothing else (the
/// pilot: Wall Bars level Full at 0.3 under Wall Bars colour read green):
/// on RGB bars with no dimmer channel the level scales the colour resolved;
/// and which of two overlapping groups' presses wins (Bars holds Wall
/// Bars) is their lanes' order, whatever either's intensity. Before, a
/// press at an intensity under 1 played apart from its item's cue stack,
/// so the winner moved with the intensity.
#[test]
fn a_press_intensity_scales_its_level_and_changes_nothing_else() {
    let room = room();
    let (level, colour) = (column(&room, "Wall Bars level"), column(&room, "Wall Bars colour"));
    let (bars, bars_level) = (column(&room, "Bars colour"), column(&room, "Bars level"));
    let (full, at_full) = wall_bars_lit(&room, &[(colour, "Blue", 1.0), (level, "Full", 1.0)]);
    let (low, at_low) = wall_bars_lit(&room, &[(colour, "Blue", 1.0), (level, "Full", 0.3)]);
    assert!(
        (at_low - 0.3 * at_full).abs() < 0.02,
        "the level at 0.3: {at_low} against {at_full}"
    );
    assert!(
        low.iter().zip(full).all(|(a, b)| a.abs_diff(b) <= 3),
        "the same Blue: {low:?} against {full:?}"
    );
    assert!(low[2] > low[0] && low[2] > low[1], "still blue: {low:?}");
    // The Bars' Green on a later lane wins Wall Bars at any intensity of
    // either; on an earlier one, Wall Bars' Blue does.
    let after =
        |blue: f64, lvl: (&'static str, f64)| wall_bars(&room, &[(colour, "Blue", blue), (level, lvl.0, lvl.1), (bars, "Green", 1.0)]);
    for (blue, lvl) in [(1.0, ("Half", 1.0)), (0.8, ("Full", 1.0)), (1.0, ("Full", 0.3))] {
        let shown = after(blue, lvl);
        assert!(
            shown[1] > shown[0] && shown[1] > shown[2],
            "Green on the later lane, Blue at {blue}, level {lvl:?}: {shown:?}"
        );
    }
    let before = |blue: f64| {
        wall_bars(
            &room,
            &[
                (bars, "Green", 1.0),
                (bars_level, "Full", 1.0),
                (colour, "Blue", blue),
                (level, "Full", 1.0),
            ],
        )
    };
    assert_eq!(before(0.8), before(1.0), "a colour press's intensity changes nothing");
}

/// A tower's lamps and its master (the pilot's finding 2): Towers holds the
/// four fixtures' own records (the master: level, strobe, the bar's
/// colour), Tower Lamps their 24 lamps (each its own white and RGB). A
/// colour on the lamps shows under the towers' level: the starting desk's
/// Towers level is on their lamps too. Under no level the lamps are dark,
/// as any fixture with a dimmer is. The patch says how the groups stand.
#[test]
fn a_towers_level_opens_its_lamps_and_the_groups_say_how_they_stand() {
    let room = room();
    let (colour, towers, lamps_level) = (
        column(&room, "Tower Lamps colour"),
        column(&room, "Towers level"),
        column(&room, "Tower Lamps level"),
    );
    let dark = bytes(&room, &[pressing(&[(colour, "Blue", 1.0)])]);
    assert!(dark[..33].iter().all(|b| *b == 0), "no level, dark: {:?}", &dark[..33]);
    let under_towers = bytes(&room, &[pressing(&[(colour, "Blue", 1.0), (towers, "Full", 1.0)])]);
    let under_lamps = bytes(&room, &[pressing(&[(colour, "Blue", 1.0), (lamps_level, "Full", 1.0)])]);
    assert_eq!(
        &under_towers[..33],
        &under_lamps[..33],
        "the towers' level opens the lamps as their own does"
    );
    assert!(
        under_towers[0] == 255 && under_towers[17] == 255,
        "the master open, lamp 1's blue up: {:?}",
        &under_towers[..33]
    );
    let relations = room.patch.relations();
    let of = |name: &str| relations.iter().find(|r| r.name == name).unwrap().clone();
    assert_eq!(of("Tower Lamps").needs_master, vec!["Towers".to_string()]);
    assert!(of("Towers").lamps_in.contains(&"Tower Lamps".to_string()), "{:?}", of("Towers"));
    assert!(of("Bars").covers.contains(&"Wall Bars".to_string()) && of("Wall Bars").within.contains(&"Bars".to_string()));
    assert!(of("Tower Lamps").covers.contains(&"Tower 1".to_string()));
}

/// The starting desk's colours follow the scheme and its levels are
/// several (the pilot made 56 entries by hand), and a hit flashes a colour
/// at full on a dark RGB group (finding 3: a hit entry held a colour alone,
/// which flashes nothing there).
#[test]
fn the_starting_desk_has_scheme_slots_levels_and_hits_that_light() {
    let mut room = room();
    // A scheme, as the pilot's song had, then the desk made again.
    room.show.palettes = room
        .show
        .palettes
        .apply(&palette::PaletteAction::AddScheme {
            scheme: palette::Scheme {
                name: "Song".into(),
                slots: [
                    ("Primary".to_string(), "Blue".to_string()),
                    ("Accent".to_string(), "Red".to_string()),
                ]
                .into_iter()
                .collect(),
                meta: palette::Meta::default(),
            },
        })
        .unwrap();
    room.show.palettes = room
        .show
        .palettes
        .apply(&palette::PaletteAction::SetScheme {
            scheme: Some("Song".into()),
        })
        .unwrap();
    let effects: Vec<(String, bool)> = Vec::new();
    let made = desk_items::starting_desk(&room.patch, &room.fixtures, &room.show.palettes, &effects, &[]);
    room.show.palettes.palettes.extend(made.palettes.clone());
    for (name, palettes) in &made.scenes {
        room.show
            .library
            .scenes
            .insert(name.clone(), show::Json(serde_json::to_string(palettes).unwrap()));
    }
    room.show.desk = made.desk;
    let names = |column: &str| {
        room.show
            .desk
            .column(column_of(&room, column))
            .unwrap()
            .entries
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    let colours = names("Wall Bars colour");
    assert_eq!(&colours[..2], ["Accent", "Primary"], "the scheme's slots first: {colours:?}");
    assert_eq!(&names("Wall Bars level")[..5], ["Low", "Half", "Soft", "High", "Full"]);
    assert!(names("Wall Bars hits").contains(&"Blue Full".to_string()));
    // A hit alone on the dark Wall Bars: blue, at full.
    let hits = column(&room, "Wall Bars hits");
    let entry = room
        .show
        .desk
        .column(hits)
        .unwrap()
        .entries
        .iter()
        .find(|e| e.name == "Blue Full")
        .unwrap()
        .clone();
    let live = playback::Live::default()
        .apply(
            &room.show.desk,
            &playback::PlaybackAction::FlashEntry {
                column: hits,
                entry: entry.id,
                down: true,
            },
            &playback::Owner::Hand { by: "test".into() },
            0.0,
        )
        .unwrap();
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let played = desk_items::played(&[], &room.show.desk, &live, &room.show.palettes, &tempo, DESK);
    let stage = Arc::new(Stage::from_project(&room.patch, &room.fixtures, &room.show));
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let frame = lights.evaluate_at(4, time::Seconds(0.1), 0.0).clone();
    let read = stage_picture::readings(&room.patch, &room.fixtures, |u| frame.universe(u));
    let bar = of_group(&room, &read, "Wall Bars")[0].fixture.colour;
    assert!(bar[2] > 200 && bar[2] > bar[0], "the hit flashes blue: {bar:?}");
    // Primary, through the scheme: Blue.
    let primary = wall_bars(
        &room,
        &[
            (column(&room, "Wall Bars colour"), "Primary", 1.0),
            (column(&room, "Wall Bars level"), "Full", 1.0),
        ],
    );
    let blue = wall_bars(
        &room,
        &[
            (column(&room, "Wall Bars colour"), "Blue", 1.0),
            (column(&room, "Wall Bars level"), "Full", 1.0),
        ],
    );
    assert_eq!(primary, blue, "a slot plays the scheme's colour");
}

fn column_of(room: &project::ProjectState, name: &str) -> playback::ColumnId {
    column(room, name)
}

/// What the stage reads (the check's and the picture's) is what the rig
/// shows (the pilot's finding 4): a mover's colour is its wheel's, a bar
/// with no dimmer reads its level from its colour, a bar's colour reads as
/// the palette it was solved for, not as its emitters' bytes, and a tower's
/// lamp reads its own channels.
#[test]
fn the_stage_reads_what_the_rig_shows() {
    let room = room();
    let press = |presses: &[(&str, &str)]| -> Vec<stage_picture::Reading> {
        let presses: Vec<(playback::ColumnId, &str, f64)> = presses.iter().map(|(c, e)| (column(&room, c), *e, 1.0)).collect();
        shown(&room, &[pressing(&presses)])
    };
    let first = |read: &[stage_picture::Reading], group: &str| of_group(&room, read, group)[0].fixture.clone();
    let movers = press(&[("Movers colour", "Red"), ("Movers level", "Full")]);
    let mover = first(&movers, "Movers");
    let m = room.patch.get(mover.chan).unwrap();
    let b = bytes(
        &room,
        &[pressing(&[
            (column(&room, "Movers colour"), "Red", 1.0),
            (column(&room, "Movers level"), "Full", 1.0),
        ])],
    );
    let at = usize::from(m.addresses[0].start_channel) - 1;
    println!("MOVERBYTES {:?}", &b[at..at + 11]);
    assert!(
        mover.colour[0] > 200 && mover.colour[1] < 60 && mover.colour[2] < 60,
        "the wheel's red: {:?}",
        mover.colour
    );
    let half = press(&[("Wall Bars colour", "Green"), ("Wall Bars level", "Half")]);
    let bar = first(&half, "Wall Bars");
    assert!(
        (bar.intensity - 0.5).abs() < 0.1,
        "at Half, read from its colour: {}",
        bar.intensity
    );
    let green = [0.1_f32, 0.85, 0.2].map(|c| c / 0.85 * 255.0);
    assert!(
        bar.colour.iter().zip(green).all(|(a, b)| (f32::from(*a) - b).abs() < 30.0),
        "Green as the palette, at full: {:?} against {green:?}",
        bar.colour
    );
    let lamps = press(&[("Tower Lamps colour", "Blue"), ("Tower Lamps level", "Full")]);
    let lamp = first(&lamps, "Tower Lamps");
    assert!(
        lamp.colour[2] > 200 && lamp.colour[2] > lamp.colour[0],
        "a lamp's own blue: {:?}",
        lamp.colour
    );
    assert!(lamp.intensity > 0.9);
}

/// A press placed, an entry or a palette added, is a history update the
/// size of the edit (the pilot's finding 5: 147 placements grew the
/// history to 84 MB): on Room 138's song with its 109-column desk, each of
/// 147 press clips added through the action the lens sends, a desk entry,
/// a palette, kept to a few hundred bytes. (Times: the player's rebuild,
/// what each edit costs most, is `ItemLights::rebuild`'s; not asserted.)
#[test]
fn a_placement_is_a_history_update_the_size_of_the_edit() {
    let room = room();
    let mut doc = loro_project::LoroProject::new(1);
    doc.execute_all(&room.building_actions()).unwrap();
    let columns: Vec<playback::ColumnId> = room
        .show
        .desk
        .columns
        .iter()
        .filter(|c| c.name.ends_with(" level") || c.name.ends_with(" colour"))
        .take(21)
        .map(|c| c.id)
        .collect();
    let mut lit = LightingItem::default();
    for (n, column) in columns.iter().enumerate() {
        lit.lanes.push(Lane {
            column: Some(*column),
            ..Lane::new(LaneId(u32::try_from(n).unwrap() + 1), format!("lane {n}"))
        });
    }
    let item = lit.item(item::ItemId(1), track::TrackId(1), 0.0, 300.0);
    doc.execute_all(&[
        project::ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "Lights"),
        }),
        project::ProjectAction::Item(item::ItemAction::AddItem { item }),
    ])
    .unwrap();
    for n in 0..147_u32 {
        let column = columns[(n % 21) as usize];
        let entry = room.show.desk.column(column).unwrap().entries[0].name.clone();
        let clip = Clip::new(
            ClipId(n + 1),
            LaneId(n % 21 + 1),
            f64::from(n / 21) * 8.0,
            8.0,
            ClipContent::Press { entry },
        );
        let action = lighting_item::LightingItemAction::EditLighting {
            id: item::ItemId(1),
            edit: lighting_item::Edit::AddClip { clip },
        };
        let edits: Vec<project::ProjectAction> = action
            .to_item_actions(&doc.state().items)
            .unwrap()
            .into_iter()
            .map(project::ProjectAction::from)
            .collect();
        let update = doc.execute_all(&edits).unwrap();
        assert!(update.len() < 2_000, "clip {n}: {} bytes", update.len());
    }
    let entry = playback::Entry {
        id: playback::EntryId(99),
        name: "Extra".into(),
        content: playback::Content::Off,
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let desk = doc
        .execute_all(&[project::ProjectAction::Desk(playback::DeskAction::AddDeskEntry {
            column: columns[0],
            entry,
            index: 99,
        })])
        .unwrap();
    assert!(
        desk.len() < 2_000,
        "a desk entry: {} bytes (the desk was 747 KB a time)",
        desk.len()
    );
    let palette = doc
        .execute_all(&[project::ProjectAction::Palette(palette::PaletteAction::AddPalette {
            palette: palette::Palette::new("Cold", palette::Body::Colour(palette::Colour::rgb(0.2, 0.4, 1.0))),
        })])
        .unwrap();
    assert!(palette.len() < 1_000, "a palette: {} bytes", palette.len());
}

/// A movement effect moves each head about where the look aims it (the
/// second pilot's finding 1: with "circle" on the movers aimed at
/// Audience Front, every head had the circle's own pan and tilt). Under
/// circle, sway and nod the four heads keep their aim's spread, all
/// moved by one offset.
#[test]
fn a_movement_effect_moves_each_head_about_its_aim() {
    let room = room();
    let heads = |fx: Option<&str>| -> Vec<(f32, f32)> {
        let mut presses = vec![
            (column(&room, "Movers position"), "Audience Front", 1.0),
            (column(&room, "Movers level"), "Full", 1.0),
        ];
        if let Some(fx) = fx {
            presses.push((column(&room, "Movers FX"), fx, 1.0));
        }
        let read = shown(&room, &[pressing(&presses)]);
        of_group(&room, &read, "Movers")
            .iter()
            .map(|r| (r.fixture.pan.unwrap(), r.fixture.tilt.unwrap()))
            .collect()
    };
    let aimed = heads(None);
    assert!(
        aimed.windows(2).any(|w| (w[0].0 - w[1].0).abs() > 5.0),
        "the heads aim apart: {aimed:?}"
    );
    for fx in ["circle", "sway", "nod"] {
        let moved = heads(Some(fx));
        let offset = (moved[0].0 - aimed[0].0, moved[0].1 - aimed[0].1);
        for (head, (now, was)) in moved.iter().zip(&aimed).enumerate() {
            assert!(
                (now.0 - was.0 - offset.0).abs() < 2.5 && (now.1 - was.1 - offset.1).abs() < 2.5,
                "{fx}, head {head}: {now:?} from {was:?}, the others moved by {offset:?}"
            );
        }
        assert!(moved != aimed, "{fx} moves them");
    }
}

/// Each of Room 138's colours on its movers' wheel (white, red, pale blue,
/// orange, blue, yellow, green, pink) lands on the slot a person would
/// choose (the second pilot's finding 3: Amber and Deep Amber took yellow
/// though there's an orange; Gold, Straw and Warm White took white; Blue
/// took pale blue; recital pilots: Gold, on the yellow gel, read olive in
/// the haze, and takes the orange). The wheel's order is the data's
/// guess, and the type says so.
#[test]
fn each_colour_takes_the_wheel_slot_a_person_would() {
    let room = room();
    let chan = room.patch.groups().iter().find(|g| g.name == "Movers").unwrap().chans[0];
    let head = room.patch.get(chan).unwrap();
    let kind = room.fixtures.get(&head.fixture.fixture_type).unwrap();
    assert!(kind.colour.wheel_guessed, "the heads' wheel order is unverified, and said");
    let wheel = kind
        .modes
        .get(&head.fixture.mode)
        .unwrap()
        .channels
        .offset_of(&fixture::Attribute::ColorWheel { slot: 0 })
        .unwrap();
    let at = usize::from(head.addresses[0].start_channel) - 1 + usize::from(wheel);
    let slot = |colour: &str| -> String {
        let b = bytes(
            &room,
            &[pressing(&[
                (column(&room, "Movers colour"), colour, 1.0),
                (column(&room, "Movers level"), "Full", 1.0),
            ])],
        );
        kind.colour
            .wheel
            .iter()
            .min_by_key(|s| s.value.abs_diff(b[at]))
            .unwrap()
            .name
            .clone()
    };
    for (colour, want) in [
        ("Open White", "white"),
        ("Warm White", "white"),
        ("Cool White", "white"),
        ("Straw", "yellow"),
        ("Gold", "orange"),
        ("Amber", "orange"),
        ("Deep Amber", "orange"),
        ("Red", "red"),
        ("Deep Red", "red"),
        ("Magenta", "pink"),
        ("Pink", "pink"),
        ("Sky", "pale blue"),
        ("Cyan", "pale blue"),
        ("Blue", "blue"),
        ("Deep Blue", "blue"),
        ("Congo", "blue"),
        ("Green", "green"),
        ("Deep Green", "green"),
    ] {
        assert_eq!(slot(colour), want, "{colour}");
    }
}

/// A desk made before the song had a scheme, refreshed after: the colour
/// columns gain the scheme's slots, the hit columns their hits, and an
/// entry made by hand stays (the second pilot's finding 4: a second
/// desk_from_rig was refused, the slots never came). Refreshed again,
/// nothing changes.
#[test]
fn a_desk_refreshed_gains_the_schemes_slots_and_keeps_its_own() {
    let room = room();
    let effects: Vec<(String, bool)> = Vec::new();
    let mut desk = room.show.desk.clone();
    let colour = column(&room, "Wall Bars colour");
    let mine = playback::Entry {
        id: playback::EntryId(900),
        name: "My Teal".into(),
        content: playback::Content::Off,
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    desk = desk
        .apply(&playback::DeskAction::AddDeskEntry {
            column: colour,
            entry: mine.clone(),
            index: 0,
        })
        .unwrap();
    let mut palettes = room.show.palettes.clone();
    palettes = palettes
        .apply(&palette::PaletteAction::AddScheme {
            scheme: palette::Scheme {
                name: "Song".into(),
                slots: [
                    ("Primary".to_string(), "Blue".to_string()),
                    ("Accent".to_string(), "Red".to_string()),
                ]
                .into_iter()
                .collect(),
                meta: palette::Meta::default(),
            },
        })
        .unwrap();
    let scenes: Vec<String> = room.show.library.scenes.keys().cloned().collect();
    let fresh = desk_items::starting_desk(&room.patch, &room.fixtures, &palettes, &effects, &scenes);
    let refreshed = desk_items::refreshed(&desk, &fresh.desk);
    let names = |desk: &playback::Desk, name: &str| {
        desk.columns
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .entries
            .iter()
            .map(|e| e.name.clone())
            .collect::<Vec<_>>()
    };
    let colours = names(&refreshed, "Wall Bars colour");
    assert!(
        colours.contains(&"Primary".to_string()) && colours.contains(&"Accent".to_string()),
        "{colours:?}"
    );
    assert_eq!(colours[0], "My Teal", "the hand-made entry kept, where it was");
    assert!(names(&refreshed, "Wall Bars hits").contains(&"Accent Full".to_string()));
    assert!(fresh.scenes.iter().any(|(n, _)| n == "Accent Full"), "its scene made with it");
    assert_eq!(
        refreshed.columns.len(),
        desk.columns.len(),
        "no column added: the groups are the same"
    );
    assert_eq!(desk_items::refreshed(&refreshed, &fresh.desk), refreshed, "again: nothing");
}

/// The towers' hit column flashes the whole tower (the recital pilots: a
/// hit on "Towers hits" acted on the four masters alone, so the lamps kept
/// their magenta and the master read orange): over lamps coloured red at
/// a level, every lamp the hit's colour at full, and the master with them.
#[test]
fn a_hit_on_the_towers_hit_column_turns_every_lamp_its_colour_at_full() {
    let room = room();
    let (lamps, level, hits) = (
        column(&room, "Tower Lamps colour"),
        column(&room, "Towers level"),
        column(&room, "Towers hits"),
    );
    let read = shown(
        &room,
        &[pressing(&[(lamps, "Red", 1.0), (level, "Half", 1.0), (hits, "Blue Full", 1.0)])],
    );
    let lamps = of_group(&room, &read, "Tower Lamps");
    assert_eq!(lamps.len(), 24);
    for lamp in &lamps {
        let f = &lamp.fixture;
        assert!(
            f.intensity > 0.95 && f.colour[2] > 200 && f.colour[0] < 60,
            "{} at {:.2}, {:?}: not the hit's Blue at full",
            f.name,
            f.intensity,
            f.colour
        );
    }
    for master in of_group(&room, &read, "Towers") {
        let f = &master.fixture;
        assert!(
            f.intensity > 0.95 && f.colour[2] > 200 && f.colour[0] < 60,
            "{} at {:.2}, {:?}",
            f.name,
            f.intensity,
            f.colour
        );
    }
}

/// A mover lit at a section's start is at that section's position from its
/// first frame: dark before, it moved there in the dark (a pre-move, as a
/// desk's move in black does); lit before at another, it's there at once
/// (the output has no motor: a real head's travel is its own). The
/// recital pilots: the lens flagged dark heads off their section's aim.
#[test]
fn a_mover_lit_at_a_section_start_is_at_its_position_from_the_first_frame() {
    let room = room();
    let (position, level) = (column(&room, "Movers position"), column(&room, "Movers level"));
    let entries: Vec<String> = room
        .show
        .desk
        .columns
        .iter()
        .find(|c| c.id == position)
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.content != playback::Content::Off)
        .map(|e| e.name.clone())
        .collect();
    assert!(entries.len() >= 2, "{entries:?}");
    let (first, second) = (entries[0].clone(), entries[1].clone());
    let movers: Vec<u32> = room.patch.groups().iter().find(|g| g.name == "Movers").unwrap().chans.clone();
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    for lit_before in [false, true] {
        // Beats 0-8 (0-4 s) the first position, 8-16 the second; lit from
        // beat 8, or all along.
        let mut item = LightingItem::default();
        item.lanes.push(Lane {
            column: Some(position),
            ..Lane::new(LaneId(1), "position")
        });
        item.lanes.push(Lane {
            column: Some(level),
            ..Lane::new(LaneId(2), "level")
        });
        let press = |id: u32, lane: u32, start: f64, length: f64, entry: &str| {
            Clip::new(ClipId(id), LaneId(lane), start, length, ClipContent::Press { entry: entry.into() })
        };
        for clip in [
            press(1, 1, 0.0, 8.0, &first),
            press(2, 1, 8.0, 8.0, &second),
            if lit_before {
                press(3, 2, 0.0, 16.0, "Full")
            } else {
                press(3, 2, 8.0, 8.0, "Full")
            },
        ] {
            item.clips.insert(clip.id, clip);
        }
        let items = [item.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0)];
        let played = desk_items::played(
            &items,
            &room.show.desk,
            &playback::Live::default(),
            &room.show.palettes,
            &tempo,
            DESK,
        );
        let stage = Arc::new(Stage::from_project(&room.patch, &room.fixtures, &room.show));
        let mut lights = ItemLights::build(&PlayingItems {
            stage,
            lists: &show_cook::items::Lists::default(),
            items: &played,
            tempo: &tempo,
            rate: SampleRate::constant(48_000),
            hz: 40,
            hand: None,
        });
        let mut aims: Vec<Vec<(f32, f32, f32)>> = Vec::new();
        for k in 0..=280_u64 {
            let frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0);
            let read = stage_picture::readings(&room.patch, &room.fixtures, |u| frame.universe(u));
            aims.push(
                read.iter()
                    .filter(|r| movers.contains(&r.fixture.chan))
                    .map(|r| (r.fixture.pan.unwrap_or(0.0), r.fixture.tilt.unwrap_or(0.0), r.fixture.intensity))
                    .collect(),
            );
        }
        let (at_start, settled, before) = (&aims[160], &aims[260], &aims[150]);
        for (n, ((start, end), dark)) in at_start.iter().zip(settled).zip(before).enumerate() {
            assert!(start.2 > 0.5, "lit before {lit_before}: mover {n} lit at the section's start");
            assert!(
                (start.0 - end.0).abs() < 0.5 && (start.1 - end.1).abs() < 0.5,
                "lit before {lit_before}: mover {n} at {start:?} on the first frame, settles at {end:?}"
            );
            if !lit_before {
                assert!(
                    dark.2 < 0.01 && (dark.0 - end.0).abs() < 0.5 && (dark.1 - end.1).abs() < 0.5,
                    "mover {n} dark before, pre-moved: {dark:?} against {end:?}"
                );
            }
        }
        assert!(
            at_start
                .iter()
                .zip(&aims[100])
                .any(|(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs() > 1.0)
                || !lit_before,
            "the two positions differ: {:?} {:?}",
            at_start,
            aims[100]
        );
    }
}

/// Every desk FX column animates its group (the recital pilots: on Wall
/// Bars breathe, build, chase, wall snake, wall sweep and pulse, on Tower
/// Lamps chase, held each lamp at one level, or dark with no level). An
/// effect plays over what the layers below show, so its steps' deltas
/// move the level and colour the look set; a column holds only what its
/// group can show (wall sweep moves beams: not on the wall bars). Every
/// entry of the wall bars' and tower lamps' FX columns, over a blue look
/// at half (a bump has room to lift it), moves its lamps' level, colour or
/// strobe within 8 s; a chase puts them at different levels at once.
#[test]
fn a_desk_fx_column_animates_its_group_over_its_level() {
    let room = room();
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let mut still = Vec::new();
    for group in ["Wall Bars", "Tower Lamps"] {
        let (fx, colour, level) = (
            column(&room, &format!("{group} FX")),
            column(&room, &format!("{group} colour")),
            column(&room, &format!("{group} level")),
        );
        let entries: Vec<String> = room
            .show
            .desk
            .columns
            .iter()
            .find(|c| c.id == fx)
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.content != playback::Content::Off)
            .map(|e| e.name.clone())
            .collect();
        assert!(
            !entries.iter().any(|e| e == "wall sweep" || e == "pan sweep" || e == "zoom pulse"),
            "{group} FX holds what it can't show: {entries:?}"
        );
        let chans: Vec<u32> = room.patch.groups().iter().find(|g| g.name == group).unwrap().chans.clone();
        for effect in &entries {
            let mut item = LightingItem::default();
            for (n, (column, entry)) in [(colour, "Blue"), (level, "Half"), (fx, effect.as_str())].into_iter().enumerate() {
                let lane = LaneId(u32::try_from(n + 1).unwrap());
                item.lanes.push(Lane {
                    column: Some(column),
                    ..Lane::new(lane, format!("lane {n}"))
                });
                let clip = Clip::new(ClipId(lane.0), lane, 0.0, 16.0, ClipContent::Press { entry: entry.into() });
                item.clips.insert(clip.id, clip);
            }
            let items = [item.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0)];
            let played = desk_items::played(
                &items,
                &room.show.desk,
                &playback::Live::default(),
                &room.show.palettes,
                &tempo,
                DESK,
            );
            let stage = Arc::new(Stage::from_project(&room.patch, &room.fixtures, &room.show));
            let mut lights = ItemLights::build(&PlayingItems {
                stage,
                lists: &show_cook::items::Lists::default(),
                items: &played,
                tempo: &tempo,
                rate: SampleRate::constant(48_000),
                hz: 40,
                hand: None,
            });
            // Every lamp's level, colour and strobe, every 0.2 s over 8 s.
            let samples: Vec<Vec<(f32, [u8; 3], f32)>> = (0..320_u64)
                .step_by(8)
                .map(|k| {
                    let frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0);
                    stage_picture::readings(&room.patch, &room.fixtures, |u| frame.universe(u))
                        .iter()
                        .filter(|r| chans.contains(&r.fixture.chan))
                        .map(|r| (r.fixture.intensity, r.fixture.colour, r.strobe.unwrap_or(0.0)))
                        .collect()
                })
                .collect();
            let first = &samples[0];
            let moved = samples.iter().any(|s| {
                s.iter().zip(first).any(|(a, b)| {
                    (a.0 - b.0).abs() > 0.03 || a.1.iter().zip(b.1).any(|(x, y)| x.abs_diff(y) > 20) || (a.2 - b.2).abs() > 0.03
                })
            });
            if !moved {
                still.push(format!("{group} {effect}"));
            }
            if effect == "chase" {
                let spread = |s: &Vec<(f32, [u8; 3], f32)>| {
                    s.iter().map(|l| l.0).fold(f32::MIN, f32::max) - s.iter().map(|l| l.0).fold(f32::MAX, f32::min)
                };
                assert!(
                    samples.iter().any(|s| spread(s) > 0.3),
                    "{group} chase: the lamps at different levels at once"
                );
            }
        }
    }
    assert!(still.is_empty(), "these FX entries left their lamps as they were: {still:?}");
}

/// A fade on one lane fades only what its column plays (DTLA's Cinematic
/// Intro: the Towers level's fade in faded the wall bars and movers whose
/// presses changed at the same moment, a second of black; at bar 17 the
/// wall bars dipped from 0.22 to 0.10 before rising). The towers' level
/// fades in over 2 beats while the wall bars' level changes at the same
/// instant with no fade (their colour too, Blue to Red): the wall bars
/// step cleanly, never below either level, and the towers rise through
/// the fade.
#[test]
fn a_fade_on_one_lane_fades_only_its_own_column() {
    let room = room();
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let (bars_colour, bars_level, lamps, towers) = (
        column(&room, "Wall Bars colour"),
        column(&room, "Wall Bars level"),
        column(&room, "Tower Lamps colour"),
        column(&room, "Towers level"),
    );
    for (from, to) in [("High", "Low"), ("Low", "High")] {
        let mut item = LightingItem::default();
        for (n, column) in [bars_colour, bars_level, lamps, towers].into_iter().enumerate() {
            item.lanes.push(Lane {
                column: Some(column),
                ..Lane::new(LaneId(u32::try_from(n + 1).unwrap()), format!("lane {n}"))
            });
        }
        let press = |id: u32, lane: u32, start: f64, length: f64, entry: &str| {
            Clip::new(ClipId(id), LaneId(lane), start, length, ClipContent::Press { entry: entry.into() })
        };
        // Beats 0-8 (0-4 s), then 8-16: the bars' level steps at beat 8;
        // the towers' level, Low before, fades to Full over beats 8-10.
        for clip in [
            press(1, 1, 0.0, 8.0, "Blue"),
            press(7, 1, 8.0, 8.0, "Red"),
            press(2, 2, 0.0, 8.0, from),
            press(3, 2, 8.0, 8.0, to),
            press(4, 3, 0.0, 16.0, "Red"),
            press(5, 4, 0.0, 8.0, "Low"),
            Clip {
                fade_in: 2.0,
                ..press(6, 4, 8.0, 8.0, "Full")
            },
        ] {
            item.clips.insert(clip.id, clip);
        }
        let items = [item.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0)];
        let played = desk_items::played(
            &items,
            &room.show.desk,
            &playback::Live::default(),
            &room.show.palettes,
            &tempo,
            DESK,
        );
        let stage = Arc::new(Stage::from_project(&room.patch, &room.fixtures, &room.show));
        let mut lights = ItemLights::build(&PlayingItems {
            stage,
            lists: &show_cook::items::Lists::default(),
            items: &played,
            tempo: &tempo,
            rate: SampleRate::constant(48_000),
            hz: 40,
            hand: None,
        });
        let (bars, tower_lamps) = (
            room.patch.groups().iter().find(|g| g.name == "Wall Bars").unwrap().chans.clone(),
            room.patch.groups().iter().find(|g| g.name == "Tower Lamps").unwrap().chans.clone(),
        );
        let levels: Vec<(f32, f32)> = (0..=280_u64)
            .map(|k| {
                let frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0);
                let read = stage_picture::readings(&room.patch, &room.fixtures, |u| frame.universe(u));
                let mean = |chans: &[u32]| {
                    let of: Vec<f32> = read
                        .iter()
                        .filter(|r| chans.contains(&r.fixture.chan))
                        .map(|r| r.fixture.intensity)
                        .collect();
                    of.iter().sum::<f32>() / of.len() as f32
                };
                (mean(&bars), mean(&tower_lamps))
            })
            .collect();
        let (before, after) = (levels[150].0, levels[240].0);
        let (low, high) = (before.min(after), before.max(after));
        assert!(high - low > 0.2, "{from} to {to}: the bars' two levels differ: {before} {after}");
        // From the step on (4 s, frame 160), the bars are at their new level.
        for (k, (bar, _)) in levels.iter().enumerate().skip(140) {
            assert!(
                *bar >= low - 0.02 && *bar <= high + 0.02,
                "{from} to {to}: at {:.3} s the bars at {bar}, outside {low}..{high}",
                k as f64 / 40.0
            );
            if k >= 161 {
                assert!(
                    (bar - after).abs() < 0.02,
                    "{from} to {to}: at {:.3} s the bars at {bar}, not stepped to {after}",
                    k as f64 / 40.0
                );
            }
        }
        // The towers rise through their fade, from Low to Full.
        let (t0, mid, t1) = (levels[155].1, levels[180].1, levels[240].1);
        assert!(t0 < mid && mid < t1, "{from} to {to}: the towers {t0} {mid} {t1} fade up");
    }
}

/// A white hit on the towers' hit column flashes the whole tower white,
/// its masters too (batch two: Open White Full turned the masters cyan,
/// #55a5ff at 0.23, Cool White Full pale blue, while the lamps flashed
/// white): a master's colour is solved against its own bar-wide red,
/// green and blue, not its lamps' warm whites as well, whose small trim
/// of RGB was all the master could show.
#[test]
fn a_white_hit_on_the_towers_leaves_the_masters_white() {
    let room = room();
    let (lamps, level, hits) = (
        column(&room, "Tower Lamps colour"),
        column(&room, "Towers level"),
        column(&room, "Towers hits"),
    );
    for hit in ["Open White Full", "Cool White Full"] {
        let items = [pressing(&[(lamps, "Red", 1.0), (level, "Half", 1.0), (hits, hit, 1.0)])];
        let read = shown(&room, &items);
        for reading in of_group(&room, &read, "Towers")
            .into_iter()
            .chain(of_group(&room, &read, "Tower Lamps"))
        {
            let f = &reading.fixture;
            assert!(
                f.intensity > 0.95 && f.colour.iter().all(|c| *c >= 200),
                "{hit}: {} at {:.2}, {:?}: not white at full",
                f.name,
                f.intensity,
                f.colour
            );
        }
        // Tower 1's bar-wide red, green and blue (channels 9-11): up, not a trim.
        let b = bytes(&room, &items);
        assert!(b[8..11].iter().all(|v| *v >= 150), "{hit}: the bar's RGB {:?}", &b[8..11]);
    }
}

/// A Deep colour reaches full output (the owner, on the recital pilots:
/// Deep Red at Full rendered at 62%, Deep Blue at Low at 0.226; agents
/// raised levels to make up for it). The profile's Deep colours are
/// written at full, their hue as it was: a level press sets the output.
#[test]
fn a_deep_colour_reaches_full_output() {
    let room = room();
    let (colour, level) = (column(&room, "Trees colour"), column(&room, "Trees level"));
    for deep in ["Deep Red", "Deep Blue", "Deep Green", "Deep Amber", "Deep"] {
        for (press, want) in [("Full", 1.0_f32), ("Low", 0.3)] {
            let read = shown(&room, &[pressing(&[(colour, deep, 1.0), (level, press, 1.0)])]);
            for par in of_group(&room, &read, "Trees") {
                let f = &par.fixture;
                assert!(
                    (f.intensity - want).abs() < 0.02,
                    "{deep} at {press}: {} gives out {:.3}, not {want}",
                    f.name,
                    f.intensity
                );
            }
        }
    }
}

/// Room 138's audience (the owner: "on the same floor standing or sitting
/// in front of the main vocalist all the way to the back wall"): its focus
/// points from just downstage of the singer to the back wall, at a
/// standing head's height (the movers stand upright at 1.64 m with 180°
/// of tilt: they reach the horizon and no lower), and every mover on its
/// tower reaches each within its 540° pan and 180° tilt.
#[test]
fn every_mover_reaches_the_audience_from_front_to_back() {
    let venue: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(lighting_data::root().join("data/venues/room138-cbu/palettes.json")).unwrap())
            .unwrap();
    let point = |name: &str| {
        let found = venue["focus"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap_or_else(|| panic!("no {name}"));
        let t = &found["target"];
        patch::Vec3 {
            x: t["x"].as_f64().unwrap(),
            y: t["y"].as_f64().unwrap(),
            z: t["z"].as_f64().unwrap(),
        }
    };
    let (front, middle, back) = (point("Audience Front"), point("Audience Middle"), point("Audience Back"));
    // Downstage of the singer (y -0.75) with room for the mic, to near the
    // house back wall (y -8.29), in that order, at a head's height.
    assert!(
        front.y < -1.5 && front.y > -2.5 && back.y < -7.5 && back.y > -8.29,
        "{front:?} {back:?}"
    );
    assert!(front.y > middle.y && middle.y > back.y);
    for p in [front, middle, back] {
        assert!((1.5..=1.8).contains(&p.z), "a head's height: {p:?}");
    }
    let room = room();
    let movers = &room.patch.groups().iter().find(|g| g.name == "Movers").unwrap().chans;
    let range = light_patch::focus::PanTiltRange {
        pan_deg: 540.0,
        tilt_deg: 180.0,
    };
    for chan in movers {
        let place = room.patch.get(*chan).unwrap().placement.clone().unwrap();
        for (name, p) in [("Front", front), ("Middle", middle), ("Back", back)] {
            let (angles, reach) = light_patch::focus::pan_tilt_deg_to_point_within(place.position, place.orientation, p, range);
            assert_eq!(
                reach,
                light_patch::focus::Reach::Ok,
                "mover {chan} can't reach Audience {name}: {angles:?}"
            );
        }
    }
}

/// The towers' level over `beats` at 120 bpm, 20 frames a beat: `clips` on
/// lane 1 (the wall bars' colour), 2 (the towers' colour) and 3 (their
/// level).
fn tower_levels(room: &project::ProjectState, clips: &[Clip], beats: u64) -> Vec<f32> {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let lamps = &room.patch.groups().iter().find(|g| g.name == "Tower Lamps").unwrap().chans;
    let mut item = LightingItem::default();
    for (n, name) in ["Wall Bars colour", "Tower Lamps colour", "Towers level"].into_iter().enumerate() {
        item.lanes.push(Lane {
            column: Some(column(room, name)),
            ..Lane::new(LaneId(u32::try_from(n + 1).unwrap()), format!("lane {n}"))
        });
    }
    item.clips.extend(clips.iter().cloned().map(|clip| (clip.id, clip)));
    let items = [item.item(item::ItemId(1), track::TrackId(1), 0.0, 8.0)];
    let played = desk_items::played(
        &items,
        &room.show.desk,
        &playback::Live::default(),
        &room.show.palettes,
        &tempo,
        DESK,
    );
    let mut lights = ItemLights::build(&PlayingItems {
        stage: Arc::new(Stage::from_project(&room.patch, &room.fixtures, &room.show)),
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    (0..beats * 20)
        .map(|k| {
            let frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0);
            let read = stage_picture::readings(&room.patch, &room.fixtures, |u| frame.universe(u));
            let of = read.iter().filter(|r| lamps.contains(&r.fixture.chan)).map(|r| r.fixture.intensity);
            of.sum::<f32>() / lamps.len() as f32
        })
        .collect()
}

/// A press of `entry` on `lane` from `start` for `length` beats, coming in
/// over `fade_in`.
fn faded(id: u32, lane: u32, start: f64, length: f64, entry: &str, fade_in: f64) -> Clip {
    Clip {
        fade_in,
        ..Clip::new(ClipId(id), LaneId(lane), start, length, ClipContent::Press { entry: entry.into() })
    }
}

fn assert_alike(beside: &[f32], alone: &[f32]) {
    for (k, (alone, beside)) in alone.iter().zip(beside).enumerate() {
        assert!((alone - beside).abs() < 0.03, "frame {k}: {beside}, alone {alone}");
    }
}

/// The towers come up over 8 beats; at beat 3 the wall bars change on their
/// own lane, and at beat 5 again: the towers go on as if nothing had. The
/// same where the change tracks.
#[test]
fn a_slow_fade_goes_on_while_another_lane_changes() {
    let room = room();
    let towers = [faded(1, 2, 0.0, 16.0, "Red", 0.0), faded(2, 3, 0.0, 16.0, "Full", 8.0)];
    let alone = tower_levels(&room, &towers, 10);
    assert!(
        alone[70] < alone[190] * 0.7,
        "still coming up at beat 3.5: {} of {}",
        alone[70],
        alone[190]
    );
    for tracks in [false, true] {
        let mut clips = towers.to_vec();
        clips.push(Clip {
            tracks,
            ..faded(3, 1, 3.0, 2.0, "Blue", 0.0)
        });
        clips.push(faded(4, 1, 5.0, 11.0, "Red", 0.0));
        assert_alike(&tower_levels(&room, &clips, 10), &alone);
    }
}

/// The towers go out over the 8 beats the wall bars take to change; the
/// towers' colour is pressed again at every half beat of it, and they go out
/// as if it hadn't been.
#[test]
fn what_is_going_out_goes_on_going_out_while_another_lane_changes() {
    let room = room();
    let level = [faded(1, 3, 0.0, 8.0, "Full", 0.0), faded(2, 1, 8.0, 12.0, "Blue", 8.0)];
    let with = |colours: Vec<Clip>| tower_levels(&room, &level.iter().cloned().chain(colours).collect::<Vec<_>>(), 18);
    let alone = with(vec![faded(3, 2, 0.0, 20.0, "Red", 0.0)]);
    assert!(
        alone[240] < alone[150] * 0.8 && alone[240] > alone[150] * 0.2,
        "half out at beat 12: {} of {}",
        alone[240],
        alone[150]
    );
    let mut again = vec![faded(3, 2, 0.0, 8.5, "Red", 0.0)];
    again.extend((0..15_u32).map(|n| faded(4 + n, 2, 8.5 + 0.5 * f64::from(n), 0.5, "Red", 0.0)));
    again.push(faded(30, 2, 16.0, 4.0, "Red", 0.0));
    assert_alike(&with(again), &alone);
}

/// A clip that fades in where another that faded in ends starts from what
/// that one had come to, not from its own start.
#[test]
fn a_fade_after_a_fade_starts_from_where_the_first_arrived() {
    let room = room();
    let clips = [
        faded(1, 2, 0.0, 16.0, "Red", 0.0),
        faded(2, 3, 0.0, 8.0, "Full", 4.0),
        faded(3, 3, 8.0, 8.0, "Full", 4.0),
    ];
    let levels = tower_levels(&room, &clips, 14);
    let full = levels[150];
    assert!(full > 0.1);
    assert!(
        levels[100..].iter().all(|level| (level - full).abs() < 0.03),
        "{:?}",
        &levels[150..200]
    );
}

/// Two clips a hundredth of a beat apart, less than a frame: the second
/// fades in from the dark between them, not from the show's first clip.
#[test]
fn a_gap_shorter_than_a_frame_is_still_what_the_next_fades_from() {
    let room = room();
    let clips = [
        faded(1, 3, 0.0, 3.99, "Full", 0.0),
        faded(2, 3, 4.0, 12.0, "Full", 4.0),
        faded(3, 2, 0.0, 16.0, "Red", 0.0),
    ];
    let levels = tower_levels(&room, &clips, 10);
    assert!(levels[90] < levels[190] * 0.3, "beat 4.5: {} of {}", levels[90], levels[190]);
}
