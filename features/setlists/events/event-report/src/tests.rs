//! The four views of an invented recital: two slots, two bands in the
//! first (a switch over between), one band and an open set in the second;
//! a drummer in every band, two numbered guitars, a guitarist on acoustic
//! and sax for one song each, keys changing hands at song 3, and keys
//! handed over at a song not decided yet.

use people::{Person, PersonKey};
use setlist::{
    Date, Details, Entry, EntryId, Event, EventId, EventReport, Holder, ItemKind, Lineup, Piece, Player, Position, Setlist, SetlistAction,
    SetlistId, Setlists, Slot, SlotItem, Takes, TimeOfDay, Transition,
};

use super::*;

fn key(text: &str) -> PersonKey {
    PersonKey::new(text)
}

fn at(hour: u8, minute: u8) -> Option<TimeOfDay> {
    Some(TimeOfDay { hour, minute })
}

fn set(id: &str, name: &str, songs: &[&str], lineup: Lineup) -> Setlist {
    Setlist {
        id: SetlistId(id.into()),
        name: name.into(),
        details: Details {
            event: Some(EventId("recital".into())),
            lineup,
            ..Details::default()
        },
        entries: songs
            .iter()
            .enumerate()
            .map(|(at, title)| Entry {
                id: EntryId(at as u64 + 1),
                piece: Piece::song(song::SongId(title.to_lowercase().replace(' ', "-")), title),
                notes: String::new(),
                colour: None,
                transition: Transition::Stop,
            })
            .collect(),
    }
}

fn player(person: &str, monitor: &str, notes: &str) -> Player {
    Player {
        person: key(person),
        monitor: monitor.into(),
        notes: notes.into(),
    }
}

fn numbered(seat: &str, number: u8, person: &str) -> Position {
    Position {
        number,
        ..Position::held(seat, person)
    }
}

fn on(seat: &str, person: &str, songs: &[u64]) -> Position {
    Position {
        songs: songs.iter().map(|id| EntryId(*id)).collect(),
        ..Position::held(seat, person)
    }
}

fn handed(seat: &str, first: &str, then: &str, from: Takes) -> Position {
    Position {
        holders: vec![
            Holder {
                person: key(first),
                from: Takes::Start,
            },
            Holder { person: key(then), from },
        ],
        ..Position::held(seat, first)
    }
}

