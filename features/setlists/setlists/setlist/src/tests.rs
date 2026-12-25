use alloc::{string::ToString, vec, vec::Vec};

use song::{Arrangement, Placed, RelativePath, Song};

use super::*;

fn id(text: &str) -> SetlistId {
    SetlistId(text.into())
}

fn song_id(text: &str) -> SongId {
    SongId(text.into())
}

fn library() -> Library {
    let path = |text: &str| RelativePath::new(text).unwrap();
    let live = Song {
        arrangements: vec![Arrangement {
            name: "Live".into(),
            session: path("Live"),
        }],
        ..Song::titled("Know Me")
    };
    Library::from_songs([
        Placed {
            folder: path("Know Me"),
            song: live,
        },
        Placed {
            folder: path("Drive To LA"),
            song: Song::titled("Drive To LA"),
        },
        Placed {
            folder: path("Sleeptalker"),
            song: Song::titled("Sleeptalker"),
        },
    ])
}

fn sunday() -> Setlists {
    let run = |state: Setlists, action: SetlistAction| state.apply(&action, &library()).unwrap();
    let state = run(
        Setlists::default(),
        SetlistAction::CreateSetlist {
            id: id("sunday"),
            name: "Sunday".into(),
            details: Details::default(),
        },
    );
    let add = |state, song: &str| {
        run(
            state,
            SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece: Piece::song(song_id(song), ""),
                at: None,
            },
        )
    };
    let state = add(state, "know-me");
    let state = add(state, "drive-to-la");
    add(state, "sleeptalker")
}

fn entries(state: &Setlists) -> Vec<u64> {
    state.get(&id("sunday")).unwrap().entries.iter().map(|entry| entry.id.0).collect()
}

fn refused(state: &Setlists, action: SetlistAction) -> SetlistError {
    state.apply(&action, &library()).unwrap_err()
}

// ── setlists ────────────────────────────────────────────────────────────

#[test]
fn creating_a_setlist_makes_it_empty() {
    let state = Setlists::default()
        .apply(
            &SetlistAction::CreateSetlist {
                id: id("recital"),
                name: "JT's Senior Recital".into(),
                details: Details {
                    kind: Kind::Show,
                    date: Some(Date {
                        year: 2026,
                        month: 12,
                        day: 6,
                    }),
                    venue: "Recital Hall".into(),
                    ..Details::default()
                },
            },
            &library(),
        )
        .unwrap();
    let made = state.get(&id("recital")).unwrap();
    assert_eq!(made.name, "JT's Senior Recital");
    assert_eq!(made.details.kind, Kind::Show);
    assert!(made.entries.is_empty());
}

#[test]
fn creating_is_refused_for_a_taken_id_a_bad_id_no_name_or_bad_details() {
    let state = sunday();
    let create = |id: &str, name: &str, details: Details| SetlistAction::CreateSetlist {
        id: SetlistId(id.into()),
        name: name.into(),
        details,
    };
    assert_eq!(
        refused(&state, create("sunday", "x", Details::default())),
        SetlistError::SetlistTaken { setlist: id("sunday") }
    );
    assert_eq!(
        refused(&state, create("a b", "x", Details::default())),
        SetlistError::NotAnId { id: "a b".into() }
    );
    assert_eq!(refused(&state, create("x", " ", Details::default())), SetlistError::NoName);
    let feb_30 = Date {
        year: 2026,
        month: 2,
        day: 30,
    };
    assert_eq!(
        refused(
            &state,
            create(
                "x",
                "x",
                Details {
                    date: Some(feb_30),
                    ..Details::default()
                }
            )
        ),
        SetlistError::NotADate { date: feb_30 }
    );
    let late = TimeOfDay { hour: 24, minute: 0 };
    assert_eq!(
        refused(
            &state,
            create(
                "x",
                "x",
                Details {
                    call: Some(late),
                    ..Details::default()
                }
            )
        ),
        SetlistError::NotATime { time: late }
    );
    assert_eq!(
        refused(
            &state,
            create(
                "x",
                "x",
                Details {
                    colour: Some(0x1_000_000),
                    ..Details::default()
                }
            )
        ),
        SetlistError::NotAColour { colour: 0x1_000_000 }
    );
    let of_event = Details {
        event: Some(EventId("main".into())),
        ..Details::default()
    };
    assert_eq!(
        refused(&state, create("x", "x", of_event)),
        SetlistError::NoSuchEvent {
            event: EventId("main".into())
        }
    );
}

