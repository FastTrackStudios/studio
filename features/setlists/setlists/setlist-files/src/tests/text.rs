//! The text: written whole and deterministically, read back to exactly
//! what was written, refused with the line and column of what's wrong.

use crate::text::{
    Problem, TextError, VERSION, event_from_text, event_to_text, org_from_text, org_to_text, series_from_text, setlist_from_text,
    setlist_to_text, song_from_text, song_to_text,
};
use people::{Org, OrgId, PersonKey, SeatId};
use proptest::prelude::*;
use setlist::{
    Date, Details, Entry, EntryId, Event, EventId, Hearing, Hears, Holder, ItemKind, Kind, Lineup, PatchOverride, Piece, Player, Position,
    PresetRef, Published, Recurrence, SeatRig, Setlist, SetlistId, ShowChoice, Slot, SlotItem, SongPlan, SongTimecode, StemMix, Takes,
    TimeOfDay, Tracks, Transition, VenueId, VenueRef, Words,
};
use song::{Arrangement, PartChart, RelativePath, Song, SongId, Written};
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
        parts: vec![
            PartChart {
                seat: "bass".into(),
                chart: path("Know Me - Bass.kf"),
                written: Written::Concert,
                instead: false,
            },
            PartChart {
                seat: "sax".into(),
                chart: path("Know Me - Alto.kf"),
                written: Written::Eb,
                instead: true,
            },
        ],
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
parts (
    {seat bass, chart "Know Me - Bass.kf"}
    {seat sax, chart "Know Me - Alto.kf", written eb, instead true}
)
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
            event: Some(EventId("main".into())),
            from: None,
            hear: Hearing::Reference,
            lineup: Lineup::default(),
            published: Some(Published {
                revision: 3,
                date: Some(Date {
                    year: 2026,
                    month: 12,
                    day: 4,
                }),
                by: Some(PersonKey::new("tess-vale")),
                note: "Swapped the closer".into(),
            }),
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
                        artist: None,
                        arrangement: Some("Live".into()),
                        key: Some(Key::major(2)),
                        tempo: None,
                        part: None,
                        plan: SongPlan::default(),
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
                    artist: None,
                    arrangement: None,
                    key: Some(Key {
                        root: 6,
                        minor: true,
                        sharps: true,
                    }),
                    tempo: Some(128.5),
                    part: None,
                    plan: SongPlan::default(),
                },
            ),
        ],
    }
}

const SUNDAY: &str = r#"// A setlist: Studio reads and writes it. Songs are named by their id.
version 2
id main_2026-12-06
name "Sunday Morning"
date 2026-12-06
starts 10:30
call 08:00
venue "Main Hall"
size 4
colour #3366ff
event main
hear reference
notes "Communion Sunday"
published {revision 3, date 2026-12-04, by tess-vale, note "Swapped the closer"}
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
fn a_bad_part_chart_is_refused_where_it_is() {
    let song = |parts: &str| song_from_text(&format!("version 1\nid x\ntitle x\nsession \".\"\nparts (\n    {parts}\n)\n")).unwrap_err();
    let refused = song("{seat sax, chart \"a.kf\", written d}");
    assert_eq!((refused.line, refused.column), (6, 38));
    assert!(
        matches!(
            refused.problem,
            Problem::Expected {
                what: "a transposition (concert, bb, eb, f)",
                ..
            }
        ),
        "{refused:?}"
    );
    let refused = song("{seat sax, chart \"a.kf\", instead yes}");
    assert_eq!((refused.line, refused.column), (6, 38));
    assert!(
        matches!(refused.problem, Problem::Expected { what: "true or false", .. }),
        "{refused:?}"
    );
    let refused = song("{seat sax, chart \"../a.kf\"}");
    assert_eq!((refused.line, refused.column), (6, 22));
    assert!(matches!(refused.problem, Problem::Refused { .. }), "{refused:?}");
    let refused = song("{seat sax}");
    assert_eq!(refused.line, 6);
    assert_eq!(refused.problem, Problem::Missing { field: "chart" });
    let refused = song("{seat sax, chart a.kf, key E}");
    assert_eq!((refused.line, refused.column), (6, 28));
    assert_eq!(refused.problem, Problem::UnknownField { name: "key".into() });
    let refused = song("{seat \"alto sax\", chart a.kf}");
    assert!(matches!(refused.problem, Problem::Refused { .. }), "{refused:?}");
}