fn recital() -> Setlists {
    let people = [
        ("amy-north", "Amy North"),
        ("max-ruiz", "Max Ruiz"),
        ("jo-park", "Jo Park"),
        ("lee-cho", "Lee Cho"),
        ("gus-fair", "Gus Fair"),
        ("rae-lund", "Rae Lund"),
        ("kim-ode", "Kim Ode"),
        ("tess-vale", "Tess Vale"),
        ("ollie-sand", "Ollie Sand"),
    ]
    .map(|(k, n)| Person::named(k, n));
    let band_1a = Lineup {
        positions: vec![
            Position::held("vocals", "amy-north"),
            Position::held("drums", "max-ruiz"),
            numbered("guitar", 1, "jo-park"),
            numbered("guitar", 2, "lee-cho"),
            on("acoustic-guitar", "lee-cho", &[2]),
            on("sax", "lee-cho", &[3]),
            Position::held("bass", "rae-lund"),
            handed("keys", "gus-fair", "kim-ode", Takes::At { entry: EntryId(3) }),
            on("bgv", "rae-lund", &[1, 3]),
        ],
        players: vec![
            player("amy-north", "IEM 1", ""),
            player("max-ruiz", "Drums", ""),
            player("jo-park", "IEM 2", ""),
            player("lee-cho", "IEM 3", ""),
            player("rae-lund", "AUX 1", "Wedge"),
            player("gus-fair", "IEM 4", ""),
            player("kim-ode", "IEM 4", ""),
        ],
    };
    let band_1b = Lineup {
        positions: vec![
            Position::held("vocals", "kim-ode"),
            Position::held("drums", "max-ruiz"),
            Position::held("bass", "jo-park"),
        ],
        players: vec![player("kim-ode", "IEM 1", ""), player("max-ruiz", "Drums", "")],
    };
    let band_2a = Lineup {
        positions: vec![
            Position::held("vocals", "rae-lund"),
            Position::held("drums", "max-ruiz"),
            handed("keys", "gus-fair", "amy-north", Takes::Undecided),
        ],
        players: vec![player("max-ruiz", "Drums", "")],
    };
    let event = Event {
        date: Some(Date {
            year: 2027,
            month: 5,
            day: 1,
        }),
        call: at(17, 0),
        starts: at(18, 30),
        venue: setlist::VenueRef::named("Hall B"),
        tech: "Spare DI at stage left".into(),
        crew: Lineup {
            positions: vec![
                Position::held("foh", "tess-vale"),
                Position::held("lights", "ollie-sand"),
                Position {
                    holders: vec![],
                    ..Position::held("video", "x")
                },
            ],
            players: Vec::new(),
        },
        order: vec![
            Slot {
                starts: at(18, 30),
                ends: at(19, 0),
                items: vec![
                    SlotItem::Set {
                        setlist: SetlistId("band-1a".into()),
                    },
                    SlotItem::Item {
                        item: ItemKind::Changeover,
                        title: "Switch over".into(),
                        length: None,
                    },
                    SlotItem::Set {
                        setlist: SetlistId("band-1b".into()),
                    },
                ],
                notes: String::new(),
            },
            Slot {
                starts: at(19, 0),
                ends: at(19, 30),
                items: vec![
                    SlotItem::Set {
                        setlist: SetlistId("band-2a".into()),
                    },
                    SlotItem::Open { name: "Band 2b".into() },
                ],
                notes: String::new(),
            },
        ],
        ..Event::named("recital", "Spring Recital")
    };
    Setlists::from_parts(
        [
            set("band-1a", "Band 1a", &["Paper Boats", "Slow River", "Neon Hills"], band_1a),
            set("band-1b", "Band 1b", &["Glass Town", "Low Tide"], band_1b),
            set("band-2a", "Band 2a", &["Late Bus", "Iron Kite"], band_2a),
        ],
        [event],
    )
    .with_people(people, [])
}

fn text(which: EventReport) -> String {
    report(&recital(), &EventId("recital".into()), &which).unwrap().text()
}

#[test]
fn the_tech_sheet_shows_every_assignment_and_each_hand_over() {
    let sheet = text(EventReport::TechSheet);
    assert_eq!(sheet, include_str!("tech-sheet.txt"));
}

#[test]
fn the_show_order_lists_times_bands_people_and_songs() {
    let order = text(EventReport::ShowOrder);
    for line in [
        "18:30–19:00",
        "  Band 1a",
        "    Lee Cho    Guitar 2, Acoustic (song 2), Sax (song 3)",
        "      1. Paper Boats  [BGV: Rae Lund]",
        "      2. Slow River  [Acoustic: Lee Cho]",
        "      3. Neon Hills  [Sax: Lee Cho; BGV: Rae Lund; Keys: Kim Ode takes over from Gus Fair]",
        "  — Switch over —",
        "  Band 1b",
        "19:00–19:30",
        "  Band 2b: to be announced",
    ] {
        assert!(order.contains(line), "missing `{line}` in:\n{order}");
    }
}

#[test]
fn the_teams_view_has_the_crew_and_each_sets_band_and_vocals() {
    let teams = text(EventReport::Teams);
    for line in [
        "Tech\n  FOH     Tess Vale",
        "Band 1a · 18:30–19:00\n  Vocals\n    Vocals  Amy North\n    BGV     Rae Lund (songs 1, 3)\n  Band",
        "    Keys      Gus Fair (songs 1, 2; to Kim at song 3), Kim Ode (song 3; from Gus at song 3)",
        "    Guitar 1  Jo Park",
        "    Guitar 2  Lee Cho",
    ] {
        assert!(teams.contains(line), "missing `{line}` in:\n{teams}");
    }
}

