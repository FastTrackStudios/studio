//! What every [`SetlistStore`] and every [`SetPerformer`] promises. A
//! store runs `setlist_conformance::suite!(<make an empty one>)` in a test
//! (the files in a fresh folder, the fake in memory); a performer runs
//! `setlist_conformance::suite!(performer <make one>)`, made over a store
//! holding setlist `sunday`: a section (entry 1), then two songs that are
//! here (entries 2 and 3).

use people::{Person, PersonKey, Team, TeamId};
use setlist::{
    Availability, Details, EntryId, NotHere, PerformAction, PerformError, Piece, SetPerformer, SetlistAction, SetlistError, SetlistId,
    SetlistStore, Setlists, Transition,
};
use song::{Library, LibraryAction, Song, SongId};
use song_key::Key;

pub mod everywhere;

fn id(text: &str) -> SetlistId {
    SetlistId(text.into())
}

fn put(store: &impl SetlistStore, song: Song) {
    store
        .change_library(LibraryAction::PutSong { song, folder: None })
        .expect("a song goes in");
}

/// An empty store given two songs and a setlist of both and a section.
fn sunday<S: SetlistStore>(new: impl Fn() -> S) -> S {
    let store = new();
    put(&store, Song::titled("Know Me"));
    put(
        &store,
        Song {
            session: None,
            ..Song::titled("Amazing Grace")
        },
    );
    store
        .execute(SetlistAction::CreateSetlist {
            id: id("sunday"),
            name: "Sunday".into(),
            details: Details::default(),
        })
        .expect("it's made");
    for piece in [
        Piece::Section { name: "Top Set".into() },
        Piece::song(SongId("know-me".into()), ""),
        Piece::song(SongId("amazing-grace".into()), ""),
    ] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece,
                at: None,
            })
            .expect("it's added");
    }
    store
}

/// Every action does what [`Setlists::apply`] says: what's read back is
/// the rule's answer, step by step.
pub fn it_keeps_what_the_rule_decides<S: SetlistStore>(new: impl Fn() -> S) {
    let store = sunday(&new);
    let steps = [
        SetlistAction::MoveEntry {
            setlist: id("sunday"),
            entry: EntryId(3),
            to: 0,
        },
        SetlistAction::SetEntryKey {
            setlist: id("sunday"),
            entry: EntryId(2),
            key: Some(Key::minor(4)),
        },
        SetlistAction::SetEntryTransition {
            setlist: id("sunday"),
            entry: EntryId(2),
            transition: Transition::Segue,
        },
        SetlistAction::SetEntryNotes {
            setlist: id("sunday"),
            entry: EntryId(1),
            notes: "Pad in E".into(),
        },
        SetlistAction::RenameSetlist {
            setlist: id("sunday"),
            name: "Sunday AM".into(),
        },
        SetlistAction::DuplicateSetlist {
            setlist: id("sunday"),
            id: id("next"),
            name: "Next Sunday".into(),
        },
        SetlistAction::RemoveEntry {
            setlist: id("next"),
            entry: EntryId(1),
        },
        SetlistAction::DeleteSetlist { setlist: id("sunday") },
    ];
    for step in steps {
        let expected: Setlists = store.setlists().apply(&step, &store.library()).expect("each step is allowed");
        store.execute(step.clone()).expect("each step is allowed");
        assert_eq!(store.setlists(), expected, "after {step:?}");
    }
}