#[test]
fn a_leap_day_is_a_day() {
    assert!(
        Date {
            year: 2028,
            month: 2,
            day: 29
        }
        .is_valid()
    );
    assert!(
        !Date {
            year: 2026,
            month: 2,
            day: 29
        }
        .is_valid()
    );
    assert!(
        !Date {
            year: 2100,
            month: 2,
            day: 29
        }
        .is_valid()
    );
    assert!(
        Date {
            year: 2000,
            month: 2,
            day: 29
        }
        .is_valid()
    );
    assert!(
        !Date {
            year: 2026,
            month: 13,
            day: 1
        }
        .is_valid()
    );
}

fn main_service() -> Event {
    Event {
        venue: VenueRef::named("Sanctuary"),
        starts: Some(TimeOfDay { hour: 10, minute: 30 }),
        call: Some(TimeOfDay { hour: 8, minute: 0 }),
        colour: Some(0x3366ff),
        recurs: Some(Recurrence { days: vec![0, 3], size: 5 }),
        ..Event::named("main", "Main Service")
    }
}

#[test]
fn a_recurring_events_meeting_takes_its_id_and_what_isnt_given_from_the_event() {
    let series = main_service();
    let state = Setlists::default()
        .apply(&SetlistAction::PutEvent { event: series.clone() }, &library())
        .unwrap();
    let date = Date {
        year: 2026,
        month: 12,
        day: 6,
    };
    let create = SetlistAction::CreateSetlist {
        id: id("ignored"),
        name: String::new(),
        details: Details {
            event: Some(series.id.clone()),
            date: Some(date),
            size: 4,
            ..Details::default()
        },
    };
    let state = state.apply(&create, &library()).unwrap();
    let made = state.get(&id("main_2026-12-06")).expect("the meeting's id");
    assert_eq!(made.name, "Main Service");
    assert_eq!(made.details.venue, "Sanctuary");
    assert_eq!(made.details.starts, series.starts);
    assert_eq!(made.details.event, Some(series.id.clone()), "a meeting links back");
    assert_eq!(made.details.size, 4, "what's given stays");
    assert!(
        state.event(&series.id).unwrap().order.is_empty(),
        "a recurring event has no show order"
    );
    let (events, setlists) = state.occurrences(&series.id);
    assert_eq!((events.len(), setlists.len()), (0, 1));
    // The same meeting again is the same setlist.
    assert_eq!(
        refused(&state, create),
        SetlistError::SetlistTaken {
            setlist: id("main_2026-12-06")
        }
    );
    let undated = SetlistAction::CreateSetlist {
        id: id("x"),
        name: "x".into(),
        details: Details {
            event: Some(series.id),
            ..Details::default()
        },
    };
    assert_eq!(refused(&state, undated), SetlistError::MeetingWithoutADate);
}

#[test]
fn renaming_and_setting_details() {
    let state = sunday()
        .apply(
            &SetlistAction::RenameSetlist {
                setlist: id("sunday"),
                name: "Sunday AM".into(),
            },
            &library(),
        )
        .unwrap();
    assert_eq!(state.get(&id("sunday")).unwrap().name, "Sunday AM");
    let details = Details {
        notes: "Communion".into(),
        size: 4,
        ..Details::default()
    };
    let state = state
        .apply(
            &SetlistAction::SetDetails {
                setlist: id("sunday"),
                details: details.clone(),
            },
            &library(),
        )
        .unwrap();
    assert_eq!(state.get(&id("sunday")).unwrap().details, details);
    assert_eq!(
        refused(
            &state,
            SetlistAction::RenameSetlist {
                setlist: id("sunday"),
                name: "".into()
            }
        ),
        SetlistError::NoName
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::RenameSetlist {
                setlist: id("nope"),
                name: "x".into()
            }
        ),
        SetlistError::NoSuchSetlist { setlist: id("nope") }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetDetails {
                setlist: id("sunday"),
                details: Details {
                    event: Some(EventId("gone".into())),
                    ..Details::default()
                }
            }
        ),
        SetlistError::NoSuchEvent {
            event: EventId("gone".into())
        }
    );
}

