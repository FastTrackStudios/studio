use palette::{Colour, Fx, Intensity, Palette, PaletteRef, Palettes as Book, Target};
use playback::{ColumnId, Entry, EntryId, Exclusive, Mode, Owner, Param, PlaybackAction};

use super::*;

fn entry(id: u32, name: &str, content: Content) -> Entry {
    Entry { id: EntryId(id), name: name.into(), content, mode: Mode::Latch, releases_all: false }
}

fn palette(kind: PaletteKind, name: &str) -> Content {
    Content::Palette { palette: PaletteRef { kind, name: name.into() } }
}

/// The show's palettes: Red, a half level, a chase.
fn book() -> Book {
    Book {
        palettes: vec![
            Palette::new("Red", Body::Colour(Colour::rgb(1.0, 0.0, 0.0))),
            Palette::new("Half", Body::Intensity(Intensity { level: 0.5 })),
            Palette::new("Chase", Body::Fx(Fx { effect: "chase".into(), bars: Some(2.0), ..Fx::default() })),
        ],
        ..Book::default()
    }
}

const COLOUR: ColumnId = ColumnId(1);
const LEVEL: ColumnId = ColumnId(2);
const FX: ColumnId = ColumnId(3);
const HITS: ColumnId = ColumnId(4);
const AUTO: ColumnId = ColumnId(5);

/// Front colour (Red, OFF), front level (Half, OFF), front FX (Chase,
/// OFF), a hit (a flash of Red), the automation's button.
fn desk() -> Desk {
    let front = || Some(Target::Group("Front".into()));
    let mut desk = Desk::default();
    let columns = [
        Column { entries: vec![entry(1, "Red", palette(PaletteKind::Colour, "Red")), entry(2, "OFF", Content::Off)], ..Column::new(COLOUR, "Front colour", front(), Family::Colour) },
        Column { entries: vec![entry(1, "Half", palette(PaletteKind::Intensity, "Half")), entry(2, "OFF", Content::Off)], ..Column::new(LEVEL, "Front level", front(), Family::Intensity) },
        Column { entries: vec![entry(1, "Chase", palette(PaletteKind::Fx, "Chase")), entry(2, "OFF", Content::Off)], ..Column::new(FX, "Front FX", front(), Family::Fx) },
        Column {
            exclusive: Exclusive::Any,
            tier: Tier::Hit,
            entries: vec![Entry { mode: Mode::Flash, ..entry(1, "Stab", palette(PaletteKind::Colour, "Red")) }],
            ..Column::new(HITS, "Hits", front(), Family::Hit)
        },
        Column { entries: vec![entry(1, "AUTO", Content::Nothing)], ..Column::new(AUTO, "Auto", None, Family::Auto) },
    ];
    for (index, column) in columns.into_iter().enumerate() {
        desk = desk.apply(&playback::DeskAction::AddColumn { column, index }).unwrap();
    }
    desk
}

fn pressed(presses: &[PlaybackAction]) -> Live {
    let by = Owner::Hand { by: "JT".into() };
    presses.iter().fold(Live::default(), |live, press| live.apply(&desk(), press, &by).unwrap())
}

fn select(column: ColumnId, entry: u32) -> PlaybackAction {
    PlaybackAction::SelectEntry { column, entry: EntryId(entry) }
}

#[test]
fn a_lane_a_column_and_nothing_played_until_something_is_selected() {
    let lights = lights(&desk(), &Live::default(), &book());
    assert_eq!(lights.lanes.iter().map(|l| (l.id.0, l.target.clone())).collect::<Vec<_>>(), vec![
        (1, Some(Target::Group("Front".into()))),
        (2, Some(Target::Group("Front".into()))),
        (3, Some(Target::Group("Front".into()))),
        (4, Some(Target::Group("Front".into()))),
        (5, None),
    ]);
    assert!(lights.clips.is_empty(), "nothing selected: the timeline shows through");
    assert_eq!(item(&desk(), &Live::default(), &book(), (item::ItemId(9), track::TrackId(9))), None);
}

#[test]
fn each_live_entry_is_a_clip_on_its_column_at_its_tier() {
    let live = pressed(&[select(COLOUR, 1), select(LEVEL, 1), select(FX, 1), PlaybackAction::FlashEntry { column: HITS, entry: EntryId(1), down: true }, select(AUTO, 1)]);
    let lights = lights(&desk(), &live, &book());
    let on = |lane: u32| lights.clips.values().find(|c| c.lane == LaneId(lane)).cloned();
    let colour = on(1).expect("the colour");
    assert!(matches!(&colour.content, ClipContent::Preset { palettes, .. } if palettes.colour.as_deref() == Some("Red") && palettes.level.is_none()), "{colour:?}");
    assert_eq!((colour.priority, colour.start, colour.length), (LOOK_PRIORITY, 0.0, FOREVER_BEATS));
    assert!(!colour.stacks(), "never in the timeline's cue stack");
    let level = on(2).expect("the level");
    assert!(matches!(&level.content, ClipContent::Preset { palettes, .. } if palettes.level == Some(0.5)), "an intensity palette as its level");
    assert!(matches!(&on(3).expect("the FX").content, ClipContent::Effect { effect, bars: Some(bars), .. } if effect == "chase" && *bars == 2.0));
    assert_eq!(on(4).expect("the held flash").priority, HIT_PRIORITY, "a hit over everything");
    assert!(on(5).is_none(), "the automation's button plays nothing");
    let up = pressed(&[select(COLOUR, 1), PlaybackAction::FlashEntry { column: HITS, entry: EntryId(1), down: true }, PlaybackAction::FlashEntry { column: HITS, entry: EntryId(1), down: false }]);
    assert!(lights_on(&up, 4).is_none(), "let go: the look again");
}

