//! Events, lineups and people: every action and refusal, with invented
//! names.

use people::{Person, PersonKey, SeatId, Team, TeamId};

use super::*;

fn run(state: &Setlists, action: SetlistAction) -> Setlists {
    state.apply(&action, &library()).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

fn key(text: &str) -> PersonKey {
    PersonKey::new(text)
}

fn event_id(text: &str) -> EventId {
    EventId(text.into())
}

const PEOPLE: [(&str, &str); 6] = [
    ("amy-north", "Amy North"),
    ("gus-fair", "Gus Fair"),
    ("lee-cho", "Lee Cho"),
    ("jo-park", "Jo Park"),
    ("max-ruiz", "Max Ruiz"),
    ("tess-vale", "Tess Vale"),
];

/// Six people and two setlists of three songs each (entries 1 to 3).
fn people_and_sets() -> Setlists {
    let mut state = Setlists::default();
    for (key, name) in PEOPLE {
        state = run(
            &state,
            SetlistAction::PutPerson {
                person: Person::named(key, name),
            },
        );
    }
    for set in ["band-1a", "band-1b"] {
        state = run(
            &state,
            SetlistAction::CreateSetlist {
                id: id(set),
                name: set.into(),
                details: Details::default(),
            },
        );
        for song in ["know-me", "drive-to-la", "sleeptalker"] {
            state = run(
                &state,
                SetlistAction::AddEntry {
                    setlist: id(set),
                    piece: Piece::song(song_id(song), ""),
                    at: None,
                },
            );
        }
    }
    state
}

fn recital() -> Event {
    Event {
        date: Some(Date {
            year: 2027,
            month: 5,
            day: 1,
        }),
        monitors: ["IEM 1", "IEM 2", "IEM 3", "IEM 4", "AUX 1", "Drums", "Wedge"]
            .map(String::from)
            .to_vec(),
        ..Event::named("recital", "Spring Recital")
    }
}

fn slot(items: Vec<SlotItem>) -> Slot {
    Slot { items, ..Slot::default() }
}

fn set(name: &str) -> SlotItem {
    SlotItem::Set { setlist: id(name) }
}

#[test]
fn an_event_holds_two_setlists_in_a_slot_and_each_links_back() {
    let state = people_and_sets();
    let event = Event {
        order: vec![
            slot(vec![
                set("band-1a"),
                SlotItem::Item {
                    item: ItemKind::Changeover,
                    title: "Switch over".into(),
                    length: None,
                },
                set("band-1b"),
            ]),
            slot(vec![SlotItem::Open { name: "Band 2b".into() }]),
        ],
        ..recital()
    };
    let state = run(&state, SetlistAction::PutEvent { event: event.clone() });
    assert_eq!(
        state.event(&event.id).unwrap().setlists().collect::<Vec<_>>(),
        [&id("band-1a"), &id("band-1b")]
    );
    for name in ["band-1a", "band-1b"] {
        assert_eq!(
            state.get(&id(name)).unwrap().details.event,
            Some(event.id.clone()),
            "{name} links back"
        );
    }
    // Dropped from the order: unlinked.
    let fewer = Event {
        order: vec![slot(vec![set("band-1a")])],
        ..event.clone()
    };
    let state = run(&state, SetlistAction::PutEvent { event: fewer });
    assert_eq!(state.get(&id("band-1b")).unwrap().details.event, None);
    // Refusals of the show order.
    let twice = Event {
        order: vec![slot(vec![set("band-1a"), set("band-1a")])],
        ..recital()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: twice }),
        SetlistError::SetlistTwice { setlist: id("band-1a") }
    );
    let missing = Event {
        order: vec![slot(vec![set("nope")])],
        ..recital()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: missing }),
        SetlistError::NoSuchSetlist { setlist: id("nope") }
    );
    let unnamed = Event {
        order: vec![slot(vec![SlotItem::Open { name: " ".into() }])],
        ..recital()
    };
    assert_eq!(refused(&state, SetlistAction::PutEvent { event: unnamed }), SetlistError::NoName);
}