#[test]
fn a_setlist_is_written_as_this_text_and_read_back() {
    assert_eq!(setlist_to_text(&sunday()), SUNDAY);
    assert_eq!(setlist_from_text(SUNDAY).unwrap(), sunday());
}

#[test]
fn a_version_1_setlist_reads_and_its_series_is_its_event() {
    let version_1 = SUNDAY.replace("version 2", "version 1").replace("event main", "series main");
    assert_eq!(setlist_from_text(&version_1).unwrap(), sunday());
    let future = SUNDAY.replace("version 2", "version 3");
    assert!(matches!(setlist_from_text(&future).unwrap_err().problem, Problem::Version { .. }));
}

/// A band: two numbered guitars, one guitarist also on acoustic for one
/// song, keys changing hands at song 3, the bass handing over at a song
/// not decided yet; monitors.
const BAND: &str = r#"// A setlist: Studio reads and writes it. Songs are named by their id.
version 2
id band-1a
name "Band 1a"
kind show
event recital
lineup (
    {seat vocals, person amy-north}
    {seat guitar, number 1, person jo-park}
    {seat guitar, number 2, person lee-cho, notes "DI 4"}
    {seat acoustic-guitar, person lee-cho, songs (2)}
    {seat keys, person gus-fair, then ({person kim-ode, at 3})}
    {seat bass, label "Upright bass", person rae-lund, then ({person jo-park, at later})}
    {seat bgv}
)
players (
    {person amy-north, monitor "IEM 1"}
    {person lee-cho, monitor "IEM 3", notes "Guitar 2, Acoustic"}
)
entries (
    {id 1, song paper-boats, title "Paper Boats"}
    {id 2, song slow-river, title "Slow River"}
    {id 3, song neon-hills, title "Neon Hills"}
)
"#;

fn band() -> Setlist {
    let held = |seat: &str, person: &str| Position::held(seat, person);
    Setlist {
        id: SetlistId("band-1a".into()),
        name: "Band 1a".into(),
        details: Details {
            kind: Kind::Show,
            event: Some(EventId("recital".into())),
            lineup: Lineup {
                positions: vec![
                    held("vocals", "amy-north"),
                    Position {
                        number: 1,
                        ..held("guitar", "jo-park")
                    },
                    Position {
                        number: 2,
                        notes: "DI 4".into(),
                        ..held("guitar", "lee-cho")
                    },
                    Position {
                        songs: vec![EntryId(2)],
                        ..held("acoustic-guitar", "lee-cho")
                    },
                    Position {
                        holders: vec![
                            Holder {
                                person: PersonKey::new("gus-fair"),
                                from: Takes::Start,
                            },
                            Holder {
                                person: PersonKey::new("kim-ode"),
                                from: Takes::At { entry: EntryId(3) },
                            },
                        ],
                        ..held("keys", "gus-fair")
                    },
                    Position {
                        label: "Upright bass".into(),
                        holders: vec![
                            Holder {
                                person: PersonKey::new("rae-lund"),
                                from: Takes::Start,
                            },
                            Holder {
                                person: PersonKey::new("jo-park"),
                                from: Takes::Undecided,
                            },
                        ],
                        ..held("bass", "rae-lund")
                    },
                    Position {
                        holders: vec![],
                        ..held("bgv", "x")
                    },
                ],
                players: vec![
                    Player {
                        person: PersonKey::new("amy-north"),
                        monitor: "IEM 1".into(),
                        notes: String::new(),
                    },
                    Player {
                        person: PersonKey::new("lee-cho"),
                        monitor: "IEM 3".into(),
                        notes: "Guitar 2, Acoustic".into(),
                    },
                ],
            },
            ..Details::default()
        },
        entries: ["paper-boats:Paper Boats", "slow-river:Slow River", "neon-hills:Neon Hills"]
            .iter()
            .enumerate()
            .map(|(at, both)| {
                let (song, title) = both.split_once(':').unwrap();
                Entry {
                    id: EntryId(at as u64 + 1),
                    piece: Piece::song(SongId(song.into()), title),
                    notes: String::new(),
                    colour: None,
                    transition: Transition::Stop,
                }
            })
            .collect(),
    }
}