#[test]
fn deleting_a_setlist_takes_it_out() {
    let state = sunday()
        .apply(&SetlistAction::DeleteSetlist { setlist: id("sunday") }, &library())
        .unwrap();
    assert_eq!(state.setlists().count(), 0);
    assert_eq!(
        refused(&state, SetlistAction::DeleteSetlist { setlist: id("sunday") }),
        SetlistError::NoSuchSetlist { setlist: id("sunday") }
    );
}

#[test]
fn duplicating_copies_the_running_order_under_a_new_id() {
    let state = sunday()
        .apply(
            &SetlistAction::DuplicateSetlist {
                setlist: id("sunday"),
                id: id("next-sunday"),
                name: "Next Sunday".into(),
            },
            &library(),
        )
        .unwrap();
    let copy = state.get(&id("next-sunday")).unwrap();
    assert_eq!(copy.entries, state.get(&id("sunday")).unwrap().entries);
    assert_eq!(copy.details.from, Some(id("sunday")));
    assert_eq!(
        refused(
            &state,
            SetlistAction::DuplicateSetlist {
                setlist: id("sunday"),
                id: id("next-sunday"),
                name: "x".into()
            }
        ),
        SetlistError::SetlistTaken {
            setlist: id("next-sunday")
        }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::DuplicateSetlist {
                setlist: id("gone"),
                id: id("y"),
                name: "x".into()
            }
        ),
        SetlistError::NoSuchSetlist { setlist: id("gone") }
    );
}

// ── entries ─────────────────────────────────────────────────────────────

#[test]
fn adding_a_song_fills_its_title_from_the_library_and_numbers_it() {
    let state = sunday();
    let setlist = state.get(&id("sunday")).unwrap();
    assert_eq!(entries(&state), vec![1, 2, 3]);
    assert!(matches!(&setlist.entries[1].piece, Piece::Song { title, .. } if title == "Drive To LA"));
    let state = state
        .apply(
            &SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece: Piece::Section { name: "Act II".into() },
                at: Some(1),
            },
            &library(),
        )
        .unwrap();
    assert_eq!(entries(&state), vec![1, 4, 2, 3]);
}

#[test]
fn adding_is_refused_for_a_song_not_in_the_library_a_bad_arrangement_or_past_the_end() {
    let state = sunday();
    let add = |piece, at| SetlistAction::AddEntry {
        setlist: id("sunday"),
        piece,
        at,
    };
    assert_eq!(
        refused(&state, add(Piece::song(song_id("nope"), ""), None)),
        SetlistError::NoSuchSong { song: song_id("nope") }
    );
    let acoustic = Piece::Song {
        song: song_id("know-me"),
        title: String::new(),
        artist: None,
        arrangement: Some("Acoustic".into()),
        key: None,
        tempo: None,
        part: None,
        plan: SongPlan::default(),
    };
    assert!(matches!(
        refused(&state, add(acoustic, None)),
        SetlistError::Song(SongError::NoSuchArrangement { .. })
    ));
    assert_eq!(
        refused(&state, add(Piece::Section { name: "x".into() }, Some(4))),
        SetlistError::PastTheEnd { at: 4, len: 3 }
    );
    assert_eq!(
        refused(&state, add(Piece::Section { name: " ".into() }, None)),
        SetlistError::NoName
    );
    let long = Piece::Item {
        item: ItemKind::Break,
        title: "Break".into(),
        length: Some(-1.0),
    };
    assert_eq!(refused(&state, add(long, None)), SetlistError::NotALength { seconds: -1.0 });
    let fast = Piece::Song {
        song: song_id("know-me"),
        title: String::new(),
        artist: None,
        arrangement: None,
        key: None,
        tempo: Some(1000.0),
        part: None,
        plan: SongPlan::default(),
    };
    assert_eq!(refused(&state, add(fast, None)), SetlistError::NotATempo { bpm: 1000.0 });
}

