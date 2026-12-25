use palette::{Colour, Fx, Intensity, Palette, PaletteRef, Palettes as Book, Target};
use playback::{ColumnId, Entry, EntryId, Exclusive, Mode, Owner, Param, PlaybackAction};

use super::*;

fn entry(id: u32, name: &str, content: Content) -> Entry {
    Entry {
        id: EntryId(id),
        name: name.into(),
        content,
        mode: Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    }
}

fn palette(kind: PaletteKind, name: &str) -> Content {
    Content::Palette {
        palette: PaletteRef { kind, name: name.into() },
    }
}

/// The show's palettes: Red, a half level, a chase.
fn book() -> Book {
    Book {
        palettes: vec![
            Palette::new("Red", Body::Colour(Colour::rgb(1.0, 0.0, 0.0))),
            Palette::new("Half", Body::Intensity(Intensity { level: 0.5 })),
            Palette::new(
                "Chase",
                Body::Fx(Fx {
                    effect: "chase".into(),
                    bars: Some(2.0),
                    ..Fx::default()
                }),
            ),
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
        Column {
            entries: vec![entry(1, "Red", palette(PaletteKind::Colour, "Red")), entry(2, "OFF", Content::Off)],
            ..Column::new(COLOUR, "Front colour", front(), Family::Colour)
        },
        Column {
            entries: vec![
                entry(1, "Half", palette(PaletteKind::Intensity, "Half")),
                entry(2, "OFF", Content::Off),
            ],
            ..Column::new(LEVEL, "Front level", front(), Family::Intensity)
        },
        Column {
            entries: vec![entry(1, "Chase", palette(PaletteKind::Fx, "Chase")), entry(2, "OFF", Content::Off)],
            ..Column::new(FX, "Front FX", front(), Family::Fx)
        },
        Column {
            exclusive: Exclusive::Any,
            tier: Tier::Hit,
            entries: vec![Entry {
                mode: Mode::Flash,
                ..entry(1, "Stab", palette(PaletteKind::Colour, "Red"))
            }],
            ..Column::new(HITS, "Hits", front(), Family::Hit)
        },
        Column {
            entries: vec![entry(1, "AUTO", Content::Nothing)],
            ..Column::new(AUTO, "Auto", None, Family::Auto)
        },
    ];
    for (index, column) in columns.into_iter().enumerate() {
        desk = desk.apply(&playback::DeskAction::AddColumn { column, index }).unwrap();
    }
    desk
}

fn pressed(presses: &[PlaybackAction]) -> Live {
    let by = Owner::Hand { by: "JT".into() };
    presses
        .iter()
        .fold(Live::default(), |live, press| live.apply(&desk(), press, &by, 0.0).unwrap())
}

fn select(column: ColumnId, entry: u32) -> PlaybackAction {
    PlaybackAction::SelectEntry {
        column,
        entry: EntryId(entry),
    }
}

#[test]
fn a_lane_a_column_and_nothing_played_until_something_is_selected() {
    let lights = lights(&desk(), &Live::default(), &book(), &Holds::new(), &tempo());
    assert_eq!(
        lights.lanes.iter().map(|l| (l.id.0, l.target.clone())).collect::<Vec<_>>(),
        vec![
            (1, Some(Target::Group("Front".into()))),
            (2, Some(Target::Group("Front".into()))),
            (3, Some(Target::Group("Front".into()))),
            (4, Some(Target::Group("Front".into()))),
            (5, None),
        ]
    );
    assert!(lights.clips.is_empty(), "nothing selected: the timeline shows through");
    assert_eq!(
        item(
            &desk(),
            &Live::default(),
            &book(),
            &Holds::new(),
            &tempo(),
            (item::ItemId(9), track::TrackId(9))
        ),
        None
    );
}

#[test]
fn each_live_entry_is_a_clip_on_its_column_at_its_tier() {
    let live = pressed(&[
        select(COLOUR, 1),
        select(LEVEL, 1),
        select(FX, 1),
        PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down: true,
        },
        select(AUTO, 1),
    ]);
    let lights = lights(&desk(), &live, &book(), &Holds::new(), &tempo());
    let on = |lane: u32| lights.clips.values().find(|c| c.lane == LaneId(lane)).cloned();
    let colour = on(1).expect("the colour");
    assert!(
        matches!(&colour.content, ClipContent::Preset { palettes, .. } if palettes.colour.as_deref() == Some("Red") && palettes.level.is_none()),
        "{colour:?}"
    );
    assert_eq!((colour.priority, colour.start, colour.length), (LOOK_PRIORITY, 0.0, FOREVER_BEATS));
    assert!(!colour.stacks(), "never in the timeline's cue stack");
    let level = on(2).expect("the level");
    assert!(
        matches!(&level.content, ClipContent::Preset { palettes, .. } if palettes.level == Some(0.5)),
        "an intensity palette as its level"
    );
    assert!(
        matches!(&on(3).expect("the FX").content, ClipContent::Effect { effect, bars: Some(bars), .. } if effect == "chase" && *bars == 2.0)
    );
    assert_eq!(on(4).expect("the held flash").priority, HIT_PRIORITY, "a hit over everything");
    assert!(on(5).is_none(), "the automation's button plays nothing");
    let up = pressed(&[
        select(COLOUR, 1),
        PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down: true,
        },
        PlaybackAction::FlashEntry {
            column: HITS,
            entry: EntryId(1),
            down: false,
        },
    ]);
    assert!(lights_on(&up, 4).is_none(), "let go: the look again");
}