#[test]
fn a_lineup_is_written_as_this_text_and_read_back() {
    assert_eq!(setlist_to_text(&band()), BAND);
    assert_eq!(setlist_from_text(BAND).unwrap(), band());
    // Its rules hold on reading: a hand-over at a song the set hasn't.
    let wrong = BAND.replace("{person kim-ode, at 3}", "{person kim-ode, at 9}");
    let why = setlist_from_text(&wrong).unwrap_err();
    assert!(matches!(why.problem, Problem::Refused { .. }), "{why}");
}

const RECITAL: &str = r#"// An event: Studio reads and writes it. Setlists are named by their id.
version 2
id recital
name "Spring Recital"
date 2027-05-01
doors 18:00
call 17:00
starts 18:30
ends 20:30
venue {id hall-b, name "Hall B"}
monitors ("IEM 1" "IEM 2" "AUX 1" "Drums" "Wedge")
notes "Parents in the front rows"
tech "Spare DI at stage left"
crew (
    {seat foh, person tess-vale}
    {seat lights}
)
order (
    {starts 18:30, ends 19:00, items ({set band-1a} {item changeover, title "Switch over"} {set band-1b})}
    {starts 19:00, ends 19:30, items ({set band-2a} {open "Band 2b"}), notes "Short set"}
)
"#;

fn recital() -> Event {
    let at = |hour, minute| Some(TimeOfDay { hour, minute });
    let set = |id: &str| SlotItem::Set {
        setlist: SetlistId(id.into()),
    };
    Event {
        date: Some(Date {
            year: 2027,
            month: 5,
            day: 1,
        }),
        doors: at(18, 0),
        call: at(17, 0),
        starts: at(18, 30),
        ends: at(20, 30),
        venue: VenueRef {
            id: Some(VenueId("hall-b".into())),
            name: "Hall B".into(),
        },
        notes: "Parents in the front rows".into(),
        tech: "Spare DI at stage left".into(),
        monitors: ["IEM 1", "IEM 2", "AUX 1", "Drums", "Wedge"].map(String::from).to_vec(),
        crew: Lineup {
            positions: vec![
                Position::held("foh", "tess-vale"),
                Position {
                    holders: vec![],
                    ..Position::held("lights", "x")
                },
            ],
            players: Vec::new(),
        },
        order: vec![
            Slot {
                starts: at(18, 30),
                ends: at(19, 0),
                items: vec![
                    set("band-1a"),
                    SlotItem::Item {
                        item: ItemKind::Changeover,
                        title: "Switch over".into(),
                        length: None,
                    },
                    set("band-1b"),
                ],
                notes: String::new(),
            },
            Slot {
                starts: at(19, 0),
                ends: at(19, 30),
                items: vec![set("band-2a"), SlotItem::Open { name: "Band 2b".into() }],
                notes: "Short set".into(),
            },
        ],
        ..Event::named("recital", "Spring Recital")
    }
}

#[test]
fn an_event_is_written_as_this_text_and_read_back() {
    assert_eq!(event_to_text(&recital()), RECITAL);
    assert_eq!(event_from_text(RECITAL).unwrap(), recital());
}

#[test]
fn a_recurring_event_and_its_occurrence_round_trip() {
    let weekly = Event {
        venue: VenueRef::named("Sanctuary"),
        recurs: Some(Recurrence { days: vec![0, 3], size: 5 }),
        ..Event::named("main", "Main Service")
    };
    let text = event_to_text(&weekly);
    assert!(text.contains("recurs (sunday wednesday)\nsize 5\n"), "{text}");
    assert_eq!(event_from_text(&text).unwrap(), weekly);
    let occurrence = Event {
        date: Some(Date {
            year: 2026,
            month: 12,
            day: 6,
        }),
        of: Some(weekly.id.clone()),
        term: "FA26".into(),
        ..Event::named("main_2026-12-06", "Main Service")
    };
    assert_eq!(event_from_text(&event_to_text(&occurrence)).unwrap(), occurrence);
}