#[test]
fn removing_an_entry() {
    let state = sunday()
        .apply(
            &SetlistAction::RemoveEntry {
                setlist: id("sunday"),
                entry: EntryId(2),
            },
            &library(),
        )
        .unwrap();
    assert_eq!(entries(&state), vec![1, 3]);
    assert_eq!(
        refused(
            &state,
            SetlistAction::RemoveEntry {
                setlist: id("sunday"),
                entry: EntryId(2)
            }
        ),
        SetlistError::NoSuchEntry {
            setlist: id("sunday"),
            entry: EntryId(2)
        }
    );
}

#[test]
fn moving_an_entry() {
    let move_to = |entry, to| SetlistAction::MoveEntry {
        setlist: id("sunday"),
        entry: EntryId(entry),
        to,
    };
    let state = sunday().apply(&move_to(3, 0), &library()).unwrap();
    assert_eq!(entries(&state), vec![3, 1, 2]);
    let state = state.apply(&move_to(3, 2), &library()).unwrap();
    assert_eq!(entries(&state), vec![1, 2, 3]);
    assert_eq!(refused(&state, move_to(1, 3)), SetlistError::PastTheEnd { at: 3, len: 3 });
    assert_eq!(
        refused(&state, move_to(9, 0)),
        SetlistError::NoSuchEntry {
            setlist: id("sunday"),
            entry: EntryId(9)
        }
    );
}

#[test]
fn an_entry_s_key_arrangement_notes_colour_and_transition() {
    let run = |state: Setlists, action| state.apply(&action, &library()).unwrap();
    let setlist = || id("sunday");
    let entry = EntryId(1);
    let e = Key::minor(4);
    let state = run(
        sunday(),
        SetlistAction::SetEntryKey {
            setlist: setlist(),
            entry,
            key: Some(e),
        },
    );
    let state = run(
        state,
        SetlistAction::SetEntryArrangement {
            setlist: setlist(),
            entry,
            arrangement: Some("Live".into()),
        },
    );
    let state = run(
        state,
        SetlistAction::SetEntryNotes {
            setlist: setlist(),
            entry,
            notes: "Capo 2".into(),
        },
    );
    let state = run(
        state,
        SetlistAction::SetEntryColour {
            setlist: setlist(),
            entry,
            colour: Some(0xff0000),
        },
    );
    let state = run(
        state,
        SetlistAction::SetEntryTransition {
            setlist: setlist(),
            entry,
            transition: Transition::Segue,
        },
    );
    let first = &state.get(&setlist()).unwrap().entries[0];
    assert!(matches!(&first.piece, Piece::Song { key: Some(k), arrangement: Some(a), .. } if *k == e && a == "Live"));
    assert_eq!(first.notes, "Capo 2");
    assert_eq!(first.colour, Some(0xff0000));
    assert_eq!(first.transition, Transition::Segue);
    // None goes back to the song's own.
    let state = run(
        state,
        SetlistAction::SetEntryKey {
            setlist: setlist(),
            entry,
            key: None,
        },
    );
    assert!(matches!(
        &state.get(&setlist()).unwrap().entries[0].piece,
        Piece::Song { key: None, .. }
    ));
}