/// What a date plans for a song, and a song named before the library has
/// it: kept as the rule decides, step by step.
pub fn it_keeps_a_songs_plan<S: SetlistStore>(new: impl Fn() -> S) {
    use setlist::{Hears, PresetRef, ShowChoice, Tracks, Words};
    let store = sunday(&new);
    let (setlist, entry) = (|| id("sunday"), EntryId(2));
    let guitar = || people::SeatId::new("guitar");
    let lead = PresetRef {
        library: "user".into(),
        path: song::RelativePath::new("Chains/Lead").expect("a path"),
    };
    let hears = Hears {
        click: true,
        guide: false,
        tracks: Tracks::Only {
            groups: vec!["Keys".into(), "BGVs".into()],
        },
    };
    let reference = SetlistAction::AddReferenceSong {
        setlist: setlist(),
        title: "Paper Boats".into(),
        artist: None,
        reference: "https://example.com/listen?v=1&t=2".into(),
        at: Some(1),
    };
    let steps = [
        SetlistAction::SetEntryTempo {
            setlist: setlist(),
            entry,
            tempo: Some(71.5),
        },
        SetlistAction::SetEntryHears {
            setlist: setlist(),
            entry,
            hears,
        },
        SetlistAction::SetEntryRig {
            setlist: setlist(),
            entry,
            seat: guitar(),
            preset: Some(lead),
        },
        SetlistAction::SetEntryShow {
            setlist: setlist(),
            entry,
            show: ShowChoice::Generated,
        },
        SetlistAction::SetEntryWords {
            setlist: setlist(),
            entry,
            words: Words::None,
        },
        SetlistAction::SetEntryCapo {
            setlist: setlist(),
            entry,
            capo: 3,
        },
        SetlistAction::SetEntryCountIn {
            setlist: setlist(),
            entry,
            bars: Some(0),
        },
        SetlistAction::SetEntryStems {
            setlist: setlist(),
            entry,
            stems: vec![setlist::StemMix {
                stem: "Keys".into(),
                muted: true,
                trim_tenths_db: -30,
            }],
        },
        SetlistAction::SetEntryTimecode {
            setlist: setlist(),
            entry,
            timecode: Some("03:00:00:00".parse().expect("a timecode")),
        },
        SetlistAction::SetEntryPatches {
            setlist: setlist(),
            entry,
            patches: vec![setlist::PatchOverride {
                track: "Keys".into(),
                channel: Some(2),
                bank: Some(128),
                program: 5,
            }],
        },
        SetlistAction::SetEntryPad {
            setlist: setlist(),
            entry,
            pad: song::RelativePath::new("Pads/Warm").ok(),
        },
        SetlistAction::SetEntryTransition {
            setlist: setlist(),
            entry,
            transition: Transition::Pad { fade_ms: 4_000 },
        },
        reference,
        SetlistAction::PublishSetlist {
            setlist: setlist(),
            note: String::new(),
            by: None,
            date: None,
        },
        SetlistAction::SetEntryRig {
            setlist: setlist(),
            entry,
            seat: guitar(),
            preset: None,
        },
    ];
    for step in steps {
        let expected: Setlists = store.setlists().apply(&step, &store.library()).expect("each step is allowed");
        store.execute(step.clone()).expect("each step is allowed");
        assert_eq!(store.setlists(), expected, "after {step:?}");
    }
    let resolved = store.resolve(setlist()).expect("it resolves");
    assert_eq!(resolved.setlist.entries[1].piece.title(), "Paper Boats");
    assert_eq!(resolved.availability[1], Availability::NotHere(NotHere::NotInLibrary));
}

