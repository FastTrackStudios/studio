//! What each press sends, what's under a finger, and what the keys play.

use note_map::{NoteMap, Row, Shape, While};

use crate::chords::{Added, Colour, Row as Quality, pad, written};
use crate::keys::{BLACK_HEIGHT, key_at, keys, overview, overview_note, whites_in};
use crate::*;

fn on(note: u8) -> Message {
    Message::Note {
        note,
        velocity: VELOCITY,
        on: true,
    }
}

fn finger(id: i32) -> Holder {
    Holder::Finger(id)
}

fn sustain(on: bool) -> Message {
    Message::Control {
        controller: SUSTAIN,
        value: if on { 127 } else { 0 },
    }
}

#[test]
fn a_note_two_fingers_hold_ends_with_the_last() {
    let mut surface = Surface::default();
    assert_eq!(surface.press(finger(1), vec![60]), [on(60)]);
    assert_eq!(surface.press(finger(2), vec![60]), [off(60), on(60)], "struck again");
    assert_eq!(surface.release(&finger(1)), [], "the other still holds it");
    assert!(surface.sounds(60));
    assert_eq!(surface.release(&finger(2)), [off(60)]);
    assert_eq!(surface.release(&finger(2)), [], "let go once");
}

#[test]
fn a_finger_slid_along_plays_each_key_it_comes_to() {
    let mut surface = Surface::default();
    assert_eq!(surface.slide(finger(1), 60), [], "not down on a key");
    surface.press(finger(1), vec![60]);
    assert_eq!(surface.slide(finger(1), 60), [], "the same key");
    assert_eq!(surface.slide(finger(1), 62), [off(60), on(62)]);
}

#[test]
fn letting_go_ends_all_there_is() {
    let mut surface = Surface::default();
    surface.press(finger(1), vec![60, 64]);
    surface.key_down("g", false);
    surface.set_sustain(true);
    surface.set_modulation(50);
    surface.set_bend(BEND);
    let ended = surface.let_go();
    let modulation = Message::Control {
        controller: MODULATION,
        value: 0,
    };
    assert_eq!(ended, [off(60), off(64), off(55), sustain(false), modulation, Message::Bend(0)]);
    assert_eq!(surface.let_go(), [], "nothing left");
}

#[test]
fn a_key_plays_from_the_lowest_c_and_repeats_play_nothing() {
    let mut surface = Surface::default();
    assert_eq!(surface.key_down("a", false), Some(vec![on(LOW)]));
    assert_eq!(surface.key_down("a", true), Some(vec![]), "still the surface's");
    assert_eq!(surface.key_down("w", false), Some(vec![on(LOW + 1)]));
    // The octave moved while they're held: they end where they began.
    assert_eq!(surface.key_down("x", false), Some(vec![]));
    assert_eq!(surface.low, LOW + 12);
    assert_eq!(surface.key_up("A"), Some(vec![off(LOW)]), "Shift down by then");
    assert_eq!(surface.key_up("w"), Some(vec![off(LOW + 1)]));
    assert_eq!(surface.key_down("a", false), Some(vec![on(LOW + 12)]));
}

#[test]
fn a_key_whose_release_was_never_told_is_struck_again() {
    let mut surface = Surface::default();
    surface.key_down("a", false);
    assert_eq!(surface.key_down("a", false), Some(vec![off(LOW), on(LOW)]));
}

#[test]
fn only_the_surfaces_own_keys_are_taken() {
    let mut surface = Surface::default();
    for key in ["space", "m", "A", "escape", "enter", "9"] {
        assert_eq!(surface.key_down(key, false), None, "{key} is the window's");
        assert_eq!(surface.key_up(key), None);
    }
    assert_eq!(surface.key_down("a", true), None, "down since before the surface opened");
    assert_eq!(surface.set_typing(false), []);
    assert_eq!(surface.key_down("a", false), None, "typing off");
}

#[test]
fn the_next_key_goes_past_once() {
    let mut surface = Surface {
        passes: true,
        ..Surface::default()
    };
    assert_eq!(surface.key_down("space", false), None);
    assert!(surface.passes, "that was the window's anyway");
    assert_eq!(surface.key_down("s", false), None, "the window's this once");
    assert_eq!(surface.key_down("s", true), None, "and as it repeats");
    assert_eq!(surface.key_up("s"), None);
    assert_eq!(surface.key_down("s", false), Some(vec![on(LOW + 2)]));
}

#[test]
fn sustain_and_bend_last_while_their_keys_are_down() {
    let mut surface = Surface::default();
    assert_eq!(surface.key_down("tab", false), Some(vec![sustain(true)]));
    assert_eq!(surface.key_down("2", false), Some(vec![Message::Bend(BEND)]));
    assert_eq!(surface.key_down("1", false), Some(vec![Message::Bend(-BEND)]));
    assert_eq!(surface.key_up("1"), Some(vec![Message::Bend(BEND)]), "2 still has it");
    assert_eq!(surface.key_up("2"), Some(vec![Message::Bend(0)]));
    assert_eq!(surface.key_up("tab"), Some(vec![sustain(false)]));
    surface.key_down("a", false);
    assert_eq!(surface.set_typing(false), [off(LOW)], "typing off ends what it held");
}