#[test]
fn an_entry_change_is_refused_where_it_cant_be() {
    let state = sunday()
        .apply(
            &SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece: Piece::Section { name: "Act II".into() },
                at: None,
            },
            &library(),
        )
        .unwrap();
    let section = EntryId(4);
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetEntryKey {
                setlist: id("sunday"),
                entry: section,
                key: Some(Key::major(0))
            }
        ),
        SetlistError::NotASong { entry: section }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetEntryKey {
                setlist: id("sunday"),
                entry: EntryId(1),
                key: Some(Key::major(12))
            }
        ),
        SetlistError::NoSuchRoot { root: 12 }
    );
    assert!(matches!(
        refused(
            &state,
            SetlistAction::SetEntryArrangement {
                setlist: id("sunday"),
                entry: EntryId(2),
                arrangement: Some("Live".into())
            }
        ),
        SetlistError::Song(SongError::NoSuchArrangement { .. })
    ));
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetEntryColour {
                setlist: id("sunday"),
                entry: EntryId(1),
                colour: Some(u32::MAX)
            }
        ),
        SetlistError::NotAColour { colour: u32::MAX }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetEntryNotes {
                setlist: id("sunday"),
                entry: EntryId(9),
                notes: "x".into()
            }
        ),
        SetlistError::NoSuchEntry {
            setlist: id("sunday"),
            entry: EntryId(9)
        }
    );
}

#[test]
fn putting_and_removing_a_recurring_event() {
    let series = Event {
        recurs: Some(Recurrence { days: vec![3], size: 0 }),
        ..Event::named("youth", "Youth Night")
    };
    let state = Setlists::default()
        .apply(&SetlistAction::PutEvent { event: series.clone() }, &library())
        .unwrap();
    assert_eq!(state.event(&series.id), Some(&series));
    let bad_day = Event {
        recurs: Some(Recurrence { days: vec![7], size: 0 }),
        ..series.clone()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: bad_day }),
        SetlistError::NotAWeekday { day: 7 }
    );
    let state = state
        .apply(&SetlistAction::RemoveEvent { event: series.id.clone() }, &library())
        .unwrap();
    assert_eq!(state.events().count(), 0);
    assert_eq!(
        refused(&state, SetlistAction::RemoveEvent { event: series.id.clone() }),
        SetlistError::NoSuchEvent { event: series.id }
    );
}

mod events;
mod publish;

// ── performing ──────────────────────────────────────────────────────────

/// Sunday with a section first, and its second song not on this disk.
fn resolved() -> Resolved {
    let state = sunday()
        .apply(
            &SetlistAction::AddEntry {
                setlist: id("sunday"),
                piece: Piece::Section { name: "Top Set".into() },
                at: Some(0),
            },
            &library(),
        )
        .unwrap();
    let here = |folder: &str| Availability::Here {
        folder: folder.into(),
        chart: None,
        length: Some(1.0),
        key: None,
    };
    Resolved {
        setlist: state.get(&id("sunday")).unwrap().clone(),
        availability: vec![
            Availability::NotASong,
            here("/songs/Know Me"),
            Availability::NotHere(NotHere::Missing {
                folder: "/songs/Drive To LA".into(),
            }),
            here("/songs/Sleeptalker"),
        ],
    }
}

fn open() -> Stage {
    Stage::default()
        .apply(
            &PerformAction::OpenSetlist {
                setlist: id("sunday"),
                from: None,
            },
            Some(&resolved()),
        )
        .unwrap()
}

fn current(stage: &Stage) -> u64 {
    stage.performance.as_ref().unwrap().current.0
}

#[test]
fn opening_a_setlist_starts_at_its_first_song_that_is_here() {
    let stage = open();
    let performance = stage.performance.as_ref().unwrap();
    assert_eq!(performance.current, EntryId(1));
    assert_eq!(performance.playable, vec![EntryId(1), EntryId(3)]);
    assert_eq!(performance.next(), Some(EntryId(3)), "the missing song is stepped over");
}