/// A song named before the library has it is the song of that title once
/// there is one, never another whose title makes the same id.
pub fn it_finds_a_reference_by_its_title<S: SetlistStore>(new: impl Fn() -> S) {
    let store = sunday(&new);
    store
        .execute(SetlistAction::AddReferenceSong {
            setlist: id("sunday"),
            title: "愛 Love".into(),
            artist: None,
            reference: String::new(),
            at: Some(0),
        })
        .expect("it's added");
    let found = || store.resolve(id("sunday")).expect("it resolves").availability[0].clone();
    put(
        &store,
        Song {
            session: None,
            ..Song::titled("Love")
        },
    );
    // An id someone chose, as near the entry's as one can be.
    put(
        &store,
        Song {
            id: SongId("reference_love".into()),
            session: None,
            ..Song::titled("Another")
        },
    );
    assert_eq!(
        found(),
        Availability::NotHere(NotHere::NotInLibrary),
        "Love and Another are other songs"
    );
    let entrys = store
        .setlists()
        .get(&id("sunday"))
        .and_then(|set| set.entries[0].song().cloned())
        .expect("a song");
    let taken = LibraryAction::PutSong {
        song: Song {
            id: entrys,
            ..Song::titled("Another")
        },
        folder: None,
    };
    assert!(store.change_library(taken).is_err(), "no song takes a reference's id");
    let own = Song {
        id: SongId("ai-love".into()),
        session: None,
        ..Song::titled("愛 Love")
    };
    put(&store, own);
    assert_eq!(
        found(),
        Availability::NotHere(NotHere::NoSession),
        "this is it, with no session yet"
    );
}

/// Events, lineups, people and teams: kept as the rule decides, across
/// every step (a store keeps a seat changing hands, numbered guitars, one
/// person on several positions, a show order with an open set, a
/// recurring event and its occurrence).
pub fn it_keeps_events_lineups_and_people<S: SetlistStore>(new: impl Fn() -> S) {
    use setlist::{Date, Event, EventId, Holder, ItemKind, Lineup, Player, Position, Recurrence, Slot, SlotItem, Takes};
    let store = sunday(&new);
    let key = PersonKey::new;
    let lineup = Lineup {
        positions: vec![
            Position {
                number: 1,
                ..Position::held("guitar", "amy-north")
            },
            Position {
                number: 2,
                ..Position::held("guitar", "gus-fair")
            },
            Position {
                songs: vec![EntryId(3)],
                ..Position::held("sax", "gus-fair")
            },
            Position {
                holders: vec![
                    Holder {
                        person: key("lee-cho"),
                        from: Takes::Start,
                    },
                    Holder {
                        person: key("amy-north"),
                        from: Takes::At { entry: EntryId(3) },
                    },
                ],
                ..Position::held("keys", "lee-cho")
            },
        ],
        players: vec![Player {
            person: key("gus-fair"),
            monitor: "IEM 3".into(),
            notes: "Guitar 2, Sax".into(),
        }],
    };
    let mut steps: Vec<SetlistAction> = [("amy-north", "Amy North"), ("gus-fair", "Gus Fair"), ("lee-cho", "Lee Cho")]
        .into_iter()
        .map(|(k, n)| SetlistAction::PutPerson {
            person: Person::named(k, n),
        })
        .collect();
    steps.extend([
        SetlistAction::PutTeam {
            team: Team {
                id: TeamId::new("band"),
                name: "Band".into(),
                people: vec![key("amy-north").into()],
                notes: String::new(),
                org: None,
            },
        },
        SetlistAction::PutEvent {
            event: Event {
                monitors: vec!["IEM 3".into()],
                order: vec![Slot {
                    items: vec![
                        SlotItem::Set { setlist: id("sunday") },
                        SlotItem::Item {
                            item: ItemKind::Changeover,
                            title: "Switch over".into(),
                            length: None,
                        },
                        SlotItem::Open { name: "Band 2b".into() },
                    ],
                    ..Slot::default()
                }],
                ..Event::named("recital", "Recital")
            },
        },
        SetlistAction::SetLineup {
            setlist: id("sunday"),
            lineup,
        },
        SetlistAction::SetCrew {
            event: EventId("recital".into()),
            crew: Lineup {
                positions: vec![Position::held("foh", "lee-cho")],
                players: Vec::new(),
            },
        },
        SetlistAction::PutEvent {
            event: Event {
                recurs: Some(Recurrence { days: vec![0], size: 4 }),
                ..Event::named("weekly", "Weekly")
            },
        },
        SetlistAction::CreateOccurrence {
            event: EventId("weekly".into()),
            date: Date {
                year: 2027,
                month: 1,
                day: 3,
            },
        },
        SetlistAction::RemoveEntry {
            setlist: id("sunday"),
            entry: EntryId(3),
        },
        SetlistAction::RemoveTeam { team: TeamId::new("band") },
    ]);
    for step in steps {
        let expected: Setlists = store.setlists().apply(&step, &store.library()).expect("each step is allowed");
        store.execute(step.clone()).expect("each step is allowed");
        assert_eq!(store.setlists(), expected, "after {step:?}");
    }
    let held = store.setlists();
    // The sax, played only on the removed song, went with it: keys is now third.
    let keys = &held.get(&id("sunday")).expect("still there").details.lineup.positions[2];
    assert_eq!(keys.holders[1].from, Takes::Undecided, "the song it changed hands at is gone");
    assert_eq!(
        store.execute(SetlistAction::RemovePerson { person: key("lee-cho") }),
        Err(SetlistError::PersonInUse {
            person: key("lee-cho"),
            by: "setlist `sunday`".into()
        })
    );
}