fn lights_on(live: &Live, lane: u32) -> Option<Clip> {
    lights(&desk(), live, &book()).clips.values().find(|c| c.lane == LaneId(lane)).cloned()
}

#[test]
fn an_off_is_dark_or_nothing_by_its_column() {
    let live = pressed(&[select(COLOUR, 2), select(LEVEL, 2), select(FX, 2)]);
    assert!(matches!(lights_on(&live, 1).map(|c| c.content), Some(ClipContent::Preset { palettes, .. }) if palettes.level == Some(0.0)), "a colour OFF: dark");
    assert!(matches!(lights_on(&live, 2).map(|c| c.content), Some(ClipContent::Preset { palettes, .. }) if palettes.level == Some(0.0)), "a level OFF: dark");
    assert!(lights_on(&live, 3).is_none(), "an FX OFF: no effect, the timeline's shows");
}

#[test]
fn a_columns_parameters_are_its_clips() {
    let live = pressed(&[select(FX, 1), PlaybackAction::SetColumnParam { column: FX, param: Param::Level, value: 0.25 }, PlaybackAction::SetColumnParam { column: FX, param: Param::Rate, value: 2.0 }, PlaybackAction::SetColumnParam { column: FX, param: Param::Phase, value: 90.0 }]);
    let fx = lights_on(&live, 3).expect("the FX");
    assert_eq!((fx.intensity, fx.speed, fx.phase), (0.25, 2.0, 0.25));
}

#[test]
fn a_palette_the_show_doesnt_have_plays_nothing() {
    let mut desk = desk();
    desk = desk.apply(&playback::DeskAction::AddDeskEntry { column: LEVEL, entry: entry(3, "Gone", palette(PaletteKind::Intensity, "Gone")), index: 9 }).unwrap();
    let live = Live::default().apply(&desk, &select(LEVEL, 3), &Owner::Timeline).unwrap();
    assert!(lights(&desk, &live, &book()).clips.is_empty());
}

/// The timeline's item: a lane playing the front colour, a press of Red
/// from beat 4 for 8 beats; a lane of its own with a look.
fn timeline() -> LightingItem {
    let mut press = Clip::new(ClipId(1), LaneId(1), 4.0, 8.0, ClipContent::Press { entry: "Red".into() });
    press.fade_in = 1.0;
    let look = Clip::new(ClipId(2), LaneId(2), 0.0, 16.0, ClipContent::Look { look: "Warm".into() });
    LightingItem {
        lanes: vec![Lane { column: Some(COLOUR), ..Lane::new(LaneId(1), "Front colour") }, Lane::new(LaneId(2), "Looks")],
        clips: [(press.id, press), (look.id, look)].into_iter().collect(),
    }
}

#[test]
fn a_press_is_the_clip_a_hand_selecting_its_entry_makes_over_the_press_time() {
    let resolved = resolve(&timeline(), &desk(), &Live::default(), &book());
    let press = resolved.clip(ClipId(1)).expect("the press");
    let by_hand = lights_on(&pressed(&[select(COLOUR, 1)]), 1).expect("the hand's");
    assert_eq!(press.content, by_hand.content, "the same content");
    assert_eq!((press.priority, press.blend, &press.target), (by_hand.priority, by_hand.blend, &Some(Target::Group("Front".into()))), "the column's target and tier");
    assert_eq!((press.start, press.length, press.fade_in), (4.0, 8.0, 1.0), "over its own time");
    assert_eq!(resolved.clip(ClipId(2)), timeline().clip(ClipId(2)), "the rest as it is");
}

#[test]
fn a_column_a_hand_holds_is_the_hands_until_it_lets_go() {
    let held = pressed(&[select(COLOUR, 2)]);
    assert!(!timelines(&held, COLOUR));
    assert!(resolve(&timeline(), &desk(), &held, &book()).clip(ClipId(1)).is_none(), "the press waits");
    let let_go = held.apply(&desk(), &PlaybackAction::ReleaseColumn { column: COLOUR }, &Owner::Hand { by: "JT".into() }).unwrap();
    assert!(timelines(&let_go, COLOUR), "let go: the timeline's again");
    assert!(resolve(&timeline(), &desk(), &let_go, &book()).clip(ClipId(1)).is_some());
    assert!(timelines(&held, LEVEL), "another column stays the timeline's");
}

#[test]
fn a_press_of_nothing_the_desk_has_plays_nothing_and_is_unreachable() {
    let mut item = timeline();
    item.clips.get_mut(&ClipId(1)).unwrap().content = ClipContent::Press { entry: "Gone".into() };
    assert!(resolve(&item, &desk(), &Live::default(), &book()).clip(ClipId(1)).is_none());
    assert_eq!(unreachable(&item, &desk()), vec![ClipId(1), ClipId(2)], "the unknown press and the look");
    assert_eq!(unreachable(&timeline(), &desk()), vec![ClipId(2)], "a press the desk has is reachable");
    item.lanes[0].column = None;
    item.clips.get_mut(&ClipId(1)).unwrap().content = ClipContent::Press { entry: "Red".into() };
    assert_eq!(unreachable(&item, &desk()), vec![ClipId(1), ClipId(2)], "a press on a lane of no column");
}

#[test]
fn an_item_that_presses_round_trips_its_column_and_presses() {
    let item = timeline();
    assert_eq!(LightingItem::from_data(&item.to_data()), Some(item.clone()));
    let engine = item.item(item::ItemId(3), track::TrackId(1), 0.0, 8.0);
    let resolved = LightingItem::from_data(&resolve_item(&engine, &desk(), &Live::default(), &book()).data).expect("still a lighting item");
    assert!(!presses(&resolved), "every press resolved");
}