fn lights_on(live: &Live, lane: u32) -> Option<Clip> {
    lights(&desk(), live, &book(), &Holds::new(), &tempo())
        .clips
        .values()
        .find(|c| c.lane == LaneId(lane))
        .cloned()
}

#[test]
fn an_off_is_dark_or_nothing_by_its_column() {
    let live = pressed(&[select(COLOUR, 2), select(LEVEL, 2), select(FX, 2)]);
    assert!(
        matches!(lights_on(&live, 1).map(|c| c.content), Some(ClipContent::Preset { palettes, .. }) if palettes.level == Some(0.0)),
        "a colour OFF: dark"
    );
    assert!(
        matches!(lights_on(&live, 2).map(|c| c.content), Some(ClipContent::Preset { palettes, .. }) if palettes.level == Some(0.0)),
        "a level OFF: dark"
    );
    assert!(lights_on(&live, 3).is_none(), "an FX OFF: no effect, the timeline's shows");
}

#[test]
fn a_columns_parameters_are_its_clips() {
    let live = pressed(&[
        select(FX, 1),
        PlaybackAction::SetColumnParam {
            column: FX,
            param: Param::Level,
            value: 0.25,
        },
        PlaybackAction::SetColumnParam {
            column: FX,
            param: Param::Rate,
            value: 2.0,
        },
        PlaybackAction::SetColumnParam {
            column: FX,
            param: Param::Phase,
            value: 90.0,
        },
    ]);
    let fx = lights_on(&live, 3).expect("the FX");
    assert_eq!((fx.intensity, fx.speed, fx.phase), (0.25, 2.0, 0.25));
}

#[test]
fn a_palette_the_show_doesnt_have_plays_nothing() {
    let mut desk = desk();
    desk = desk
        .apply(&playback::DeskAction::AddDeskEntry {
            column: LEVEL,
            entry: entry(3, "Gone", palette(PaletteKind::Intensity, "Gone")),
            index: 9,
        })
        .unwrap();
    let live = Live::default().apply(&desk, &select(LEVEL, 3), &Owner::Timeline, 0.0).unwrap();
    assert!(lights(&desk, &live, &book(), &Holds::new(), &tempo()).clips.is_empty());
}