#[test]
fn one_persons_schedule_crosses_every_set_they_are_in() {
    let max = text(EventReport::Schedule { person: key("max-ruiz") });
    assert_eq!(max.matches("Drums · Drums").count(), 3, "{max}");
    let kim = text(EventReport::Schedule { person: key("kim-ode") });
    assert!(
        kim.contains("18:30–19:00 · Band 1a · Keys (song 3; from Gus at song 3) · IEM 4\n    song 3, Neon Hills\n"),
        "{kim}"
    );
    assert!(kim.contains("18:30–19:00 · Band 1b · Vocals · IEM 1"), "{kim}");
    let tess = text(EventReport::Schedule { person: key("tess-vale") });
    assert!(tess.contains("Crew · FOH"), "{tess}");
    let nobody = report(
        &recital(),
        &EventId("recital".into()),
        &EventReport::Schedule { person: key("nobody") },
    );
    assert_eq!(nobody, Err(people::PeopleError::NoSuchPerson { person: key("nobody") }.into()));
    let no_event = report(&recital(), &EventId("gone".into()), &EventReport::Teams);
    assert_eq!(
        no_event,
        Err(SetlistError::NoSuchEvent {
            event: EventId("gone".into())
        })
    );
}

#[test]
fn a_report_is_data_a_screen_can_draw() {
    let Report::TechSheet(sheet) = report(&recital(), &EventId("recital".into()), &EventReport::TechSheet).unwrap() else {
        panic!("a tech sheet");
    };
    assert_eq!(sheet.groups.len(), 3);
    assert_eq!(sheet.open, ["Band 2b"]);
    let json = serde_json::to_value(Report::TechSheet(sheet)).unwrap();
    assert_eq!(json["report"], "tech_sheet");
}

#[test]
fn what_a_date_plans_for_a_song_is_told_when_it_changes() {
    use setlist::{Hears, PresetRef, ShowChoice, Words};
    let band = SetlistId("band-1a".into());
    let run = |state: Setlists, action: SetlistAction| {
        state
            .apply(&action, &song::Library::default())
            .unwrap_or_else(|why| panic!("{action:?}: {why}"))
    };
    let (setlist, entry) = (|| band.clone(), EntryId(1));
    let publish = SetlistAction::PublishSetlist {
        setlist: setlist(),
        note: String::new(),
        by: None,
        date: None,
    };
    let lead = PresetRef {
        library: "user".into(),
        path: song::RelativePath::new("Chains/Lead").unwrap(),
    };
    let guitar = SetlistAction::SetEntryRig {
        setlist: setlist(),
        entry,
        seat: people::SeatId::new("guitar"),
        preset: Some(lead),
    };
    let (show, words) = (ShowChoice::Busk, Words::None);
    let state = [
        publish,
        SetlistAction::SetEntryHears {
            setlist: setlist(),
            entry,
            hears: Hears::NOTHING,
        },
        guitar,
        SetlistAction::SetEntryShow {
            setlist: setlist(),
            entry,
            show,
        },
        SetlistAction::SetEntryWords {
            setlist: setlist(),
            entry,
            words,
        },
        SetlistAction::SetEntryCapo {
            setlist: setlist(),
            entry,
            capo: 2,
        },
        SetlistAction::SetEntryCountIn {
            setlist: setlist(),
            entry,
            bars: Some(1),
        },
    ]
    .into_iter()
    .fold(recital(), run);
    let since = changes(&state, &band, None, None).unwrap();
    let said: Vec<&str> = since.changes.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        said,
        [
            "Paper Boats: click on → off",
            "Paper Boats: guide on → off",
            "Paper Boats: tracks all → none",
            "Paper Boats: rigs the song's → Guitar on Chains/Lead (user)",
            "Paper Boats: lights the song's → by hand",
            "Paper Boats: words lyrics → none",
            "Paper Boats: capo none → 2",
            "Paper Boats: count-in the song's → 1 bar",
        ]
    );
    // The same path in another library is another rig.
    let publish = SetlistAction::PublishSetlist {
        setlist: setlist(),
        note: String::new(),
        by: None,
        date: None,
    };
    let bands = SetlistAction::SetEntryRig {
        setlist: setlist(),
        entry,
        seat: people::SeatId::new("guitar"),
        preset: Some(PresetRef {
            library: "band".into(),
            path: song::RelativePath::new("Chains/Lead").unwrap(),
        }),
    };
    let state = [publish, bands].into_iter().fold(state, run);
    let since = changes(&state, &band, None, None).unwrap();
    assert_eq!(
        since.changes.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["Paper Boats: rigs Guitar on Chains/Lead (user) → Guitar on Chains/Lead (band)"]
    );
}

