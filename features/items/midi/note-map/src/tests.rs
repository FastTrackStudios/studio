//! Every change and every refusal, whose map is shown, and the text files.

use alloc::{vec, vec::Vec};

use item::ItemId;
use track::TrackId;

use super::*;

const TRACK: MapOwner = MapOwner::Track(TrackId(3));
const ITEM: MapOwner = MapOwner::Item(ItemId(7));

fn there(owner: MapOwner) -> bool {
    [TRACK, ITEM].contains(&owner)
}

fn map(name: &str, pitches: &[u8]) -> NoteMap {
    NoteMap {
        name: name.into(),
        rows: pitches
            .iter()
            .map(|pitch| Row::named(*pitch, alloc::format!("note {pitch}")))
            .collect(),
        ..NoteMap::default()
    }
}

fn set(owner: MapOwner, map: NoteMap) -> NoteMapAction {
    NoteMapAction::SetNoteNames { owner, map }
}

fn having(maps: &[(MapOwner, NoteMap)]) -> NoteMaps {
    NoteMaps::from_maps(maps.iter().cloned())
}

fn pitches(maps: &NoteMaps, owner: MapOwner) -> Vec<u8> {
    maps.get(owner).expect("a map").rows.iter().map(|row| row.pitch).collect()
}

#[test]
fn a_map_is_set_changed_a_row_at_a_time_and_cleared() {
    let maps = NoteMaps::default().apply(&set(TRACK, map("Keys", &[60, 62])), there).expect("set");
    let row = Row::named(64, "E");
    let maps = maps
        .apply(
            &NoteMapAction::AddNoteName {
                owner: TRACK,
                row,
                at: Some(1),
            },
            there,
        )
        .expect("added");
    assert_eq!(pitches(&maps, TRACK), [60, 64, 62]);
    let moved = NoteMapAction::MoveNoteName {
        owner: TRACK,
        row: RowKey::of_pitch(62),
        to: 0,
    };
    let maps = maps.apply(&moved, there).expect("moved");
    assert_eq!(pitches(&maps, TRACK), [62, 60, 64]);
    let value = Row {
        shape: Shape::Hit,
        ..Row::named(62, "D")
    };
    let named = NoteMapAction::SetNoteName {
        owner: TRACK,
        row: RowKey::of_pitch(62),
        value,
    };
    let maps = maps.apply(&named, there).expect("renamed");
    assert_eq!(maps.get(TRACK).expect("a map").rows[0].name, "D");
    let gone = NoteMapAction::RemoveNoteName {
        owner: TRACK,
        row: RowKey::of_pitch(60),
    };
    let maps = maps.apply(&gone, there).expect("removed");
    assert_eq!(pitches(&maps, TRACK), [62, 64]);
    let maps = maps.apply(&NoteMapAction::ClearNoteNames { owner: TRACK }, there).expect("cleared");
    assert!(maps.is_empty());
}

#[test]
fn the_first_name_given_makes_the_map() {
    let row = Row::named(36, "Low");
    let maps = NoteMaps::default()
        .apply(
            &NoteMapAction::AddNoteName {
                owner: ITEM,
                row,
                at: None,
            },
            there,
        )
        .expect("made");
    assert_eq!(pitches(&maps, ITEM), [36]);
}