/// The timeline's item: a lane playing the front colour, a press of Red
/// from beat 4 for 8 beats; a lane of its own with a look.
fn timeline() -> LightingItem {
    let mut press = Clip::new(ClipId(1), LaneId(1), 4.0, 8.0, ClipContent::Press { entry: "Red".into() });
    press.fade_in = 1.0;
    let look = Clip::new(ClipId(2), LaneId(2), 0.0, 16.0, ClipContent::Look { look: "Warm".into() });
    LightingItem {
        lanes: vec![
            Lane {
                column: Some(COLOUR),
                ..Lane::new(LaneId(1), "Front colour")
            },
            Lane::new(LaneId(2), "Looks"),
        ],
        clips: [(press.id, press), (look.id, look)].into_iter().collect(),
    }
}

#[test]
fn a_press_is_the_clip_a_hand_selecting_its_entry_makes_over_the_press_time() {
    let resolved = resolve(&timeline(), &desk(), &book(), &|_| None);
    let press = resolved.clip(ClipId(1)).expect("the press");
    let by_hand = lights_on(&pressed(&[select(COLOUR, 1)]), 1).expect("the hand's");
    assert_eq!(press.content, by_hand.content, "the same content");
    assert_eq!(
        (press.blend, &press.target),
        (by_hand.blend, &Some(Target::Group("Front".into()))),
        "on the column's target"
    );
    assert_eq!(
        press.priority,
        lighting_item::NORMAL_PRIORITY,
        "the timeline's priority: it stacks as the timeline's looks do"
    );
    assert!(
        press.stacks() && !by_hand.stacks(),
        "in its item's cue stack; the hand's over the timeline"
    );
    assert_eq!((press.start, press.length, press.fade_in), (4.0, 8.0, 1.0), "over its own time");
    assert_eq!(resolved.clip(ClipId(2)), timeline().clip(ClipId(2)), "the rest as it is");
}

/// 120 BPM in 4/4: a beat is half a second, a bar two.
fn tempo() -> tempo_map::TempoMap {
    tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON)
}

fn hand_at(at: f64, presses: &[PlaybackAction]) -> Live {
    let by = Owner::Hand { by: "JT".into() };
    presses
        .iter()
        .fold(Live::default(), |live, press| live.apply(&desk(), press, &by, at).unwrap())
}

#[test]
fn a_hands_select_holds_until_the_columns_next_clip() {
    let starts = [(COLOUR, vec![2.0, 10.0, 30.0])].into_iter().collect();
    let held = holds(&hand_at(5.0, &[select(COLOUR, 2)]), &starts, &tempo());
    assert_eq!(
        held.get(&COLOUR),
        Some(&Hold {
            since: 5.0,
            until: 10.0,
            fade: 0.0,
            cut: 5.0
        }),
        "from the press to the next clip, not the one playing"
    );
}

#[test]
fn with_no_next_clip_a_hold_lasts_sixteen_bars_and_a_lock_or_a_column_nobody_presses_until_released() {
    let starts = [(COLOUR, vec![2.0])].into_iter().collect();
    let held = holds(&hand_at(4.0, &[select(COLOUR, 2)]), &starts, &tempo());
    assert_eq!(
        held[&COLOUR],
        Hold {
            since: 4.0,
            until: 36.0,
            fade: 0.0,
            cut: 4.0
        },
        "16 bars of 2 s"
    );
    let locked = holds(
        &hand_at(4.0, &[select(COLOUR, 2), PlaybackAction::LockColumn { column: COLOUR, on: true }]),
        &starts,
        &tempo(),
    );
    assert_eq!(locked[&COLOUR].until, f64::INFINITY, "locked: until released");
    let unpressed = holds(&hand_at(4.0, &[select(LEVEL, 1)]), &starts, &tempo());
    assert_eq!(
        unpressed[&LEVEL].until,
        f64::INFINITY,
        "no lane plays it: nothing to give it back to"
    );
    let timeline = Live::default().apply(&desk(), &select(COLOUR, 1), &Owner::Timeline, 4.0).unwrap();
    assert!(holds(&timeline, &starts, &tempo()).is_empty(), "the timeline holds nothing");
    let let_go = hand_at(4.0, &[select(COLOUR, 2), PlaybackAction::ReleaseColumn { column: COLOUR }]);
    assert!(holds(&let_go, &starts, &tempo()).is_empty(), "released: the timeline's at once");
}