/// A refused action changes nothing, and is refused for the rule's reason.
pub fn it_refuses_what_the_rule_refuses<S: SetlistStore>(new: impl Fn() -> S) {
    let store = sunday(&new);
    let before = (store.setlists(), store.library());
    let refusals = [
        (
            SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece: Piece::song(SongId("nope".into()), ""),
                at: None,
            },
            SetlistError::NoSuchSong {
                song: SongId("nope".into()),
            },
        ),
        (
            SetlistAction::CreateSetlist {
                id: id("sunday"),
                name: "x".into(),
                details: Details::default(),
            },
            SetlistError::SetlistTaken { setlist: id("sunday") },
        ),
        (
            SetlistAction::SetEntryKey {
                setlist: id("sunday"),
                entry: EntryId(1),
                key: None,
            },
            SetlistError::NotASong { entry: EntryId(1) },
        ),
        (
            SetlistAction::DeleteSetlist { setlist: id("gone") },
            SetlistError::NoSuchSetlist { setlist: id("gone") },
        ),
    ];
    for (action, why) in refusals {
        assert_eq!(store.execute(action), Err(why));
    }
    assert_eq!(
        store.change_library(LibraryAction::RemoveSong { id: SongId("nope".into()) }),
        Err(SetlistError::Song(song::SongError::NoSuchSong { id: SongId("nope".into()) }))
    );
    assert_eq!((store.setlists(), store.library()), before);
}

/// Putting a song in and taking it out does what [`Library::apply`] says.
pub fn it_keeps_the_library<S: SetlistStore>(new: impl Fn() -> S) {
    let store = new();
    assert_eq!(store.library(), Library::default());
    let song = Song {
        tempo: Some(72.0),
        key: Some(Key::major(4)),
        ..Song::titled("Know Me")
    };
    put(&store, song.clone());
    let placed = store.library().get(&song.id).cloned().expect("it's in");
    assert_eq!(placed.song, song);
    assert_eq!(placed.folder.as_str(), "Know Me");
    let changed = Song {
        tempo: Some(80.0),
        ..song.clone()
    };
    put(&store, changed.clone());
    assert_eq!(store.library().get(&song.id).map(|p| &p.song), Some(&changed));
    store
        .change_library(LibraryAction::RemoveSong { id: song.id.clone() })
        .expect("it comes out");
    assert!(store.library().is_empty());
}