#[test]
fn each_refusal() {
    let maps = having(&[(TRACK, map("Keys", &[60, 62]))]);
    let refused = |action: NoteMapAction| maps.apply(&action, there).expect_err("refused");
    let nobody = MapOwner::Track(TrackId(99));
    assert_eq!(refused(set(nobody, map("", &[]))), NoteMapError::NoSuchOwner { owner: nobody });
    assert_eq!(
        refused(NoteMapAction::ClearNoteNames { owner: ITEM }),
        NoteMapError::NoMap { owner: ITEM }
    );
    let row = RowKey::of_pitch(61);
    assert_eq!(
        refused(NoteMapAction::RemoveNoteName { owner: TRACK, row }),
        NoteMapError::NoSuchRow { row }
    );
    let again = NoteMapAction::AddNoteName {
        owner: TRACK,
        row: Row::named(62, "again"),
        at: None,
    };
    let row = RowKey::of_pitch(62);
    assert_eq!(refused(again), NoteMapError::DuplicateRow { row });
    let bad: Vec<(Row, Wrong)> = vec![
        (Row::named(1, " "), Wrong::NoName),
        (Row::named(128, "x"), Wrong::Pitch),
        (
            Row {
                channel: Some(16),
                ..Row::named(1, "x")
            },
            Wrong::Channel,
        ),
        (
            Row {
                velocity: Some(0),
                ..Row::named(1, "x")
            },
            Wrong::Velocity,
        ),
        (
            Row {
                length: Some(0),
                ..Row::named(1, "x")
            },
            Wrong::Length,
        ),
        (
            Row {
                held: Some(While {
                    controller: 4,
                    low: 9,
                    high: 3,
                    unsent: false,
                }),
                ..Row::named(1, "x")
            },
            Wrong::Range,
        ),
    ];
    for (row, why) in bad {
        let key = row.key();
        assert_eq!(
            refused(NoteMapAction::AddNoteName {
                owner: TRACK,
                row,
                at: None
            }),
            NoteMapError::BadRow { row: key, why }
        );
    }
}

#[test]
fn resolution_prefers_the_item_then_the_track_then_the_instrument() {
    let (own, tracks, offered) = (map("item", &[1]), map("track", &[2]), map("instrument", &[3]));
    let shown = |maps: &NoteMaps, offers: Option<&NoteMap>| {
        maps.resolve(ItemId(7), TrackId(3), offers)
            .map(|(owner, map)| (owner, map.name.clone()))
    };
    let both = having(&[(ITEM, own), (TRACK, tracks.clone())]);
    assert_eq!(shown(&both, Some(&offered)), Some((Some(ITEM), "item".into())));
    let track = having(&[(TRACK, tracks)]);
    assert_eq!(shown(&track, Some(&offered)), Some((Some(TRACK), "track".into())));
    assert_eq!(shown(&NoteMaps::default(), Some(&offered)), Some((None, "instrument".into())));
    assert_eq!(shown(&NoteMaps::default(), None), None);
}

#[test]
fn one_pitch_is_the_row_its_controller_says() {
    let row = |name: &str, low, high, unsent| Row {
        held: Some(While {
            controller: 4,
            low,
            high,
            unsent,
        }),
        ..Row::named(18, name)
    };
    let map = NoteMap {
        name: "pedal".into(),
        rows: vec![row("open", 0, 63, false), row("shut", 64, 127, true)],
        ..NoteMap::default()
    };
    assert_eq!(map.checked(), Ok(()));
    assert_eq!(map.row_of(18, 0, |_| Some(10)), Some(0));
    assert_eq!(map.row_of(18, 0, |_| Some(64)), Some(1));
    assert_eq!(map.row_of(18, 0, |_| None), Some(1), "before it's sent");
    let twice = NoteMap {
        rows: vec![row("a", 0, 70, false), row("b", 64, 127, false)],
        ..map
    };
    assert!(matches!(twice.checked(), Err(NoteMapError::DuplicateRow { .. })));
}

#[test]
fn a_row_on_the_notes_channel_goes_before_one_on_any() {
    let map = NoteMap {
        name: "two".into(),
        rows: vec![
            Row::named(60, "any"),
            Row {
                channel: Some(2),
                ..Row::named(60, "third")
            },
        ],
        ..NoteMap::default()
    };
    assert_eq!(map.checked(), Ok(()));
    assert_eq!(map.row_of(60, 2, |_| None), Some(1));
    assert_eq!(map.row_of(60, 0, |_| None), Some(0));
}