#[test]
fn slots_are_added_and_removed_and_setlists_placed_and_moved() {
    let state = run(&people_and_sets(), SetlistAction::PutEvent { event: recital() });
    let other = run(
        &state,
        SetlistAction::PutEvent {
            event: Event::named("other", "Other Night"),
        },
    );
    let state = run(
        &other,
        SetlistAction::AddSlot {
            event: event_id("recital"),
            slot: Slot::default(),
            at: None,
        },
    );
    let state = run(
        &state,
        SetlistAction::AddSlot {
            event: event_id("other"),
            slot: Slot::default(),
            at: None,
        },
    );
    let state = run(
        &state,
        SetlistAction::PlaceSetlist {
            event: event_id("recital"),
            slot: 0,
            setlist: id("band-1a"),
            at: None,
        },
    );
    assert_eq!(state.get(&id("band-1a")).unwrap().details.event, Some(event_id("recital")));
    // Placed in another event: moved there.
    let state = run(
        &state,
        SetlistAction::PlaceSetlist {
            event: event_id("other"),
            slot: 0,
            setlist: id("band-1a"),
            at: Some(0),
        },
    );
    assert_eq!(state.event(&event_id("recital")).unwrap().setlists().count(), 0);
    assert_eq!(state.get(&id("band-1a")).unwrap().details.event, Some(event_id("other")));
    let state = run(&state, SetlistAction::UnplaceSetlist { setlist: id("band-1a") });
    assert_eq!(state.get(&id("band-1a")).unwrap().details.event, None);
    assert_eq!(
        refused(
            &state,
            SetlistAction::PlaceSetlist {
                event: event_id("recital"),
                slot: 5,
                setlist: id("band-1a"),
                at: None
            }
        ),
        SetlistError::NoSuchSlot {
            event: event_id("recital"),
            slot: 5
        }
    );
    let state = run(
        &state,
        SetlistAction::PlaceSetlist {
            event: event_id("recital"),
            slot: 0,
            setlist: id("band-1b"),
            at: None,
        },
    );
    let state = run(
        &state,
        SetlistAction::RemoveSlot {
            event: event_id("recital"),
            slot: 0,
        },
    );
    assert_eq!(
        state.get(&id("band-1b")).unwrap().details.event,
        None,
        "its slot gone, it's in no event"
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::RemoveSlot {
                event: event_id("recital"),
                slot: 0
            }
        ),
        SetlistError::NoSuchSlot {
            event: event_id("recital"),
            slot: 0
        }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::AddSlot {
                event: event_id("nope"),
                slot: Slot::default(),
                at: None
            }
        ),
        SetlistError::NoSuchEvent { event: event_id("nope") }
    );
}

#[test]
fn a_setlist_made_in_an_event_gets_a_slot_and_deleting_it_takes_it_out() {
    let state = run(&people_and_sets(), SetlistAction::PutEvent { event: recital() });
    let starts = TimeOfDay { hour: 19, minute: 0 };
    let state = run(
        &state,
        SetlistAction::CreateSetlist {
            id: id("band-2a"),
            name: "Band 2a".into(),
            details: Details {
                event: Some(event_id("recital")),
                starts: Some(starts),
                ..Details::default()
            },
        },
    );
    let event = state.event(&event_id("recital")).unwrap();
    assert_eq!(event.order.len(), 1);
    assert_eq!(event.order[0].starts, Some(starts));
    assert_eq!(event.place_of(&id("band-2a")), Some((0, 0)));
    // Moved to another event by its details.
    let state = run(
        &state,
        SetlistAction::PutEvent {
            event: Event::named("other", "Other"),
        },
    );
    let details = Details {
        event: Some(event_id("other")),
        ..state.get(&id("band-2a")).unwrap().details.clone()
    };
    let state = run(
        &state,
        SetlistAction::SetDetails {
            setlist: id("band-2a"),
            details,
        },
    );
    assert_eq!(state.event(&event_id("recital")).unwrap().setlists().count(), 0);
    assert_eq!(state.event(&event_id("other")).unwrap().setlists().count(), 1);
    let state = run(&state, SetlistAction::DeleteSetlist { setlist: id("band-2a") });
    assert_eq!(state.event(&event_id("other")).unwrap().setlists().count(), 0);
    // A copy of a set isn't in the show order.
    let state = run(
        &state,
        SetlistAction::PlaceSetlist {
            event: event_id("other"),
            slot: 0,
            setlist: id("band-1a"),
            at: None,
        },
    );
    let state = run(
        &state,
        SetlistAction::DuplicateSetlist {
            setlist: id("band-1a"),
            id: id("copy"),
            name: "Copy".into(),
        },
    );
    assert_eq!(state.get(&id("copy")).unwrap().details.event, None);
}