#[test]
fn the_changes_since_a_publish_are_what_the_band_is_told() {
    let library = song::Library::default();
    let band = SetlistId("band-1a".into());
    let run = |state: Setlists, action: SetlistAction| state.apply(&action, &library).unwrap_or_else(|why| panic!("{action:?}: {why}"));
    let publish = |note: &str| SetlistAction::PublishSetlist {
        setlist: band.clone(),
        note: note.into(),
        by: Some(key("tess-vale")),
        date: None,
    };
    let state = run(recital(), publish("First draft"));
    assert_eq!(changes(&state, &band, None, None).unwrap().changes, [], "nothing since");

    let mut lineup = state.get(&band).unwrap().details.lineup.clone();
    lineup.positions.retain(|p| p.seat.0 != "keys");
    lineup
        .positions
        .push(handed("keys", "gus-fair", "kim-ode", Takes::At { entry: EntryId(2) }));
    lineup.players.iter_mut().find(|p| p.person == key("lee-cho")).unwrap().monitor = "IEM 5".into();
    let state = run(
        state,
        SetlistAction::SetLineup {
            setlist: band.clone(),
            lineup,
        },
    );
    let state = run(
        state,
        SetlistAction::MoveEntry {
            setlist: band.clone(),
            entry: EntryId(3),
            to: 0,
        },
    );
    let state = run(
        state,
        SetlistAction::SetEntryNotes {
            setlist: band.clone(),
            entry: EntryId(1),
            notes: "Count in".into(),
        },
    );
    let state = run(
        state,
        SetlistAction::RemoveEntry {
            setlist: band.clone(),
            entry: EntryId(2),
        },
    );

    let since = changes(&state, &band, None, None).unwrap();
    let said: Vec<&str> = since.changes.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(
        said,
        [
            "Removed song 2, Slow River",
            "Moved song 1, Neon Hills",
            "Paper Boats: notes not set → “Count in”",
            "Acoustic: taken out (was Lee Cho)",
            "Keys: Gus Fair, then Kim Ode at song 3 → Gus Fair, then Kim Ode (song not set)",
            "Lee Cho's monitor: IEM 3 → IEM 5",
        ],
        "{}",
        since.text()
    );

    let state = run(state, publish("Shorter set"));
    let sent = changes(&state, &band, Some(1), Some(2)).unwrap();
    assert_eq!((sent.from, sent.to, sent.note.as_str()), (1, Some(2), "Shorter set"));
    assert_eq!(sent.changes, since.changes);
    assert!(
        sent.text()
            .starts_with("Band 1a: revision 1 to revision 2\n  “Shorter set”\n  - Removed"),
        "{}",
        sent.text()
    );
    assert_eq!(
        changes(&state, &band, Some(5), None),
        Err(SetlistError::NoSuchRevision {
            setlist: band.clone(),
            revision: 5
        })
    );
}