/// Each entry says whether its song is here: a section isn't a song, a
/// song with no session has none, a song not in the library isn't there;
/// none of it stops the setlist resolving.
pub fn it_says_what_isnt_here<S: SetlistStore>(new: impl Fn() -> S) {
    let store = sunday(&new);
    store
        .change_library(LibraryAction::RemoveSong {
            id: SongId("amazing-grace".into()),
        })
        .expect("it comes out");
    let resolved = store.resolve(id("sunday")).expect("it resolves");
    assert_eq!(resolved.availability.len(), 3);
    assert_eq!(resolved.availability[0], Availability::NotASong);
    assert_eq!(resolved.availability[2], Availability::NotHere(NotHere::NotInLibrary));
    put(
        &store,
        Song {
            session: None,
            ..Song::titled("Amazing Grace")
        },
    );
    let resolved = store.resolve(id("sunday")).expect("it resolves");
    assert_eq!(resolved.availability[2], Availability::NotHere(NotHere::NoSession));
    assert_eq!(store.resolve(id("gone")), Err(SetlistError::NoSuchSetlist { setlist: id("gone") }));
}

/// Opening `sunday` starts at its first song (the section is stepped
/// over), next and previous move between its songs and stop at the ends,
/// go to a section is refused, closing closes; what's refused changes
/// nothing.
pub fn it_performs<P: SetPerformer>(new: impl Fn() -> P) {
    let performer = new();
    assert_eq!(performer.performance(), None);
    assert_eq!(performer.perform(PerformAction::NextSong), Err(PerformError::NothingOpen));
    assert_eq!(
        performer.perform(PerformAction::OpenSetlist {
            setlist: id("nope"),
            from: None
        }),
        Err(PerformError::Setlist(SetlistError::NoSuchSetlist { setlist: id("nope") }))
    );
    performer
        .perform(PerformAction::OpenSetlist {
            setlist: id("sunday"),
            from: None,
        })
        .expect("it opens");
    let current = || performer.performance().expect("open").current;
    assert_eq!(current(), EntryId(2));
    assert_eq!(performer.followed().map(|followed| followed.entry), Some(EntryId(2)));
    assert_eq!(performer.perform(PerformAction::PreviousSong), Err(PerformError::AtTheStart));
    performer.perform(PerformAction::NextSong).expect("a next song");
    assert_eq!(current(), EntryId(3));
    assert_eq!(performer.perform(PerformAction::NextSong), Err(PerformError::AtTheEnd));
    assert_eq!(
        performer.perform(PerformAction::GoToSong { entry: EntryId(1) }),
        Err(PerformError::NotASong { entry: EntryId(1) })
    );
    assert_eq!(current(), EntryId(3));
    performer
        .perform(PerformAction::GoToSong { entry: EntryId(2) })
        .expect("a song that's here");
    assert_eq!(current(), EntryId(2));
    performer.perform(PerformAction::CloseSetlist).expect("it closes");
    assert_eq!(performer.performance(), None);
    assert_eq!(performer.followed(), None);
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`: a store's with `suite!(<make one>)`, a performer's with
/// `suite!(performer <make one>)`.
#[macro_export]
macro_rules! suite {
    (performer $new:expr) => {
        /// The performer's promises (`setlist-conformance`).
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_performs() {
                $crate::it_performs($new);
            }
        }
    };
    ($new:expr) => {
        /// The setlist store's promises (`setlist-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_keeps_what_the_rule_decides() {
                $crate::it_keeps_what_the_rule_decides($new);
            }

            #[test]
            fn it_refuses_what_the_rule_refuses() {
                $crate::it_refuses_what_the_rule_refuses($new);
            }

            #[test]
            fn it_finds_a_reference_by_its_title() {
                $crate::it_finds_a_reference_by_its_title($new);
            }

            #[test]
            fn it_keeps_a_songs_plan() {
                $crate::it_keeps_a_songs_plan($new);
            }

            #[test]
            fn it_keeps_events_lineups_and_people() {
                $crate::it_keeps_events_lineups_and_people($new);
            }

            #[test]
            fn it_keeps_the_library() {
                $crate::it_keeps_the_library($new);
            }

            #[test]
            fn it_says_what_isnt_here() {
                $crate::it_says_what_isnt_here($new);
            }
        }
    };
}