#[test]
fn removing_an_event_keeps_its_setlists() {
    let event = Event {
        order: vec![slot(vec![set("band-1a")])],
        ..recital()
    };
    let state = run(&people_and_sets(), SetlistAction::PutEvent { event });
    let state = run(
        &state,
        SetlistAction::RemoveEvent {
            event: event_id("recital"),
        },
    );
    assert_eq!(state.get(&id("band-1a")).unwrap().details.event, None);
}

#[test]
fn a_recurring_event_has_occurrences_that_are_events() {
    let series = Event {
        venue: VenueRef {
            id: Some(VenueId("main-hall".into())),
            name: "Main Hall".into(),
        },
        tech: "Two wireless packs".into(),
        recurs: Some(Recurrence { days: vec![5], size: 0 }),
        crew: Lineup {
            positions: vec![Position::held("foh", "tess-vale")],
            players: Vec::new(),
        },
        ..Event::named("friday", "Friday Showcase")
    };
    let state = run(&people_and_sets(), SetlistAction::PutEvent { event: series.clone() });
    let date = Date {
        year: 2027,
        month: 1,
        day: 8,
    };
    let state = run(
        &state,
        SetlistAction::CreateOccurrence {
            event: series.id.clone(),
            date,
        },
    );
    let made = state.event(&event_id("friday_2027-01-08")).expect("the occurrence's id");
    assert_eq!(
        (made.name.as_str(), made.venue.shown().as_str(), made.tech.as_str()),
        ("Friday Showcase", "Main Hall", "Two wireless packs")
    );
    assert_eq!(
        made.venue.id,
        Some(VenueId("main-hall".into())),
        "an occurrence keeps the venue it names"
    );
    assert_eq!(
        (made.of.clone(), made.recurs.clone(), made.date),
        (Some(series.id.clone()), None, Some(date))
    );
    assert_eq!(made.crew, series.crew, "the crew comes along");
    assert_eq!(state.occurrences(&series.id).0.len(), 1);
    assert_eq!(
        refused(
            &state,
            SetlistAction::CreateOccurrence {
                event: series.id.clone(),
                date
            }
        ),
        SetlistError::EventTaken {
            event: event_id("friday_2027-01-08")
        }
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::CreateOccurrence {
                event: made.id.clone(),
                date
            }
        ),
        SetlistError::NestedOccurrence { event: made.id.clone() }
    );
    // An occurrence's sets are placed like any event's.
    let state = run(
        &state,
        SetlistAction::AddSlot {
            event: made.id.clone(),
            slot: Slot::default(),
            at: None,
        },
    );
    let state = run(
        &state,
        SetlistAction::PlaceSetlist {
            event: made.id.clone(),
            slot: 0,
            setlist: id("band-1a"),
            at: None,
        },
    );
    assert_eq!(state.get(&id("band-1a")).unwrap().details.event, Some(made.id.clone()));
    // A recurring event has no show order, and isn't an occurrence.
    let ordered = Event {
        order: vec![Slot::default()],
        ..series.clone()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: ordered }),
        SetlistError::RecurringHasNoOrder
    );
    let both = Event {
        of: Some(event_id("x")),
        ..series.clone()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: both }),
        SetlistError::RecurringOccurrence
    );
    let of_plain = Event {
        of: Some(made.id.clone()),
        ..Event::named("y", "Y")
    };
    assert_eq!(
        refused(&state, SetlistAction::PutEvent { event: of_plain }),
        SetlistError::NestedOccurrence { event: made.id.clone() }
    );
    // A show that doesn't recur has nights too: each its own date and order.
    let show = Event::named("jam", "Jam");
    let state = run(&state, SetlistAction::PutEvent { event: show.clone() });
    let state = run(
        &state,
        SetlistAction::CreateOccurrence {
            event: show.id.clone(),
            date,
        },
    );
    assert_eq!(state.occurrences(&show.id).0.len(), 1);
}