#[test]
fn a_hold_plays_the_hands_clip_inside_it_and_cuts_the_timelines_presses_out_of_it() {
    // The press runs beats 4 to 12; the hand holds beats 6 to 9.
    let resolved = resolve(&timeline(), &desk(), &book(), &|column| (column == COLOUR).then_some((6.0, 9.0)));
    let pieces: Vec<(f64, f64, f64, f64)> = resolved
        .clips_on(LaneId(1))
        .map(|c| (c.start, c.length, c.offset, c.fade_in))
        .collect();
    assert_eq!(
        pieces,
        vec![(4.0, 2.0, 0.0, 1.0), (9.0, 3.0, 5.0, 0.0)],
        "before the hold with its fade, after it where its content was"
    );
    assert_eq!(
        resolve(&timeline(), &desk(), &book(), &|_| Some((0.0, 20.0)))
            .clips_on(LaneId(1))
            .count(),
        0,
        "covered whole: gone"
    );
    let held = [(
        COLOUR,
        Hold {
            since: 3.0,
            until: 4.5,
            fade: 0.0,
            cut: 3.0,
        },
    )]
    .into_iter()
    .collect();
    let desk_clip = lights(&desk(), &hand_at(3.0, &[select(COLOUR, 2)]), &book(), &held, &tempo())
        .clips
        .into_values()
        .next()
        .expect("the hand's");
    assert_eq!(
        (desk_clip.start, desk_clip.length),
        (6.0, 3.0),
        "the hand's clip over its hold, in beats"
    );
}

#[test]
fn a_press_of_nothing_the_desk_has_plays_nothing_and_is_unreachable() {
    let mut item = timeline();
    item.clips.get_mut(&ClipId(1)).unwrap().content = ClipContent::Press { entry: "Gone".into() };
    assert!(resolve(&item, &desk(), &book(), &|_| None).clip(ClipId(1)).is_none());
    assert_eq!(
        unreachable(&item, &desk()),
        vec![ClipId(1), ClipId(2)],
        "the unknown press and the look"
    );
    assert_eq!(
        unreachable(&timeline(), &desk()),
        vec![ClipId(2)],
        "a press the desk has is reachable"
    );
    item.lanes[0].column = None;
    item.clips.get_mut(&ClipId(1)).unwrap().content = ClipContent::Press { entry: "Red".into() };
    assert_eq!(
        unreachable(&item, &desk()),
        vec![ClipId(1), ClipId(2)],
        "a press on a lane of no column"
    );
}

#[test]
fn an_item_that_presses_round_trips_its_column_and_presses() {
    let item = timeline();
    assert_eq!(LightingItem::from_data(&item.to_data()), Some(item.clone()));
    let engine = item.item(item::ItemId(3), track::TrackId(1), 0.0, 8.0);
    let resolved =
        LightingItem::from_data(&resolve_item(&engine, &desk(), &book(), &Holds::new(), &tempo()).data).expect("still a lighting item");
    assert!(!presses(&resolved), "every press resolved");
}

