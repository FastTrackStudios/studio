//! The text: written whole and deterministically, read back to exactly
//! what was written, refused with the line and column of what's wrong.

use proptest::prelude::*;
use setlist::{Date, Details, Entry, EntryId, ItemKind, Kind, Piece, Series, SeriesId, Setlist, SetlistId, TimeOfDay, Transition};
use setlist_files::text::{
    Problem, TextError, VERSION, series_from_text, series_to_text, setlist_from_text, setlist_to_text, song_from_text, song_to_text,
};
use song::{Arrangement, RelativePath, Song, SongId};
use song_key::Key;

fn path(text: &str) -> RelativePath {
    RelativePath::new(text).unwrap()
}

fn know_me() -> Song {
    Song {
        artist: Some("JT".into()),
        writers: vec!["JT".into(), "Cody Wright".into()],
        ccli: Some("7012345".into()),
        arrangements: vec![Arrangement {
            name: "Live".into(),
            session: path("Live"),
        }],
        key: Some(Key::minor(4)),
        tempo: Some(72.0),
        length: Some(245.5),
        tags: vec!["worship".into(), "ballad".into()],
        energy: 3,
        colour: Some(0xff8800),
        notes: "Capo 2 for the acoustic.\nBreak after the bridge.".into(),
        chart: Some(path("Know Me.kf")),
        ..Song::titled("Know Me")
    }
}

const KNOW_ME: &str = r#"// A song: Studio reads and writes it. Paths are from this file's folder.
version 1
id know-me
title "Know Me"
artist "JT"
writers ("JT" "Cody Wright")
ccli "7012345"
session "."
arrangements (
    {name "Live", session "Live"}
)
key Em
tempo 72
length 245.5
tags ("worship" "ballad")
energy 3
colour #ff8800
chart "Know Me.kf"
notes "Capo 2 for the acoustic.\nBreak after the bridge."
"#;

fn sunday() -> Setlist {
    let entry = |id, piece| Entry {
        id: EntryId(id),
        piece,
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    };
    Setlist {
        id: SetlistId("main_2026-12-06".into()),
        name: "Sunday Morning".into(),
        details: Details {
            kind: Kind::Service,
            date: Some(Date {
                year: 2026,
                month: 12,
                day: 6,
            }),
            starts: Some(TimeOfDay { hour: 10, minute: 30 }),
            call: Some(TimeOfDay { hour: 8, minute: 0 }),
            venue: "Main Hall".into(),
            notes: "Communion Sunday".into(),
            size: 4,
            colour: Some(0x3366ff),
            series: Some(SeriesId("main".into())),
            from: None,
        },
        entries: vec![
            entry(1, Piece::Section { name: "Top Set".into() }),
            Entry {
                notes: "Pad in from the welcome".into(),
                transition: Transition::Segue,
                colour: Some(0xff0000),
                ..entry(
                    2,
                    Piece::Song {
                        song: SongId("know-me".into()),
                        title: "Know Me".into(),
                        arrangement: Some("Live".into()),
                        key: Some(Key::major(2)),
                        tempo: None,
                        part: None,
                    },
                )
            },
            entry(3, Piece::song(SongId("drive-to-la".into()), "Drive To LA")),
            entry(
                4,
                Piece::Item {
                    item: ItemKind::Break,
                    title: "Offering".into(),
                    length: Some(300.0),
                },
            ),
            entry(
                5,
                Piece::Song {
                    song: SongId("sleeptalker".into()),
                    title: "Sleeptalker".into(),
                    arrangement: None,
                    key: Some(Key {
                        root: 6,
                        minor: true,
                        sharps: true,
                    }),
                    tempo: Some(128.5),
                    part: None,
                },
            ),
        ],
    }
}