/// Band 1a: Amy sings, Max drums, Jo on Guitar 1, Lee on Guitar 2 who also
/// plays acoustic on song 2, Gus on keys until song 3, where he hands them
/// (and IEM 4) to Tess.
fn band() -> Lineup {
    let guitar = |number: u8, person: &str| Position {
        number,
        ..Position::held("guitar", person)
    };
    Lineup {
        positions: vec![
            Position::held("vocals", "amy-north"),
            Position::held("drums", "max-ruiz"),
            guitar(1, "jo-park"),
            guitar(2, "lee-cho"),
            Position {
                songs: vec![EntryId(2)],
                ..Position::held("acoustic-guitar", "lee-cho")
            },
            Position {
                holders: vec![
                    Holder {
                        person: key("gus-fair"),
                        from: Takes::Start,
                    },
                    Holder {
                        person: key("tess-vale"),
                        from: Takes::At { entry: EntryId(3) },
                    },
                ],
                ..Position::held("keys", "gus-fair")
            },
        ],
        players: vec![
            Player {
                person: key("amy-north"),
                monitor: "IEM 1".into(),
                notes: String::new(),
            },
            Player {
                person: key("lee-cho"),
                monitor: "IEM 3".into(),
                notes: "Guitar 2, Acoustic".into(),
            },
            Player {
                person: key("gus-fair"),
                monitor: "IEM 4".into(),
                notes: String::new(),
            },
            Player {
                person: key("tess-vale"),
                monitor: "IEM 4".into(),
                notes: String::new(),
            },
        ],
    }
}

#[test]
fn a_lineup_numbers_two_guitars_gives_one_person_two_positions_and_hands_a_seat_over() {
    let state = run(
        &people_and_sets(),
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: band(),
        },
    );
    let set = state.get(&id("band-1a")).unwrap();
    let lineup = &set.details.lineup;
    let names: Vec<String> = lineup.positions.iter().map(Position::name).collect();
    assert_eq!(names, ["Vocals", "Drums", "Guitar 1", "Guitar 2", "Acoustic", "Keys"]);
    // Lee: Guitar 2 every song, acoustic on song 2, one monitor.
    let lee = lineup.playing(&key("lee-cho"), &set.entries);
    assert_eq!(lee.len(), 2);
    assert_eq!(lee[0].songs, [EntryId(1), EntryId(2), EntryId(3)]);
    assert_eq!(lee[1].songs, [EntryId(2)]);
    assert_eq!(lineup.player(&key("lee-cho")).unwrap().monitor, "IEM 3");
    // Keys: Gus on songs 1 and 2, Tess from song 3.
    let keys = &lineup.positions[5];
    assert_eq!(keys.holder_on(&set.entries, EntryId(2)), Some(&key("gus-fair")));
    assert_eq!(keys.holder_on(&set.entries, EntryId(3)), Some(&key("tess-vale")));
    assert_eq!(lineup.playing(&key("tess-vale"), &set.entries)[0].songs, [EntryId(3)]);
    let hand_over: Vec<_> = keys.hand_overs().collect();
    assert_eq!(hand_over.len(), 1);
    assert_eq!(
        (hand_over[0].from, hand_over[0].to, hand_over[0].at),
        (&key("gus-fair"), &key("tess-vale"), Takes::At { entry: EntryId(3) })
    );
}