#[test]
fn a_removed_owner_takes_its_map() {
    let maps = having(&[(ITEM, map("item", &[1])), (TRACK, map("track", &[2]))]);
    let left = maps.retain(|owner| owner == TRACK);
    assert_eq!(left.all().map(|(owner, _)| owner).collect::<Vec<_>>(), [TRACK]);
}

#[test]
fn a_track_names_its_programs_beside_its_notes() {
    let program = |name: &str, program| ProgramName {
        name: name.into(),
        program,
        ..ProgramName::default()
    };
    let set = |programs: Vec<ProgramName>| {
        let map = NoteMap {
            programs,
            ..NoteMap::default()
        };
        NoteMaps::default().apply(&NoteMapAction::SetNoteNames { owner: TRACK, map }, |_| true)
    };
    let maps = set(vec![program("Verse", 3), program("Chorus", 3)]).expect("two names for one program");
    let MapOwner::Track(track) = TRACK else { panic!("a track") };
    assert_eq!(maps.programs(track).len(), 2);
    assert!(maps.programs(TrackId(99)).is_empty());
    let offers = map("Kit", &[36]);
    let (whose, shown) = maps.resolve(ItemId(1), track, Some(&offers)).expect("the instrument's rows");
    assert_eq!((whose, shown), (None, &offers), "a map of programs alone hides no rows");
    let refused = |programs| set(programs).expect_err("refused");
    assert_eq!(
        refused(vec![program("Verse", 3), program("Verse", 4)]),
        NoteMapError::DuplicateProgram { program: 4 }
    );
    let bad = |program: ProgramName| match refused(vec![program]) {
        NoteMapError::BadProgram { why, .. } => why,
        other => panic!("{other}"),
    };
    assert_eq!(bad(program(" ", 3)), Wrong::NoName);
    assert_eq!(bad(program("Verse", 128)), Wrong::Program);
    let off = |bank, channel| ProgramName {
        bank,
        channel,
        ..program("Verse", 3)
    };
    assert_eq!(bad(off(Some(16_384), None)), Wrong::Bank);
    assert_eq!(bad(off(None, Some(16))), Wrong::Channel);
}

#[test]
fn a_text_file_of_names_is_read_and_written() {
    let text = "# Keys\n60 Middle C\n// a remark\n10 36 Low, on ten\n62 \"2 of them\"\n\nnot a line\n200 too high\n";
    let map = names::read("Keys", text);
    let said: Vec<(u8, Option<u8>, &str)> = map.rows.iter().map(|row| (row.pitch, row.channel, row.name.as_str())).collect();
    assert_eq!(
        said,
        [(62, None, "2 of them"), (60, None, "Middle C"), (36, Some(9), "Low, on ten")]
    );
    assert_eq!(names::read("Keys", &names::write(&map)), map);
}

#[test]
fn an_action_is_the_json_it_says() {
    let action = NoteMapAction::RemoveNoteName {
        owner: TRACK,
        row: RowKey::of_pitch(36),
    };
    let json = serde_json::json!({"action": "remove_note_name", "owner": {"track": 3}, "row": {"pitch": 36}});
    assert_eq!(serde_json::to_value(&action).expect("json"), json);
    assert_eq!(serde_json::from_value::<NoteMapAction>(json).expect("an action"), action);
}

#[test]
fn a_row_sends_its_instrument_the_note_it_plays() {
    use midi_item::{MidiItem, Note, NoteId};
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 240, 36, 100));
    content.notes.insert(NoteId(2), Note::new(240, 240, 38, 90));
    let mut names = map("Pads", &[36, 38]);
    assert_eq!(convert::played(&names, &content), None, "every row its own note");
    names.rows[0].plays = Some(48);
    let played = convert::played(&names, &content).expect("another note");
    let sent: Vec<_> = played.notes.values().map(|note| (note.start, note.pitch, note.velocity)).collect();
    assert_eq!(sent, [(0, 48, 100), (240, 38, 90)]);
}
