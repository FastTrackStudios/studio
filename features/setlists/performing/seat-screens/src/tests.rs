use session::{Author, DeviceId, DeviceKind, Role, SessionAction};
use setlist::Position;

use super::*;

fn author(person: u64) -> Author {
    Author {
        person: PersonId(person),
        device: DeviceId(person),
    }
}

fn joined(session: &Session, person: u64, name: &str) -> Session {
    let join = SessionAction::Join {
        name: name.into(),
        kind: PersonKind::Human,
        role: Role::Member,
        device: DeviceKind::Browser,
        at_ms: 0.0,
    };
    session.apply(author(person), &join).expect("allowed")
}

fn lineup() -> Lineup {
    let guitar = |number: u8, person: &str| Position {
        number,
        ..Position::held("guitar", person)
    };
    Lineup {
        positions: vec![guitar(1, "ana-mar"), guitar(2, "ben"), Position::held("foh", "cato")],
        players: Vec::new(),
    }
}

#[test]
fn whoever_the_lineup_names_is_seated_as_they_come_and_a_sub_isnt() {
    let session = joined(&joined(&Session::default(), 1, "Ana Mar"), 2, "Someone New");
    let seats = to_seat(&lineup(), &session);
    assert_eq!(seats.len(), 1);
    assert_eq!((seats[0].0, seats[0].1.name.as_str()), (PersonId(1), "Guitar 1"));
    // Given one already, by hand or by this: left alone.
    let (person, seat) = seats[0].clone();
    let seated = SessionAction::Seat { person, seat: Some(seat) };
    let session = session.apply(author(1), &seated).expect("allowed");
    assert_eq!(to_seat(&lineup(), &session), []);
}

#[test]
fn the_seats_to_give_are_the_lineups_or_all_there_are() {
    let names: Vec<String> = offered(&lineup()).into_iter().map(|seat| seat.name).collect();
    assert_eq!(names, ["Guitar 1", "Guitar 2", "FOH"]);
    assert_eq!(offered(&Lineup::default()).len(), people::seats().len());
}

#[test]
fn each_seat_opens_on_its_screen() {
    for (seat, screen) in [
        ("guitar", Some(Screen::MusicStand)),
        ("drums", Some(Screen::MusicStand)),
        ("bgv", Some(Screen::ChartAndLyrics)),
        ("worship-leader", Some(Screen::ChartAndLyrics)),
        ("music-director", Some(Screen::Charts)),
        ("foh", Some(Screen::Mixer)),
        ("lights", Some(Screen::Lights)),
        ("video", Some(Screen::Video)),
        ("stagehand", None),
        ("no-such-seat", None),
    ] {
        assert_eq!(opens_on(seat), screen, "{seat}");
    }
}