#[test]
fn a_hand_over_follows_the_running_order() {
    let state = run(
        &people_and_sets(),
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: band(),
        },
    );
    // Song 3 moved first: Tess would take the keys before Gus starts.
    assert_eq!(
        refused(
            &state,
            SetlistAction::MoveEntry {
                setlist: id("band-1a"),
                entry: EntryId(3),
                to: 0
            }
        ),
        SetlistError::HandOverOutOfOrder {
            seat: SeatId::new("keys"),
            number: 0
        }
    );
    // The song it happens at removed: the hand-over is undecided again,
    // and Gus keeps the seat until it's settled.
    let state = run(
        &state,
        SetlistAction::RemoveEntry {
            setlist: id("band-1a"),
            entry: EntryId(3),
        },
    );
    let set = state.get(&id("band-1a")).unwrap();
    let keys = &set.details.lineup.positions[5];
    assert_eq!(keys.holders[1].from, Takes::Undecided);
    assert_eq!(keys.holder_on(&set.entries, EntryId(2)), Some(&key("gus-fair")));
    // An acoustic part on a removed song is forgotten.
    let state = run(
        &state,
        SetlistAction::RemoveEntry {
            setlist: id("band-1a"),
            entry: EntryId(2),
        },
    );
    assert!(state.get(&id("band-1a")).unwrap().details.lineup.positions[4].songs.is_empty());
}

#[test]
fn every_lineup_refusal() {
    let state = run(
        &people_and_sets(),
        SetlistAction::PutEvent {
            event: Event {
                order: vec![slot(vec![set("band-1a")])],
                ..recital()
            },
        },
    );
    let refuse = |change: &dyn Fn(&mut Lineup)| {
        let mut lineup = band();
        change(&mut lineup);
        refused(
            &state,
            SetlistAction::SetLineup {
                setlist: id("band-1a"),
                lineup,
            },
        )
    };
    assert_eq!(
        refuse(&|l| l.positions[3].number = 1),
        SetlistError::SeatTwice {
            seat: SeatId::new("guitar"),
            number: 1
        }
    );
    assert_eq!(
        refuse(&|l| l.positions[0].seat = SeatId::new("kazoo")),
        people::PeopleError::NoSuchSeat {
            seat: SeatId::new("kazoo")
        }
        .into()
    );
    assert_eq!(
        refuse(&|l| l.positions[0].holders[0].person = key("nobody")),
        people::PeopleError::NoSuchPerson { person: key("nobody") }.into()
    );
    assert_eq!(
        refuse(&|l| l.positions[4].songs = vec![EntryId(9)]),
        SetlistError::NoSuchEntryHere { entry: EntryId(9) }
    );
    assert_eq!(
        refuse(&|l| l.positions[4].songs = vec![EntryId(2), EntryId(2)]),
        SetlistError::RepeatedEntry { entry: EntryId(2) }
    );
    assert_eq!(
        refuse(&|l| l.positions[5].holders[1].from = Takes::Start),
        SetlistError::HandOverOutOfOrder {
            seat: SeatId::new("keys"),
            number: 0
        }
    );
    assert_eq!(
        refuse(&|l| l.positions[5].holders[0].from = Takes::Undecided),
        SetlistError::HandOverOutOfOrder {
            seat: SeatId::new("keys"),
            number: 0
        }
    );
    assert_eq!(
        refuse(&|l| l.players.push(Player {
            person: key("lee-cho"),
            monitor: "IEM 3".into(),
            notes: String::new()
        })),
        SetlistError::PlayerTwice { person: key("lee-cho") }
    );
    assert_eq!(
        refuse(&|l| l.players.push(Player {
            person: key("tess-vale"),
            monitor: "IEM 9".into(),
            notes: String::new()
        })),
        SetlistError::PlayerTwice { person: key("tess-vale") }
    );
    assert_eq!(
        refuse(&|l| l.players[0].monitor = "IEM 9".into()),
        SetlistError::NoSuchMonitor { monitor: "IEM 9".into() }
    );
    // A crew has no songs.
    let crew = Lineup {
        positions: vec![Position {
            songs: vec![EntryId(1)],
            ..Position::held("foh", "tess-vale")
        }],
        players: Vec::new(),
    };
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetCrew {
                event: event_id("recital"),
                crew
            }
        ),
        SetlistError::NoSongsInACrew
    );
    let crew = Lineup {
        positions: vec![Position::held("foh", "tess-vale"), Position::held("lights", "jo-park")],
        players: Vec::new(),
    };
    let state = run(
        &state,
        SetlistAction::SetCrew {
            event: event_id("recital"),
            crew: crew.clone(),
        },
    );
    assert_eq!(state.event(&event_id("recital")).unwrap().crew, crew);
}