#[test]
fn a_hold_that_has_ended_is_dropped_from_the_desk() {
    let timeline = timeline().item(item::ItemId(3), track::TrackId(1), 0.0, 60.0);
    // The press starts at beat 4 (2 s at 120): a hand at 0.5 s holds until then.
    let live = hand_at(0.5, &[select(COLOUR, 2)]);
    assert_eq!(
        expire(&live, std::slice::from_ref(&timeline), &tempo(), 1.0),
        live,
        "still held at 1 s"
    );
    let after = expire(&live, std::slice::from_ref(&timeline), &tempo(), 2.5);
    assert!(!after.columns.contains_key(&COLOUR), "at 2.5 s the clip took it back: {after:?}");
    let locked = hand_at(0.5, &[select(COLOUR, 2), PlaybackAction::LockColumn { column: COLOUR, on: true }]);
    assert_eq!(
        expire(&locked, std::slice::from_ref(&timeline), &tempo(), 99.0),
        locked,
        "a lock never ends by itself"
    );
}

#[test]
fn an_effects_column_takes_the_masters_and_a_select_fades_in() {
    use playback::{Masters, Owner, PlaybackAction};
    let desk = desk();
    let fx = desk.columns.iter().find(|c| c.family == playback::Family::Fx);
    let Some(fx) = fx else { return };
    let Some(entry) = fx.entries.first() else { return };
    let by = Owner::Hand { by: "someone".into() };
    let mut live = Live::default()
        .apply(
            &desk,
            &PlaybackAction::SelectEntry {
                column: fx.id,
                entry: entry.id,
            },
            &by,
            0.0,
        )
        .unwrap();
    live = live
        .apply(
            &desk,
            &PlaybackAction::SetColumnParam {
                column: fx.id,
                param: playback::Param::Fade,
                value: 1.0,
            },
            &by,
            0.0,
        )
        .unwrap();
    live.masters = Masters {
        intensity: 1.0,
        fx_size: 0.5,
        fx_speed: 2.0,
    };
    let tempo = tempo();
    let holds = holds(&live, &BTreeMap::new(), &tempo);
    let lit = lights(&desk, &live, &book(), &holds, &tempo);
    let clip = lit.clips.values().find(|c| c.lane == LaneId(fx.id.0)).expect("the effect plays");
    assert_eq!((clip.intensity, clip.speed), (0.5, 2.0), "size and speed mastered");
    assert!(clip.fade_in > 0.0, "fades in");
}

/// The Console's Song cues over a song that presses the front colour at
/// 2 s and 10 s: a busk's look holds the front colour and its hit column.
/// All: the song's next press takes the colour back (the override rule).
/// Hits: the colour is the busk's until handed back; the hit column isn't
/// locked, so the song's hits flash. Off: both locked. Handed back (a
/// release): the song's at once.
#[test]
fn song_cues_say_whether_the_songs_next_press_takes_back_what_the_busk_holds() {
    use playback::SongCues;
    let starts = [(COLOUR, vec![2.0, 10.0]), (HITS, vec![3.0, 11.0])].into_iter().collect();
    let busked = hand_at(5.0, &[select(COLOUR, 1)]);
    assert!(busked.locks_for(&desk(), SongCues::All).is_empty(), "nothing locked to undo");
    assert_eq!(
        holds(&busked, &starts, &tempo())[&COLOUR].until,
        10.0,
        "All: the song's next press takes it back"
    );

    let locks = busked.locks_for(&desk(), SongCues::Hits);
    assert_eq!(locks, vec![PlaybackAction::LockColumn { column: COLOUR, on: true }]);
    let by = Owner::Hand { by: "JT".into() };
    let kept = locks
        .iter()
        .fold(busked.clone(), |live, press| live.apply(&desk(), press, &by, 5.0).unwrap());
    assert_eq!(
        holds(&kept, &starts, &tempo())[&COLOUR].until,
        f64::INFINITY,
        "Hits: the busk's until handed back"
    );
    assert!(kept.locks_for(&desk(), SongCues::Hits).is_empty(), "already so");
    assert_eq!(
        kept.locks_for(&desk(), SongCues::All),
        vec![PlaybackAction::LockColumn { column: COLOUR, on: false }],
        "back to All: let be"
    );

    // A hit column the busk holds is locked only under Off.
    let mut with_hit = kept.clone();
    with_hit.columns.insert(
        HITS,
        playback::ColumnState {
            live: vec![EntryId(1)],
            owner: by.clone(),
            since: Some(5.0),
            ..playback::ColumnState::default()
        },
    );
    assert!(
        with_hit.locks_for(&desk(), SongCues::Hits).is_empty(),
        "Hits: the hit tier stays the song's to flash"
    );
    assert_eq!(
        with_hit.locks_for(&desk(), SongCues::Off),
        vec![PlaybackAction::LockColumn { column: HITS, on: true }]
    );

    let handed_back = kept.apply(&desk(), &PlaybackAction::ReleaseAll, &by, 6.0).unwrap();
    assert!(holds(&handed_back, &starts, &tempo()).is_empty(), "handed back: the song's at once");
}