#[test]
fn opening_is_refused_for_another_setlist_an_entry_that_cant_play_or_nothing_to_play() {
    let open_at = |from| {
        Stage::default().apply(
            &PerformAction::OpenSetlist {
                setlist: id("sunday"),
                from,
            },
            Some(&resolved()),
        )
    };
    assert_eq!(current(&open_at(Some(EntryId(3))).unwrap()), 3);
    assert_eq!(open_at(Some(EntryId(4))), Err(PerformError::NotASong { entry: EntryId(4) }));
    assert!(matches!(
        open_at(Some(EntryId(2))),
        Err(PerformError::NotHere { entry: EntryId(2), .. })
    ));
    assert_eq!(open_at(Some(EntryId(9))), Err(PerformError::NoSuchEntry { entry: EntryId(9) }));
    assert_eq!(
        Stage::default().apply(
            &PerformAction::OpenSetlist {
                setlist: id("other"),
                from: None
            },
            Some(&resolved())
        ),
        Err(PerformError::Setlist(SetlistError::NoSuchSetlist { setlist: id("other") }))
    );
    let mut nothing = resolved();
    nothing.availability = vec![
        Availability::NotASong,
        Availability::NotHere(NotHere::NoSession),
        Availability::NotHere(NotHere::NotInLibrary),
        Availability::NotHere(NotHere::NoSession),
    ];
    assert_eq!(
        Stage::default().apply(
            &PerformAction::OpenSetlist {
                setlist: id("sunday"),
                from: None
            },
            Some(&nothing)
        ),
        Err(PerformError::NothingToPlay { setlist: id("sunday") })
    );
}

#[test]
fn next_and_previous_step_through_what_can_play_and_stop_at_the_ends() {
    let stage = open();
    assert_eq!(stage.apply(&PerformAction::PreviousSong, None), Err(PerformError::AtTheStart));
    let stage = stage.apply(&PerformAction::NextSong, None).unwrap();
    assert_eq!(current(&stage), 3);
    assert_eq!(stage.apply(&PerformAction::NextSong, None), Err(PerformError::AtTheEnd));
    let stage = stage.apply(&PerformAction::PreviousSong, None).unwrap();
    assert_eq!(current(&stage), 1);
}

#[test]
fn going_to_a_song() {
    let stage = open()
        .apply(&PerformAction::GoToSong { entry: EntryId(3) }, Some(&resolved()))
        .unwrap();
    assert_eq!(current(&stage), 3);
    let go = |entry| stage.apply(&PerformAction::GoToSong { entry: EntryId(entry) }, Some(&resolved()));
    assert_eq!(go(4), Err(PerformError::NotASong { entry: EntryId(4) }));
    assert!(matches!(
        go(2),
        Err(PerformError::NotHere {
            entry: EntryId(2),
            why: NotHere::Missing { .. }
        })
    ));
    assert_eq!(go(9), Err(PerformError::NoSuchEntry { entry: EntryId(9) }));
}

#[test]
fn roll_on_and_hearing_are_kept_across_reopening() {
    let stage = open().apply(&PerformAction::SetLive { on: true }, None).unwrap();
    let stage = stage.apply(&PerformAction::Hear { by: Hearing::Reference }, None).unwrap();
    let performance = stage.performance.as_ref().unwrap();
    assert!(performance.live);
    assert_eq!(performance.hearing, Hearing::Reference);
    let again = stage
        .apply(
            &PerformAction::OpenSetlist {
                setlist: id("sunday"),
                from: None,
            },
            Some(&resolved()),
        )
        .unwrap();
    assert!(again.performance.as_ref().unwrap().live);
    assert_eq!(
        again.performance.as_ref().unwrap().hearing,
        Hearing::Reference,
        "reference mode kept"
    );
}