#[test]
fn a_player_needs_a_position() {
    let state = people_and_sets();
    let mut lineup = band();
    lineup.players.push(Player {
        person: key("max-ruiz"),
        monitor: "Drums".into(),
        notes: String::new(),
    });
    run(
        &state,
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: lineup.clone(),
        },
    );
    lineup.positions.remove(1);
    assert_eq!(
        refused(
            &state,
            SetlistAction::SetLineup {
                setlist: id("band-1a"),
                lineup
            }
        ),
        SetlistError::NotInLineup { person: key("max-ruiz") }
    );
}

#[test]
fn one_person_in_several_setlists_of_an_event() {
    let mut state = run(
        &people_and_sets(),
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: band(),
        },
    );
    let other = Lineup {
        positions: vec![Position::held("vocals", "jo-park"), Position::held("drums", "max-ruiz")],
        players: Vec::new(),
    };
    state = run(
        &state,
        SetlistAction::SetLineup {
            setlist: id("band-1b"),
            lineup: other,
        },
    );
    let in_sets: Vec<&SetlistId> = state
        .setlists()
        .filter(|set| set.details.lineup.people().contains(&&key("max-ruiz")))
        .map(|set| &set.id)
        .collect();
    assert_eq!(in_sets, [&id("band-1a"), &id("band-1b")]);
}

#[test]
fn people_and_teams_are_put_and_removed() {
    let state = run(
        &people_and_sets(),
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: band(),
        },
    );
    assert_eq!(state.people().count(), PEOPLE.len());
    assert_eq!(
        refused(&state, SetlistAction::RemovePerson { person: key("amy-north") }),
        SetlistError::PersonInUse {
            person: key("amy-north"),
            by: "setlist `band-1a`".into()
        }
    );
    let team = Team {
        id: TeamId::new("students"),
        name: "Students".into(),
        people: vec![key("amy-north").into()],
        notes: String::new(),
        org: None,
    };
    let state = run(&state, SetlistAction::PutTeam { team: team.clone() });
    assert_eq!(state.team(&team.id), Some(&team));
    let unknown = Team {
        people: vec![key("nobody").into()],
        ..team.clone()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutTeam { team: unknown }),
        people::PeopleError::NoSuchPerson { person: key("nobody") }.into()
    );
    let state = run(
        &state,
        SetlistAction::SetLineup {
            setlist: id("band-1a"),
            lineup: Lineup::default(),
        },
    );
    assert_eq!(
        refused(&state, SetlistAction::RemovePerson { person: key("amy-north") }),
        SetlistError::PersonInUse {
            person: key("amy-north"),
            by: "team `students`".into()
        }
    );
    let state = run(&state, SetlistAction::RemoveTeam { team: team.id.clone() });
    assert_eq!(
        refused(&state, SetlistAction::RemoveTeam { team: team.id.clone() }),
        SetlistError::NoSuchTeam { team: team.id }
    );
    let state = run(&state, SetlistAction::RemovePerson { person: key("amy-north") });
    assert!(state.person(&key("amy-north")).is_none());
    assert_eq!(
        refused(&state, SetlistAction::RemovePerson { person: key("amy-north") }),
        people::PeopleError::NoSuchPerson { person: key("amy-north") }.into()
    );
    assert_eq!(
        refused(
            &state,
            SetlistAction::PutPerson {
                person: Person::named("x", "")
            }
        ),
        people::PeopleError::NoName.into()
    );
}