const SUNDAY: &str = r#"// A setlist: Studio reads and writes it. Songs are named by their id.
version 1
id main_2026-12-06
name "Sunday Morning"
date 2026-12-06
starts 10:30
call 08:00
venue "Main Hall"
size 4
colour #3366ff
series main
notes "Communion Sunday"
entries (
    {id 1, section "Top Set"}
    {id 2, song know-me, title "Know Me", arrangement "Live", key D, transition segue, colour #ff0000, notes "Pad in from the welcome"}
    {id 3, song drive-to-la, title "Drive To LA"}
    {id 4, item break, title "Offering", length 300}
    {id 5, song sleeptalker, title "Sleeptalker", key F#m, tempo 128.5}
)
"#;

#[test]
fn a_song_is_written_as_this_text_and_read_back() {
    assert_eq!(song_to_text(&know_me()), KNOW_ME);
    assert_eq!(song_from_text(KNOW_ME).unwrap(), know_me());
}

#[test]
fn a_setlist_is_written_as_this_text_and_read_back() {
    assert_eq!(setlist_to_text(&sunday()), SUNDAY);
    assert_eq!(setlist_from_text(SUNDAY).unwrap(), sunday());
}

#[test]
fn a_series_round_trips() {
    let series = Series {
        id: SeriesId("main".into()),
        name: "Main Service".into(),
        days: vec![0, 3],
        size: 5,
        room: "Sanctuary".into(),
        starts: Some(TimeOfDay { hour: 10, minute: 30 }),
        call: None,
        colour: None,
    };
    let text = series_to_text(&series);
    assert!(text.contains("days (sunday wednesday)\n"), "{text}");
    assert_eq!(series_from_text(&text).unwrap(), series);
}

#[test]
fn a_song_with_no_session_yet() {
    let song = Song {
        session: None,
        ..Song::titled("Amazing Grace")
    };
    let text = song_to_text(&song);
    assert!(text.contains("session @none\n"), "{text}");
    assert_eq!(song_from_text(&text).unwrap(), song);
}

#[test]
fn a_natural_key_spelled_with_sharps_keeps_its_spelling() {
    let song = Song {
        key: Some(Key {
            root: 7,
            minor: false,
            sharps: true,
        }),
        ..Song::titled("x")
    };
    let text = song_to_text(&song);
    assert!(text.contains("key \"G sharps\"\n"), "{text}");
    assert_eq!(song_from_text(&text).unwrap(), song);
}

#[test]
fn a_hand_written_file_with_fields_in_any_order_reads() {
    let text = "version 1\nname \"Quick\"\nentries ({song know-me, id 2} {id 1, section Opener})\nid quick\n";
    let setlist = setlist_from_text(text).unwrap();
    assert_eq!(setlist.entries.iter().map(|e| e.id.0).collect::<Vec<_>>(), vec![2, 1]);
}

fn at(text: &str) -> (u32, u32, Problem) {
    let TextError { line, column, problem } = setlist_from_text(text).unwrap_err();
    (line, column, problem)
}

#[test]
fn what_is_wrong_is_refused_where_it_is() {
    assert_eq!(at("version 2\nid x\nname x\n"), (1, 9, Problem::Version { found: "2".into() }));
    assert_eq!(at("id x\nname x\n").2, Problem::Missing { field: "version" });
    assert_eq!(
        at("version 1\nid x\nname x\nplace y\n"),
        (4, 1, Problem::UnknownField { name: "place".into() })
    );
    assert_eq!(
        at("version 1\nid x\nname x\ndate 2026-02-30\n"),
        (
            4,
            6,
            Problem::Expected {
                what: "a date (2026-12-06)",
                found: "2026-02-30".into()
            }
        )
    );
    assert_eq!(
        at("version 1\nid x\nname x\nentries (\n    {id 1, section A}\n    {id 1, section B}\n)\n"),
        (6, 5, Problem::Repeated { id: 1 })
    );
    let (line, column, problem) = at("version 1\nid x\nname x\nentries ({id 1, song a, key H})\n");
    assert_eq!((line, column), (4, 29));
    assert!(matches!(
        problem,
        Problem::Expected {
            what: "a key (E, F#m, Bb)",
            ..
        }
    ));
    let (line, _, problem) = at("version 1\nid \"a b\"\nname x\n");
    assert_eq!(line, 2);
    assert!(matches!(problem, Problem::Refused { .. }), "{problem:?}");
    assert!(matches!(at("version 1\nid x\nname {").2, Problem::Syntax { .. }));
    let refused = song_from_text("version 1\nid x\ntitle x\nsession \"../elsewhere\"\n").unwrap_err();
    assert_eq!((refused.line, refused.column), (4, 9));
    assert_eq!(VERSION, 1);
}

// ── any song and setlist round-trips ────────────────────────────────────

fn words() -> impl Strategy<Value = String> {
    // Any text a person might type: quotes, escapes, unicode, numbers.
    prop_oneof![
        "[a-zA-Z0-9 ]{1,12}",
        "[a-z\"\\\\é♯\\n\\t ]{1,8}x",
        Just("1999".to_string()),
        Just("true".to_string())
    ]
}

fn ids() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_-]{1,20}"
}

fn paths() -> impl Strategy<Value = RelativePath> {
    prop_oneof![
        Just(RelativePath::here()),
        "[a-zA-Z0-9 ]{1,8}(/[a-zA-Z0-9 ]{1,8}){0,2}".prop_filter_map("a path", |p| RelativePath::new(&p).ok())
    ]
    .prop_filter("a name that isn't only spaces", |p| {
        p.parts().all(|part| !part.trim().is_empty() && part.trim() == part)
    })
}

fn keys() -> impl Strategy<Value = Key> {
    (0u8..12, any::<bool>(), any::<bool>()).prop_map(|(root, minor, sharps)| Key { root, minor, sharps })
}

fn seconds() -> impl Strategy<Value = f64> {
    prop_oneof![0.0..10_000.0f64, (0u32..10_000).prop_map(f64::from)]
}

