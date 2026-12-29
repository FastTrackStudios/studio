//! What a cell reads, fills and takes, and what a pointer on it does.

use crate::gesture::{Did, Goes, Hand, Press, goes};
use crate::knob::Fill;
use crate::{Knob, Reads, Turn, colour, readout, typed};

fn knob(reads: Reads, rest: f64) -> Knob {
    Knob {
        reads,
        rest,
        ..Knob::default()
    }
}

fn says(knob: Knob, says: &str) -> Knob {
    Knob {
        says: Some(says.to_owned()),
        ..knob
    }
}

#[test]
fn a_value_is_typed_as_the_cell_reads_it_out() {
    let (level, wet, relative) = (knob(Reads::Level, 0.0), knob(Reads::Wet, 0.5), knob(Reads::Relative, 0.5));
    assert_eq!(typed(&level, "50%"), Some(0.5));
    assert_eq!(typed(&level, " 140 "), Some(1.0), "no further than it turns");
    assert_eq!(typed(&wet, "100"), Some(0.5), "its normal level is the middle");
    assert_eq!(typed(&wet, "wet"), Some(1.0));
    assert_eq!(typed(&knob(Reads::Level, 0.3), "off"), Some(0.0));
    assert_eq!(typed(&relative, "-20"), Some(0.4));
    assert_eq!(typed(&relative, "\u{2212}20"), Some(0.4), "a phone's minus");
    assert_eq!(typed(&relative, "+20"), Some(0.6));
    for nothing in ["loud", "", "nan", "wet"] {
        assert_eq!(typed(&level, nothing), None, "{nothing:?}");
    }
}

#[test]
fn a_bare_number_in_a_unit_of_its_own_isnt_a_percentage() {
    let band = says(knob(Reads::Value, 0.5), "90 Hz");
    assert_eq!(typed(&band, "120"), None);
    assert_eq!(typed(&band, "25%"), Some(0.25), "that is one");
}

#[test]
fn each_reads_its_own_way() {
    let (level, wet) = (knob(Reads::Level, 0.0), knob(Reads::Wet, 0.5));
    let read = |knob: &Knob, places: [f64; 3]| places.map(|at| knob.reading(at));
    assert_eq!(read(&level, [0.0, 0.42, 1.0]), ["off", "42%", "100%"]);
    assert_eq!(read(&wet, [0.0, 0.5, 1.0]), ["off", "100%", "wet"]);
    assert_eq!(read(&knob(Reads::Relative, 0.5), [0.4, 0.5, 0.6]), ["-20", "0", "+20"]);
    let band = says(knob(Reads::Value, 0.5), "+3.0 dB");
    assert_eq!(read(&band, [0.0, 0.5, 1.0]), ["+3.0 dB"; 3]);
    assert_eq!(knob(Reads::Value, 0.5).reading(0.7), "70%", "with nothing to say");
}

#[test]
fn a_level_whose_effects_are_off_is_at_nothing() {
    let off = |reads| Knob {
        value: 0.7,
        off: true,
        ..says(knob(reads, 0.5), "-18 dB")
    };
    assert_eq!(off(Reads::Level).shown(None), 0.0);
    assert_eq!(off(Reads::Level).shown(Some(0.4)), 0.0, "turned, too");
    assert_eq!(readout(&off(Reads::Level)), "off");
    assert_eq!(off(Reads::Relative).shown(None), 0.7);
}

#[test]
fn a_cell_fills_from_where_its_knob_starts() {
    let plain = |from, to| Fill { from, to, past: None };
    assert_eq!(knob(Reads::Level, 0.3).fill(0.6), plain(0.0, 0.6), "from the left");
    assert_eq!(knob(Reads::Relative, 0.5).fill(0.2), plain(0.2, 0.5), "either way");
    assert_eq!(knob(Reads::Relative, 0.5).fill(0.8), plain(0.5, 0.8));
    assert_eq!(knob(Reads::Value, 0.0).fill(0.8), plain(0.0, 0.8));
    let wet = knob(Reads::Wet, 0.5);
    assert_eq!(wet.fill(0.4), plain(0.0, 0.4));
    let past = Some(0.7);
    assert_eq!(wet.fill(0.7), Fill { past, ..plain(0.0, 0.5) }, "hatched past its normal level");
}

/// An EQ's band mixed at +3 dB: filled from 0 dB, put back to +3.
#[test]
fn a_fill_may_start_elsewhere_than_at_rest() {
    let band = Knob {
        from: Some(0.5),
        ..knob(Reads::Value, 0.625)
    };
    assert_eq!(band.tick(), Some(0.5));
    assert_eq!((band.fill(0.625).from, band.fill(0.625).to), (0.5, 0.625));
    assert!(!band.is_idle(0.625), "it does something at rest");
    assert!(band.is_idle(0.5));
}

#[test]
fn the_tick_stands_where_the_fill_starts() {
    assert_eq!(knob(Reads::Level, 0.4).tick(), None, "the left edge");
    assert_eq!(knob(Reads::Value, 0.0).tick(), None);
    assert_eq!(knob(Reads::Relative, 0.5).tick(), Some(0.5));
    assert_eq!(knob(Reads::Wet, 0.2).tick(), Some(0.5), "a wet knob's normal level");
}