/// The song goes round, jumps back or another opens: what a hand still holds
/// is held there too, not from that second on.
#[test]
fn what_is_held_stays_held_when_the_playhead_goes_back() {
    let live = hand_at(30.0, &[select(LEVEL, 1)]);
    let back = expire_from(&live, &BTreeMap::new(), &tempo(), 2.0);
    let held = holds(&back, &BTreeMap::new(), &tempo())[&LEVEL];
    assert!(held.since <= 2.0 && held.until == f64::INFINITY, "{held:?}");
    let later = expire_from(&back, &BTreeMap::new(), &tempo(), 40.0);
    assert_eq!(later, back, "and goes on");
}

/// A held look that faded in is in: gone back to the song's start, it doesn't
/// go dark and fade in again.
#[test]
fn what_faded_in_does_not_fade_in_again_when_the_playhead_goes_back() {
    let live = hand_at(30.0, &[select(LEVEL, 1), fading(LEVEL, 2.0)]);
    let fade_in = |live: &Live| {
        let holds = holds(live, &BTreeMap::new(), &tempo());
        let lit = lights(&desk(), live, &book(), &holds, &tempo());
        lit.clips.values().map(|c| c.fade_in).fold(0.0, f64::max)
    };
    assert!(fade_in(&live) > 0.0, "it fades in where it was taken");
    for now in [0.0, 1.0, 20.0] {
        assert_eq!(
            fade_in(&expire_from(&live, &BTreeMap::new(), &tempo(), now)),
            0.0,
            "gone back to {now}"
        );
    }
    // Played on past its fade, then back into the middle of it.
    let on = expire_from(&live, &BTreeMap::new(), &tempo(), 40.0);
    assert_eq!(fade_in(&expire_from(&on, &BTreeMap::new(), &tempo(), 31.0)), 0.0);
}

fn fading(column: ColumnId, seconds: f32) -> PlaybackAction {
    PlaybackAction::SetColumnParam {
        column,
        param: playback::Param::Fade,
        value: seconds,
    }
}

/// Another entry taken over a fade comes in over the one before, not from
/// dark; what the song presses there plays on under a first one.
#[test]
fn a_crossfade_is_from_what_the_column_showed() {
    let tempo = tempo();
    let starts: BTreeMap<ColumnId, Vec<f64>> = [(LEVEL, vec![10.0, 36.0])].into_iter().collect();
    let first = hand_at(20.0, &[select(LEVEL, 1), fading(LEVEL, 2.0)]);
    let hold = holds(&first, &starts, &tempo)[&LEVEL];
    assert_eq!((hold.since, hold.cut), (20.0, 22.0), "the song's press till it's in");

    let by = first.columns[&LEVEL].owner.clone();
    let again = first.apply(&desk(), &select(LEVEL, 1), &by, 30.0).unwrap();
    let held = holds(&again, &starts, &tempo);
    assert_eq!(held[&LEVEL].cut, 30.0, "a hand's before: the song's stays cut");
    let lit = lights(&desk(), &again, &book(), &held, &tempo);
    let mut clips: Vec<_> = lit
        .clips
        .values()
        .map(|c| (c.priority, c.start, c.length.min(100.0), c.fade_in))
        .collect();
    clips.sort_by_key(|c| c.0);
    let fade = tempo.beats_at(time::Seconds(2.0)).0;
    let at = tempo.beats_at(time::Seconds(30.0)).0;
    assert_eq!(clips.len(), 2, "{clips:?}");
    assert_eq!(clips[0].3, 0.0, "the one before, whole: {clips:?}");
    assert!(
        (clips[0].1 + clips[0].2 - at - fade).abs() < 1e-9,
        "till the other is in: {clips:?}"
    );
    assert!((clips[1].3 - fade).abs() < 1e-9 && clips[1].1 == at, "over it: {clips:?}");
}