#[test]
fn every_key_drawn_is_the_key_under_its_middle() {
    for (low, whites) in [(48, 8), (36, 15), (108, 36)] {
        for key in keys(low, whites) {
            let y = if key.black { 0.3 } else { 0.9 };
            assert_eq!(key_at(key.left + key.width / 2.0, y, low, whites), Some(key.note));
        }
    }
    let black = keys(48, 8).into_iter().find(|key| key.note == 49).expect("C sharp");
    let x = black.left + black.width * 0.25;
    assert_eq!(key_at(x, BLACK_HEIGHT + 0.01, 48, 8), Some(48), "under the black key");
    assert_eq!(key_at(1.0, 0.5, 48, 8), None);
    assert_eq!(key_at(0.5, 1.2, 48, 8), None);
}

#[test]
fn a_phone_has_more_than_an_octave_and_the_overview_says_where() {
    assert_eq!(whites_in(402.0), 10);
    assert_eq!(whites_in(100.0), 8);
    assert_eq!(whites_in(4000.0), 36);
    assert_eq!((overview_note(0.0), overview_note(1.0)), (21, 108));
    let (left, width) = overview(108, 36);
    assert!(left + width <= 1.0, "never past the piano");
}

#[test]
fn the_octave_stays_on_the_keyboard() {
    let mut surface = Surface::default();
    surface.move_octave(-9);
    assert_eq!(surface.low, 0);
    surface.move_octave(12);
    assert_eq!(surface.low, 108);
    surface.set_low(61);
    assert_eq!(surface.low, 60, "the C under it");
}

#[test]
fn chords_are_named_and_built_from_their_row_and_whats_added() {
    let plain = Added::default();
    let seventh = Added {
        seventh: true,
        colour: None,
    };
    let c = pad(Quality::Major, 0, plain);
    assert_eq!((c.name.as_str(), c.notes.as_slice()), ("C", [36, 48, 52, 55].as_slice()));
    assert_eq!(pad(Quality::Minor, 9, seventh).name, "Am7");
    assert_eq!(pad(Quality::Power, 6, plain).name, "F♯5");
    let sus = Added {
        seventh: false,
        colour: Some(Colour::Suspended),
    };
    assert_eq!(pad(Quality::Major, 7, sus).notes, [43, 55, 60, 62]);
    let mut added = sus;
    added.toggle(Colour::Suspended);
    assert_eq!(added, plain);
}

#[test]
fn a_written_chord_is_played_over_its_bass() {
    // G over B: G, B and D.
    let chord = written("G/B", 11, 1 << 7 | 1 << 11 | 1 << 2);
    assert_eq!(chord.notes, [47, 59, 62, 67]);
}

fn kit() -> NoteMap {
    let hit = |pitch, name: &str| Row {
        shape: Shape::Hit,
        ..Row::named(pitch, name)
    };
    let open = Row {
        held: Some(While {
            controller: 4,
            low: 90,
            high: 127,
            unsent: false,
        }),
        ..hit(46, "Open")
    };
    let mut rows = vec![open];
    rows.extend((50..66).map(|pitch| hit(pitch, "Tom")));
    rows.extend([hit(38, "Snare"), hit(36, "Kick"), hit(35, "Kick 2"), hit(39, "Clap")]);
    NoteMap {
        name: "Kit".into(),
        rows,
        ..NoteMap::default()
    }
}

#[test]
fn a_kits_pads_start_at_its_kick_and_fill_banks() {
    assert!(pads::is_kit(&kit()));
    assert!(!pads::is_kit(&NoteMap::default()));
    let mut surface = Surface {
        kit: true,
        ..Surface::default()
    };
    surface.set_pads(pads::pads(&kit()));
    assert_eq!(surface.shows(), Shown::Pads);
    assert_eq!(surface.banks(), 2);
    assert_eq!(surface.key_down("z", false), Some(vec![on(36)]), "the kick, bottom left");
    let first: Vec<&str> = surface.bank_pads().iter().take(3).map(|pad| pad.name.as_str()).collect();
    assert_eq!(first, ["Kick", "Kick 2", "Snare"]);
    surface.show_bank(9);
    assert_eq!(surface.bank, 1);
    let names: Vec<&str> = surface.bank_pads().iter().rev().take(2).map(|pad| pad.name.as_str()).collect();
    assert_eq!(names, ["Clap", "Open"], "what's under the kicks comes last");
    let open = surface.pads.iter().find(|pad| pad.name == "Open").cloned().expect("the open hat");
    let pedal = Message::Control { controller: 4, value: 90 };
    assert_eq!(surface.strike(finger(1), &open), [pedal, on(46)], "the pedal where it needs it");
    surface.set_pads(Vec::new());
    assert_eq!((surface.banks(), surface.bank, surface.bank_pads().len()), (1, 0, 0));
    assert_eq!(surface.key_down("x", false), Some(vec![]), "no pad there");
}