#[test]
fn a_setlist_saved_in_reference_mode_opens_in_it() {
    assert_eq!(open().performance.unwrap().hearing, Hearing::Stems);
    let mut saved = resolved();
    saved.setlist.details.hear = Hearing::Reference;
    let stage = Stage::default()
        .apply(
            &PerformAction::OpenSetlist {
                setlist: id("sunday"),
                from: None,
            },
            Some(&saved),
        )
        .unwrap();
    assert_eq!(stage.performance.as_ref().unwrap().hearing, Hearing::Reference);
    let json: PerformAction = serde_json::from_str(r#"{"action": "hear", "by": "reference"}"#).unwrap();
    assert_eq!(
        stage
            .apply(&PerformAction::Hear { by: Hearing::Stems }, None)
            .unwrap()
            .performance
            .unwrap()
            .hearing,
        Hearing::Stems
    );
    assert_eq!(json, PerformAction::Hear { by: Hearing::Reference });
}

#[test]
fn everything_but_opening_is_refused_with_nothing_open() {
    for action in [
        PerformAction::CloseSetlist,
        PerformAction::PlaySetlist,
        PerformAction::StopSetlist,
        PerformAction::NextSong,
        PerformAction::PreviousSong,
        PerformAction::GoToSong { entry: EntryId(1) },
        PerformAction::SetLive { on: true },
        PerformAction::Hear { by: Hearing::Stems },
    ] {
        assert_eq!(Stage::default().apply(&action, None), Err(PerformError::NothingOpen), "{action:?}");
    }
    assert_eq!(open().apply(&PerformAction::CloseSetlist, None), Ok(Stage::default()));
}

#[test]
fn a_changed_setlist_keeps_its_current_song_or_moves_on_to_the_next_that_can_play() {
    let performance = open().performance.unwrap();
    // The current song's folder goes missing: the next one here is current.
    let mut changed = resolved();
    changed.availability[1] = Availability::NotHere(NotHere::Missing { folder: "x".into() });
    let followed = performance.follow(&changed).unwrap();
    assert_eq!(followed.current, EntryId(3));
    assert_eq!(followed.playable, vec![EntryId(3)]);
    // Still here: kept.
    assert_eq!(performance.follow(&resolved()).unwrap().current, EntryId(1));
    // Nothing left to play.
    changed.availability[3] = Availability::NotHere(NotHere::NoSession);
    assert_eq!(performance.follow(&changed), None);
}

#[test]
fn every_action_is_in_the_schemas() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in [
        "create_setlist",
        "rename_setlist",
        "set_details",
        "delete_setlist",
        "duplicate_setlist",
        "add_entry",
        "remove_entry",
        "move_entry",
        "set_entry_key",
        "set_entry_arrangement",
        "set_entry_notes",
        "set_entry_colour",
        "set_entry_transition",
        "set_lineup",
        "put_event",
        "create_occurrence",
        "remove_event",
        "add_slot",
        "remove_slot",
        "place_setlist",
        "unplace_setlist",
        "set_crew",
        "put_person",
        "remove_person",
        "put_team",
        "remove_team",
        "publish_setlist",
    ] {
        assert!(schema.contains(name), "{name}");
    }
    let schema = serde_json::to_string(&perform_schema()).unwrap();
    for name in [
        "open_setlist",
        "close_setlist",
        "play_setlist",
        "stop_setlist",
        "next_song",
        "previous_song",
        "go_to_song",
        "set_live",
        "hear",
    ] {
        assert!(schema.contains(name), "{name}");
    }
}

#[test]
fn an_action_as_json() {
    let action: SetlistAction = serde_json::from_str(r#"{"action": "move_entry", "setlist": "sunday", "entry": 3, "to": 0}"#).unwrap();
    assert_eq!(
        action,
        SetlistAction::MoveEntry {
            setlist: id("sunday"),
            entry: EntryId(3),
            to: 0
        }
    );
    assert_eq!(SetlistError::NoName.to_string(), "it needs a name");
}

#[test]
fn a_lineup_changed_on_two_devices_has_what_both_did() {
    use crate::lineup::{Lineup, Position};
    let of = |positions: &[(&str, &str)]| Lineup {
        positions: positions.iter().map(|(seat, person)| Position::held(seat, person)).collect(),
        players: Vec::new(),
    };
    let from = of(&[("drums", "ann"), ("bass", "bo"), ("keys", "cy")]);
    // There: another on bass, and a guitar. Here: another on drums, and no keys.
    let now = of(&[("drums", "ann"), ("bass", "di"), ("keys", "cy"), ("guitar", "ed")]);
    let to = of(&[("drums", "fay"), ("bass", "bo")]);
    assert_eq!(now.changed(&from, &to), of(&[("drums", "fay"), ("bass", "di"), ("guitar", "ed")]));
    assert_eq!(from.changed(&from, &to), to, "as it is here, when nobody else changed it");
    assert_eq!(now.changed(&from, &from), now);
}