#[test]
fn an_event_names_its_venue_by_name_by_id_or_both() {
    let read = |venue: &str| event_from_text(&format!("version 2\nid gig\nname Gig\nvenue {venue}\n")).map(|event| event.venue);
    assert_eq!(read(r#""Hall B""#).unwrap(), VenueRef::named("Hall B"));
    assert_eq!(
        read("{id hall-b}").unwrap(),
        VenueRef {
            id: Some(VenueId("hall-b".into())),
            name: String::new()
        }
    );
    assert_eq!(read(r#"{id hall-b, name "Hall B"}"#).unwrap().shown(), "Hall B");
    let bare = event_from_text("version 2\nid gig\nname Gig\nvenue {id hall-b}\n").unwrap();
    assert_eq!(event_from_text(&event_to_text(&bare)).unwrap(), bare);
}

#[test]
fn an_old_series_file_reads_as_a_recurring_event() {
    let old = "// A recurring event: its meetings are setlists.\nversion 1\nid main\nname \"Main Service\"\ndays (sunday wednesday)\nsize 5\nroom Sanctuary\nstarts 10:30\ncall 08:00\ncolour #3366ff\n";
    let event = series_from_text(old).unwrap();
    assert_eq!(event.recurs, Some(Recurrence { days: vec![0, 3], size: 5 }));
    assert_eq!(
        (event.venue.shown().as_str(), event.starts, event.call, event.colour),
        (
            "Sanctuary",
            Some(TimeOfDay { hour: 10, minute: 30 }),
            Some(TimeOfDay { hour: 8, minute: 0 }),
            Some(0x3366ff)
        )
    );
    assert_eq!(
        event_from_text(&event_to_text(&event)).unwrap(),
        event,
        "and is written back as an event"
    );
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
    assert_eq!(at("version 3\nid x\nname x\n"), (1, 9, Problem::Version { found: "3".into() }));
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
    assert_eq!(VERSION, 2);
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
            proptest::option::of(proptest::sample::select(song::Stage::ALL.to_vec())),
        ),
        (
            proptest::collection::vec(words(), 0..3),
            0u8..=5,
            proptest::option::of(0u32..=0xff_ffff),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of(paths()),
        ),
        proptest::collection::vec(part_charts(), 0..3),
    )
        .prop_map(
            |(
                (id, title, artist, writers, ccli),
                (session, arrangements),
                (key, tempo, length, stage),
                (tags, energy, colour, notes, chart),
                parts,
            )| Song {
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
                stage,
                energy,
                colour,
                notes,
                chart,
                parts,
            },
        )
        .prop_filter("a song that's one", |song| song.check().is_ok())
}

fn part_charts() -> impl Strategy<Value = PartChart> {
    (ids(), paths(), proptest::sample::select(Written::ALL.to_vec()), any::<bool>()).prop_map(|(seat, chart, written, instead)| PartChart {
        seat,
        chart,
        written,
        instead,
    })
}

fn times() -> impl Strategy<Value = TimeOfDay> {
    (0u8..24, 0u8..60).prop_map(|(hour, minute)| TimeOfDay { hour, minute })
}

fn plans() -> impl Strategy<Value = SongPlan> {
    // A group called `none` or `all` is still a name.
    let group = prop_oneof![words(), Just("none".to_string()), Just("all".to_string())];
    let only = proptest::collection::vec(group, 1..3).prop_map(|groups| Tracks::Only { groups });
    let tracks = prop_oneof![Just(Tracks::All), Just(Tracks::None), only];
    let hears = (any::<bool>(), any::<bool>(), tracks).prop_map(|(click, guide, tracks)| Hears { click, guide, tracks });
    let presets = (ids(), paths()).prop_map(|(library, path)| PresetRef { library, path });
    let rigs = (proptest::sample::subsequence(people::seats(), 0..3), presets).prop_map(|(seats, preset)| {
        let on = |seat: people::Seat| SeatRig {
            seat: seat.id,
            preset: preset.clone(),
        };
        seats.into_iter().map(on).collect()
    });
    let show = proptest::sample::select(vec![
        ShowChoice::None,
        ShowChoice::FromSong,
        ShowChoice::Generated,
        ShowChoice::Busk,
    ]);
    let shown = proptest::sample::select(vec![Words::None, Words::Lyrics, Words::LyricsAndTitles]);
    let count_in = proptest::option::of(0..=setlist::COUNT_IN_MAX);
    (
        hears,
        rigs,
        show,
        shown,
        0..=setlist::CAPO_MAX,
        count_in,
        proptest::option::of(words()),
        proptest::option::of((words(), any::<bool>(), -600i16..=120)),
        proptest::option::of(paths()),
        proptest::option::of((
            words(),
            proptest::option::of(1u8..=16),
            proptest::option::of(0u16..16_384),
            0u8..128,
        )),
    )
        .prop_map(|(hears, rigs, show, words, capo, count_in, reference, stem, pad, patch)| SongPlan {
            album: Default::default(),
            hears,
            rigs,
            show,
            words,
            capo,
            count_in,
            reference: reference.unwrap_or_default(),
            stems: stem
                .into_iter()
                .map(|(stem, muted, trim_tenths_db)| StemMix {
                    stem,
                    muted,
                    trim_tenths_db,
                })
                .collect(),
            patches: patch
                .into_iter()
                .map(|(track, channel, bank, program)| PatchOverride {
                    track,
                    channel,
                    bank,
                    program,
                })
                .collect(),
            timecode: count_in.map(|hours| SongTimecode {
                hours,
                minutes: capo,
                seconds: 59,
                frames: 29,
            }),
            pad,
        })
}

fn pieces() -> impl Strategy<Value = Piece> {
    prop_oneof![
        (
            ids(),
            proptest::option::of(words()).prop_map(Option::unwrap_or_default),
            proptest::option::of("[A-Za-z]{1,6}"),
            proptest::option::of(keys()),
            proptest::option::of(1.0..999.0f64),
            plans()
        )
            .prop_map(|(song, title, arrangement, key, tempo, plan)| Piece::Song {
                song: SongId(song),
                title,
                artist: None,
                arrangement,
                key,
                tempo,
                part: None,
                plan
            }),
        words().prop_map(|name| Piece::Section { name }),
        (
            prop_oneof![
                Just(ItemKind::Break),
                Just(ItemKind::Reading),
                Just(ItemKind::Announcement),
                Just(ItemKind::Prayer),
                Just(ItemKind::Video),
                Just(ItemKind::Changeover),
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
            Just(Kind::Studio),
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
            any::<bool>(),
        ),
    )
        .prop_map(
            |(kind, date, (starts, call), (venue, notes, size), (colour, series, from, reference))| Details {
                kind,
                date,
                starts,
                call,
                venue: venue.clone(),
                notes,
                size,
                colour,
                event: series.map(EventId),
                from: from.clone().map(SetlistId),
                hear: if reference { Hearing::Reference } else { Hearing::Stems },
                lineup: Lineup::default(),
                // Some published, their note the venue's words, by whoever `from` names.
                published: (size % 2 == 1).then(|| Published {
                    revision: size,
                    date,
                    by: from.as_ref().map(|from| PersonKey(from.clone())),
                    note: venue.clone(),
                }),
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
                transition: if segue {
                    Transition::Segue
                } else {
                    Transition::Pad { fade_ms: 1_500 }
                },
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

#[test]
fn an_entrys_artist_is_written_and_read_back_and_an_old_entry_has_none() {
    let mut set = sunday();
    set.entries.push(Entry {
        id: EntryId(90),
        piece: Piece::Song {
            song: SongId("paper-boats".into()),
            title: "Paper Boats".into(),
            artist: Some("Harbor Lights".into()),
            arrangement: None,
            key: None,
            tempo: None,
            part: None,
            plan: SongPlan::default(),
        },
        notes: String::new(),
        colour: None,
        transition: Transition::Stop,
    });
    let text = setlist_to_text(&set);
    assert!(text.contains(r#"artist "Harbor Lights""#), "{text}");
    assert_eq!(setlist_from_text(&text).unwrap(), set);
    let old = text.replace(r#", artist "Harbor Lights""#, "");
    let read = setlist_from_text(&old).unwrap();
    let Some(Piece::Song { artist, .. }) = read.entries.last().map(|entry| &entry.piece) else {
        panic!("a song")
    };
    assert_eq!(artist, &None, "a file from before artists reads");
}

#[test]
fn what_a_date_plans_for_a_song_is_written_and_read_back() {
    let mut set = sunday();
    let Some(Piece::Song { plan, .. }) = set.entries.get_mut(2).map(|entry| &mut entry.piece) else {
        panic!("a song")
    };
    *plan = SongPlan {
        album: setlist::AlbumTrack {
            masters: [r#"{"name":"A"}"#.into(), r#"{"name":"B"}"#.into()],
            version_b: true,
            other_drive: Some(11),
            other_ceiling: Some(-8),
            other_trim: Some(-28),
            gap_ms: 0,
            crossfade_ms: 250,
            trim_tenths_db: -15,
            fade_in_ms: 20,
            fade_out_ms: 1500,
            drive_tenths_db: Some(10),
            ceiling_tenths_db: Some(-12),
            isrc: "USAAA2600001".into(),
        },
        hears: Hears {
            click: false,
            guide: false,
            tracks: Tracks::Only {
                groups: vec!["Keys".into(), "BGVs".into()],
            },
        },
        rigs: vec![SeatRig {
            seat: SeatId::new("guitar"),
            preset: PresetRef {
                library: "user".into(),
                path: path("Chains/Lead"),
            },
        }],
        show: ShowChoice::Busk,
        words: Words::LyricsAndTitles,
        capo: 2,
        count_in: Some(1),
        reference: "https://example.com/listen".into(),
        stems: vec![
            StemMix {
                stem: "Keys".into(),
                muted: true,
                trim_tenths_db: 0,
            },
            StemMix {
                stem: "BGVs".into(),
                muted: false,
                trim_tenths_db: -35,
            },
        ],
        timecode: Some("01:00:00:00".parse().expect("a timecode")),
        patches: vec![
            PatchOverride {
                track: "Keys".into(),
                channel: Some(3),
                bank: Some(130),
                program: 12,
            },
            PatchOverride {
                track: "Pads".into(),
                channel: None,
                bank: None,
                program: 0,
            },
        ],
        pad: Some(path("Pads/Warm")),
    };
    let text = setlist_to_text(&set);
    let heard = r#"crossfade-ms 250, fade-in-ms 20, fade-out-ms 1500, drive-tenths-db 10, other-drive 11, other-trim -28, other-ceiling -8, ceiling-tenths-db -12, trim-tenths-db -15, master-a "{\"name\":\"A\"}", master-b "{\"name\":\"B\"}", version-b true, isrc "USAAA2600001", click false, guide false, tracks ("Keys" "BGVs"), rigs ({seat guitar, library user, preset "Chains/Lead"})"#;
    let shown = r#"show busk, words lyrics-and-titles, capo 2, count-in 1, reference "https://example.com/listen", stems ({stem "Keys", muted true} {stem "BGVs", trim-tenths-db -35}), patches ({track "Keys", channel 3, bank 130, program 12} {track "Pads", program 0}), timecode "01:00:00:00", pad "Pads/Warm""#;
    let line = format!(r#"{{id 3, song drive-to-la, title "Drive To LA", {heard}, {shown}}}"#);
    assert!(text.contains(&line), "{text}");
    assert_eq!(setlist_from_text(&text).unwrap(), set);
    let at = text.lines().position(|one| one.contains(&line)).unwrap() as u32 + 1;
    for (field, wrong) in [
        ("show busk", "show disco"),
        ("words lyrics-and-titles", "words big"),
        (r#"tracks ("Keys" "BGVs")"#, "tracks some"),
        ("click false", "click no"),
        ("capo 2", "capo high"),
    ] {
        let why = setlist_from_text(&text.replace(field, wrong)).unwrap_err();
        assert!(why.line == at && matches!(why.problem, Problem::Expected { .. }), "{wrong}: {why}");
    }
    // Its rules hold on reading too.
    let high = setlist_from_text(&text.replace("capo 2", "capo 12")).unwrap_err();
    assert!(matches!(high.problem, Problem::Refused { .. }), "{high}");
}

#[test]
fn an_org_and_an_event_of_it_read_back_as_written() {
    let org = Org {
        id: OrgId("church".into()),
        name: "A Church".into(),
        admins: vec![PersonKey("sam-cole".into())],
        notes: String::new(),
    };
    let text = org_to_text(&org);
    assert!(text.contains("admins (sam-cole)\n"), "{text}");
    assert_eq!(org_from_text(&text).unwrap(), org);
    let weekly = Event {
        org: Some(org.id.clone()),
        ..Event::named("main", "Main")
    };
    assert_eq!(event_from_text(&event_to_text(&weekly)).unwrap(), weekly);
}