/// The people's own rules hold whichever store a change comes through.
#[test]
fn a_put_keeps_a_teams_last_owner_and_one_person_an_account() {
    use people::{Access, Member, PeopleError};
    let owned = Team {
        id: TeamId::new("crew"),
        name: "Crew".into(),
        people: vec![
            Member {
                person: key("amy-north"),
                access: Access::Owner,
            },
            key("lee-cho").into(),
        ],
        notes: String::new(),
        org: None,
    };
    let state = run(&people_and_sets(), SetlistAction::PutTeam { team: owned.clone() });
    let ownerless = Team {
        people: vec![key("amy-north").into(), key("lee-cho").into()],
        ..owned.clone()
    };
    assert_eq!(
        refused(&state, SetlistAction::PutTeam { team: ownerless }),
        PeopleError::LastOwner { team: owned.id }.into()
    );
    let signed_up = |of: &str, name: &str| SetlistAction::PutPerson {
        person: Person {
            account: Some("u-1".into()),
            ..Person::named(of, name)
        },
    };
    let state = run(&state, signed_up("amy-north", "Amy North"));
    let state = run(&state, signed_up("amy-north", "Amy N."));
    assert_eq!(
        refused(&state, signed_up("lee-cho", "Lee Cho")),
        PeopleError::AccountTaken { person: key("amy-north") }.into()
    );
    assert_eq!(state.where_is(&key("amy-north")), None, "a team isn't a plan");
}

#[test]
fn an_event_names_its_venue_by_the_venue_folder_id() {
    let mut event = Event::named("gig", "Gig");
    event.venue = VenueRef {
        id: Some(VenueId("hall-b".into())),
        name: String::new(),
    };
    assert_eq!(event.check(), Ok(()));
    assert_eq!(event.venue.shown(), "hall-b", "shown by its id when it has no name");
    event.venue.id = Some(VenueId("Hall B".into()));
    assert_eq!(event.check(), Err(SetlistError::NotAnId { id: "Hall B".into() }));
}

#[test]
fn a_position_played_only_on_a_removed_song_goes_with_it() {
    let only = |seat: &str, person: &str, songs: &[u64]| Position {
        songs: songs.iter().map(|id| EntryId(*id)).collect(),
        ..Position::held(seat, person)
    };
    let mut lineup = Lineup {
        positions: vec![
            Position::held("guitar", "lee-cho"),
            only("acoustic-guitar", "lee-cho", &[2]),
            only("sax", "jo-park", &[2]),
        ],
        players: vec![
            Player {
                person: key("lee-cho"),
                monitor: "IEM 3".into(),
                notes: String::new(),
            },
            Player {
                person: key("jo-park"),
                monitor: "IEM 4".into(),
                notes: String::new(),
            },
        ],
    };
    lineup.forget_entry(EntryId(2));
    let seats: Vec<&str> = lineup.positions.iter().map(|p| p.seat.0.as_str()).collect();
    assert_eq!(seats, ["guitar"], "not played at all now, not played on every song");
    let players: Vec<&str> = lineup.players.iter().map(|p| p.person.0.as_str()).collect();
    assert_eq!(players, ["lee-cho"], "a player with no position left goes too");
}