fn songs() -> impl Strategy<Value = Song> {
    (
        (
            ids(),
            words(),
            proptest::option::of(words()),
            proptest::collection::vec(words(), 0..3),
            proptest::option::of(words()),
        ),
        (
            proptest::option::of(paths()),
            proptest::collection::btree_map("[A-Za-z]{1,6}", paths(), 0..3),
        ),
        (
            proptest::option::of(keys()),
            proptest::option::of(0.5..999.0f64),
            proptest::option::of(seconds()),
        ),
        (
            proptest::collection::vec(words(), 0..3),
            0u8..=5,
            proptest::option::of(0u32..=0xff_ffff),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of(paths()),
        ),
    )
        .prop_map(
            |((id, title, artist, writers, ccli), (session, arrangements), (key, tempo, length), (tags, energy, colour, notes, chart))| {
                Song {
                    id: SongId(id),
                    title,
                    artist,
                    writers,
                    ccli,
                    session,
                    arrangements: arrangements
                        .into_iter()
                        .map(|(name, session)| Arrangement { name, session })
                        .collect(),
                    key,
                    tempo,
                    length,
                    tags,
                    energy,
                    colour,
                    notes,
                    chart,
                }
            },
        )
        .prop_filter("a song that's one", |song| song.check().is_ok())
}

fn times() -> impl Strategy<Value = TimeOfDay> {
    (0u8..24, 0u8..60).prop_map(|(hour, minute)| TimeOfDay { hour, minute })
}

fn pieces() -> impl Strategy<Value = Piece> {
    prop_oneof![
        (
            ids(),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of("[A-Za-z]{1,6}"),
            proptest::option::of(keys()),
            proptest::option::of(1.0..999.0f64)
        )
            .prop_map(|(song, title, arrangement, key, tempo)| Piece::Song {
                song: SongId(song),
                title,
                arrangement,
                key,
                tempo,
                part: None
            }),
        words().prop_map(|name| Piece::Section { name }),
        (
            prop_oneof![
                Just(ItemKind::Break),
                Just(ItemKind::Reading),
                Just(ItemKind::Announcement),
                Just(ItemKind::Prayer),
                Just(ItemKind::Video),
                Just(ItemKind::Other)
            ],
            words(),
            proptest::option::of(seconds())
        )
            .prop_map(|(item, title, length)| Piece::Item { item, title, length }),
    ]
}

fn setlists() -> impl Strategy<Value = Setlist> {
    let details = (
        prop_oneof![
            Just(Kind::Service),
            Just(Kind::Rehearsal),
            Just(Kind::Show),
            Just(Kind::Record),
            Just(Kind::Template)
        ],
        proptest::option::of((2000u16..2100, 1u8..13, 1u8..29).prop_map(|(year, month, day)| Date { year, month, day })),
        (proptest::option::of(times()), proptest::option::of(times())),
        (
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            0u32..20,
        ),
        (
            proptest::option::of(0u32..=0xff_ffff),
            proptest::option::of(ids()),
            proptest::option::of(ids()),
        ),
    )
        .prop_map(
            |(kind, date, (starts, call), (venue, notes, size), (colour, series, from))| Details {
                kind,
                date,
                starts,
                call,
                venue,
                notes,
                size,
                colour,
                series: series.map(SeriesId),
                from: from.map(SetlistId),
            },
        );
    let entries = proptest::collection::vec(
        (
            pieces(),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of(0u32..=0xff_ffff),
            any::<bool>(),
        ),
        0..8,
    )
    .prop_map(|entries| {
        entries
            .into_iter()
            .enumerate()
            .map(|(at, (piece, notes, colour, segue))| Entry {
                id: EntryId(at as u64 * 3 + 1),
                piece,
                notes,
                colour,
                transition: if segue { Transition::Segue } else { Transition::Stop },
            })
            .collect()
    });
    (ids(), words(), details, entries)
        .prop_map(|(id, name, details, entries)| Setlist {
            id: SetlistId(id),
            name,
            details,
            entries,
        })
        .prop_filter("a setlist that's one", |setlist| setlist.check().is_ok())
}

proptest! {
    #[test]
    fn any_song_reads_back_as_written(song in songs()) {
        let text = song_to_text(&song);
        prop_assert_eq!(song_from_text(&text).map_err(|why| format!("{why}\n{text}")), Ok(song.clone()));
        // And writing what was read gives the same text: deterministic.
        prop_assert_eq!(song_to_text(&song_from_text(&text).unwrap()), text);
    }

    #[test]
    fn any_setlist_reads_back_as_written(setlist in setlists()) {
        let text = setlist_to_text(&setlist);
        prop_assert_eq!(setlist_from_text(&text).map_err(|why| format!("{why}\n{text}")), Ok(setlist.clone()));
        prop_assert_eq!(setlist_to_text(&setlist_from_text(&text).unwrap()), text);
    }
}