/// Taken again half way through a fade: it goes on from there, the one before
/// that and the one coming in both still under it, each as far as it was.
#[test]
fn a_press_in_the_middle_of_a_crossfade_goes_on_from_there() {
    let by = Owner::Hand { by: "JT".into() };
    let take = |live: &Live, entry, at| live.apply(&desk(), &select(LEVEL, entry), &by, at).unwrap();
    let full = hand_at(10.0, &[select(LEVEL, 1), fading(LEVEL, 2.0)]);
    let live = take(&take(&full, 2, 20.0), 1, 21.0);
    let lit = lights(&desk(), &live, &book(), &holds(&live, &BTreeMap::new(), &tempo()), &tempo());
    let beat = |seconds| tempo().beats_at(time::Seconds(seconds)).0;
    let mut clips: Vec<_> = lit.clips.values().map(|c| (c.priority, c.start, c.fade_in > 0.0)).collect();
    clips.sort_by_key(|c| c.0);
    assert_eq!(
        clips,
        [
            (LOOK_PRIORITY - 2, beat(10.0), false),
            (LOOK_PRIORITY - 1, beat(20.0), true),
            (LOOK_PRIORITY, beat(21.0), true)
        ]
    );
}

/// A fade set on a column that's in is the next one's: what's held stays lit.
/// And an OFF left for a colour lets go of the level as the colour comes in.
#[test]
fn a_fade_set_later_leaves_what_is_held_and_an_off_fades_out() {
    let by = Owner::Hand { by: "JT".into() };
    let lit = |live: &Live| lights(&desk(), live, &book(), &holds(live, &BTreeMap::new(), &tempo()), &tempo());
    let off = hand_at(10.0, &[select(COLOUR, 2)])
        .apply(&desk(), &fading(COLOUR, 2.0), &by, 12.0)
        .unwrap();
    assert!(lit(&off).clips.values().all(|c| c.fade_in == 0.0), "{:?}", lit(&off).clips);
    let red = off.apply(&desk(), &select(COLOUR, 1), &by, 20.0).unwrap();
    let clips = lit(&red).clips;
    let under = clips.values().find(|c| c.priority < LOOK_PRIORITY).expect("the OFF under it");
    let fade = tempo().beats_at(time::Seconds(2.0)).0;
    assert!((under.fade_out - fade).abs() < 1e-9 && under.fade_in == 0.0, "{under:?}");
}