#[test]
fn every_word_has_its_reading_and_every_family_a_colour() {
    let read = signal::reading::ALL.map(Reads::of);
    assert_eq!(read, [Reads::Level, Reads::Wet, Reads::Relative, Reads::Value]);
    assert_eq!(Reads::of("sideways"), Reads::Level);
    assert_eq!(Reads::of(""), Reads::Relative, "a rig's own macros say none");
    let mut colours = signal::family::ALL.map(colour).to_vec();
    colours.push(colour("brass"));
    colours.sort_unstable();
    colours.dedup();
    assert_eq!(colours.len(), signal::family::ALL.len() + 1, "no two the same");
}

#[test]
fn a_knob_is_told_by_its_id_else_its_name() {
    let mut knob = Knob {
        name: "Punch".into(),
        ..Knob::default()
    };
    assert_eq!(knob.told_by(), "Punch");
    knob.id = "comp/1".into();
    assert_eq!(knob.told_by(), "comp/1");
}

fn press(id: &str) -> Press {
    Press {
        pointer: 1,
        id: id.to_owned(),
        from: 0.5,
        at: (100.0, 100.0),
        way: 500.0,
        scrolls: true,
        types: false,
    }
}

/// `did` to Punch.
fn punch(did: Did) -> Option<(String, Did)> {
    Some(("Punch".to_owned(), did))
}

#[test]
fn a_finger_turns_along_a_cell_and_scrolls_the_other_way() {
    assert_eq!(goes(3.0, 0.0, true), Goes::Nowhere, "it may be a tap");
    assert_eq!(goes(6.0, 6.0, true), Goes::Nowhere, "nor is that clear yet");
    assert_eq!(goes(-4.0, 1.0, true), Goes::Along);
    assert_eq!(goes(8.0, 8.0, true), Goes::Elsewhere);
    assert_eq!(goes(0.0, 40.0, true), Goes::Elsewhere);
    assert_eq!(goes(3.0, 40.0, false), Goes::Nowhere, "nothing to scroll");
    assert_eq!(goes(4.0, 40.0, false), Goes::Along);
}

#[test]
fn a_slide_is_one_drag_that_starts_without_a_jump() {
    let mut hand = Hand::default();
    assert_eq!(hand.down(press("Punch")), None);
    assert_eq!(hand.moved((103.0, 100.0)), None);
    assert_eq!(hand.moved((112.0, 100.0)), punch(Did::Turn(Turn::Took)));
    assert_eq!(hand.turning("Punch"), Some(0.5), "from where it was");
    assert_eq!(hand.turning("Air"), None);
    let further = hand.moved((162.0, 180.0));
    assert_eq!(further, punch(Did::Turn(Turn::To(0.6))), "however far down it goes");
    assert_eq!(hand.moved((900.0, 100.0)), punch(Did::Turn(Turn::To(1.0))));
    assert_eq!(hand.up(), punch(Did::Turn(Turn::Let)));
    assert_eq!((hand.pointer(), hand.gone(), hand.up()), (None, None, None), "let go once");
}

#[test]
fn a_finger_that_scrolls_turns_nothing_any_more() {
    let mut hand = Hand::default();
    hand.down(press("Punch"));
    assert_eq!(hand.moved((100.0, 120.0)), None);
    assert!(!hand.holds(hand.number()));
    assert_eq!(hand.moved((200.0, 120.0)), None);
    assert_eq!((hand.up(), hand.late(1)), (None, None), "nor is it a tap");
}

#[test]
fn a_tap_is_told_once_a_second_would_be_too_late() {
    let mut hand = Hand::default();
    hand.down(press("Punch"));
    assert_eq!(hand.up(), None, "a second may come");
    assert_eq!(hand.late(hand.number()), punch(Did::Tap));
    hand.down(press("Punch"));
    assert_eq!(hand.late(hand.number()), None, "still down");
    assert_eq!(hand.up(), punch(Did::Tap), "a slow one waits for nothing");
    assert_eq!(hand.down(press("Punch")), None, "and is no first of two");
}

#[test]
fn the_second_press_puts_it_back_to_rest() {
    let mut hand = Hand::default();
    hand.down(press("Punch"));
    hand.up();
    let first = hand.number();
    assert_eq!(hand.down(press("Punch")), punch(Did::Turn(Turn::Rest)));
    assert_eq!((hand.late(first), hand.up()), (None, None), "and taps nothing");
    assert_eq!(hand.down(press("Punch")), None, "a third is a first");
    hand.up();
    let types = Press {
        types: true,
        ..press("Punch")
    };
    assert_eq!(hand.down(types), punch(Did::Type(100.0, 100.0)));
}

#[test]
fn a_press_on_another_cell_is_no_second() {
    let mut hand = Hand::default();
    hand.down(press("Punch"));
    hand.up();
    assert_eq!(hand.down(press("Air")), punch(Did::Tap), "the first was a tap");
    hand.moved((120.0, 100.0));
    hand.up();
    assert_eq!(hand.down(press("Air")), None, "nor is one after a drag");
}

#[test]
fn a_pointer_taken_away_ends_its_drag_and_taps_nothing() {
    let mut hand = Hand::default();
    hand.down(press("Punch"));
    assert_eq!((hand.gone(), hand.late(1)), (None, None));
    assert_eq!(hand.down(press("Punch")), None, "nor was it the first of two");
    hand.moved((120.0, 100.0));
    assert_eq!(hand.gone(), punch(Did::Turn(Turn::Let)));
    assert_eq!(hand.gone(), None, "once");
}