/// A build held, a hit tapped beside it on the same column: the build goes on
/// from when it went down.
#[test]
fn a_hit_beside_a_build_leaves_it_where_it_is() {
    let flash = |effect: &str, down| PlaybackAction::FlashEffect {
        column: HITS,
        effect: effect.into(),
        down,
    };
    let by = Owner::Hand { by: "JT".into() };
    let start = |live: &Live, name: &str| {
        let lit = lights(&desk(), live, &book(), &holds(live, &BTreeMap::new(), &tempo()), &tempo());
        let of = |c: &&Clip| matches!(&c.content, ClipContent::Effect { effect, params, .. } if effect == name && !params.contains_key(LET_GO_PARAM));
        lit.clips.values().find(of).map(|c| c.start)
    };
    let beat = |at: f64| Some(tempo().beats_at(time::Seconds(at)).0);
    let build = hand_at(4.0, &[flash("riser", true)]);
    let both = build.apply(&desk(), &flash("strobe", true), &by, 9.0).unwrap();
    assert_eq!((start(&both, "riser"), start(&both, "strobe")), (beat(4.0), beat(9.0)));
    let after = both.apply(&desk(), &flash("strobe", false), &by, 9.5).unwrap();
    assert_eq!((start(&after, "riser"), start(&after, "strobe")), (beat(4.0), None));
}

/// A flash is at once, whatever its column fades its selects over.
#[test]
fn a_flash_does_not_fade_in() {
    let flash = |down| PlaybackAction::FlashEntry {
        column: HITS,
        entry: EntryId(1),
        down,
    };
    let live = hand_at(4.0, &[fading(HITS, 2.0), flash(true)]);
    let lit = lights(&desk(), &live, &book(), &holds(&live, &BTreeMap::new(), &tempo()), &tempo());
    let fades: Vec<f64> = lit.clips.values().map(|c| c.fade_in).collect();
    assert_eq!(fades, [0.0]);
}

/// On a column the song plays too: gone back, it's held from there to the
/// song's next press, not from the second it was pressed at.
#[test]
fn a_hold_the_song_takes_back_starts_again_where_the_playhead_goes_back_to() {
    let starts: BTreeMap<ColumnId, Vec<f64>> = [(COLOUR, vec![22.0, 36.0])].into_iter().collect();
    let live = hand_at(30.0, &[select(COLOUR, 2)]);
    let back = expire_from(&live, &starts, &tempo(), 20.0);
    let held = holds(&back, &starts, &tempo())[&COLOUR];
    assert!(held.since <= 20.0 && (held.until - 22.0).abs() < 1e-9, "{held:?}");
    let after = expire_from(&back, &starts, &tempo(), 22.5);
    assert!(!after.columns.contains_key(&COLOUR), "the song has it again");
}

/// A hit let go rings out where it was let go, and never again: not when the
/// playhead passes that second once more.
#[test]
fn a_hit_let_go_does_not_fire_again_after_a_jump_back() {
    let mut live = Live::default();
    live.columns.entry(LEVEL).or_default().released = vec![("strobe".into(), 30.0, 1.0)];
    let at = |now: f64| {
        let after = expire_from(&live, &BTreeMap::new(), &tempo(), now);
        after.columns.get(&LEVEL).map_or(0, |state| state.released.len())
    };
    assert_eq!((at(30.5), at(33.0), at(10.0)), (1, 0, 0), "ringing, rung out, gone back");
}

/// A library hit let go rings out as strong as it was held, whatever level the
/// column is given after it.
#[test]
fn a_hit_let_go_rings_out_as_strong_as_it_was_held() {
    let level = |value| PlaybackAction::SetColumnParam {
        column: HITS,
        param: playback::Param::Level,
        value,
    };
    let flash = |down| PlaybackAction::FlashEffect {
        column: HITS,
        effect: "flash".into(),
        down,
    };
    let live = hand_at(4.0, &[level(0.25), flash(true), flash(false), level(1.0)]);
    let lit = lights(&desk(), &live, &book(), &holds(&live, &BTreeMap::new(), &tempo()), &tempo());
    let clips: Vec<_> = lit.clips.values().collect();
    let [ringing] = clips.as_slice() else { panic!("{clips:?}") };
    assert!((ringing.intensity - 0.25).abs() < 1e-6, "{ringing:?}");
    assert!(
        matches!(&ringing.content, ClipContent::Effect { params, .. } if params.contains_key(LET_GO_PARAM)),
        "{ringing:?}"
    );
}
