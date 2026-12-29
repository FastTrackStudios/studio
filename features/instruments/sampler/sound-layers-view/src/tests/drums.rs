use note_range::Span;
use sound_layers::{Action, Cut, Hit, Instrument, Part};

use super::kit;
use crate::{
    drums::{DRUMS, HEIGHT, Look, WIDTH, kinds_of, missing, places},
    edit,
};

#[test]
fn a_whole_kit_has_every_drum_once_and_each_on_its_own_key() {
    let kit = kit();
    assert_eq!(kit.parts.len(), DRUMS.len());
    assert_eq!(missing(&kit).count(), 0);
    let mut keys: Vec<u8> = kit.parts.iter().filter_map(edit::key_of).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), DRUMS.len());
    // Asked again it adds nothing.
    assert_eq!(edit::whole_kit(&kit), []);
    // What is there stays, and only the rest is added.
    let snare = Part {
        name: "snare".into(),
        ..DRUMS[11].part()
    };
    let one = Instrument::default()
        .apply(&Action::AddPart { at: 0, part: snare })
        .expect("a snare");
    assert_eq!(edit::whole_kit(&one).len(), DRUMS.len() - 1);
}

#[test]
fn each_drum_has_its_own_colour_and_stands_on_the_stage() {
    for (at, drum) in DRUMS.iter().enumerate() {
        let [x, y, radius] = drum.at;
        assert!(x - radius >= 0.0 && x + radius <= WIDTH + 0.1, "{} is off the side", drum.name);
        assert!(y - radius >= 0.0 && y + radius <= HEIGHT, "{} is off the stage", drum.name);
        for other in &DRUMS[at + 1..] {
            assert!((drum.hue - other.hue).abs() >= 10.0, "{} and {} look alike", drum.name, other.name);
        }
    }
}

#[test]
fn what_has_no_place_on_the_stage_gets_a_pad_under_it() {
    let (all, height) = places(&kit());
    assert_eq!((all.len(), height), (DRUMS.len(), HEIGHT));
    // A second snare and a drum nobody knows.
    let second = Part {
        name: "Snare".into(),
        ..DRUMS[11].part()
    };
    let own = Part {
        name: "Trash lid".into(),
        hits: vec![Hit {
            name: "Hit".into(),
            low_key: 90,
            high_key: 90,
            cut: Cut::Nothing,
        }],
        ..Part::default()
    };
    let with = edit::all(
        &kit(),
        &[Action::AddPart { at: 0, part: second }, Action::AddPart { at: 0, part: own }],
    )
    .expect("two more");
    let (all, height) = places(&with);
    assert_eq!(all.len(), DRUMS.len() + 2);
    assert!(height > HEIGHT);
    let pads = &all[DRUMS.len()..];
    assert!(pads.iter().all(|place| place.look == Look::Pad && place.y > HEIGHT));
    assert_ne!(pads[0].x, pads[1].x);
    // Every part has exactly one place.
    for part in &with.parts {
        assert_eq!(all.iter().filter(|place| place.part == part.id).count(), 1);
    }
    assert_eq!(kinds_of(&with.parts[0]), &[] as &[&str]);
}

#[test]
fn a_part_is_known_by_its_name_then_by_its_key() {
    let named = Part {
        name: " Floor 1 ".into(),
        ..DRUMS[6].part()
    };
    assert_eq!(kinds_of(&named)[0], "floor tom 1");
    let keyed = Part {
        name: "Boom".into(),
        ..DRUMS[6].part()
    };
    assert_eq!(kinds_of(&keyed), ["kick"]);
}

#[test]
fn an_end_of_the_strengths_never_passes_the_other() {
    let span = Span {
        low: 40,
        full_low: 50,
        full_high: 90,
        high: 100,
    };
    let moved = edit::move_end(span, 0, 60.0);
    assert_eq!((moved.low, moved.full_low, moved.full_high, moved.high), (60, 70, 90, 100));
    let past = edit::move_end(span, 0, 120.0);
    assert_eq!((past.low, past.high), (100, 100));
    let under = edit::move_end(span, 1, 3.0);
    assert_eq!((under.low, under.high), (40, 40));
    for (end, to) in [(0, -5.0), (0, 1.0), (0, 64.0), (0, 200.0), (1, -5.0), (1, 64.0), (1, 200.0)] {
        for span in [span, Span::ALL, edit::move_end(span, 1, 41.0)] {
            let moved = edit::move_end(span, end, to);
            assert!(
                moved.low <= moved.full_low && moved.full_low <= moved.full_high && moved.full_high <= moved.high,
                "{moved:?}"
            );
        }
    }
    // All the way down again it is what everything has.
    assert_eq!(edit::move_end(edit::move_end(Span::ALL, 0, 30.0), 0, 1.0), Span::ALL);
}

#[test]
fn the_handle_taken_is_the_near_one() {
    let span = Span {
        low: 40,
        full_low: 40,
        full_high: 100,
        high: 100,
    };
    assert_eq!(
        (
            edit::nearest_end(span, 10.0),
            edit::nearest_end(span, 69.0),
            edit::nearest_end(span, 71.0)
        ),
        (0, 0, 1)
    );
    // Both on one strength can still be pulled apart, either way.
    let one = Span {
        low: 60,
        full_low: 60,
        full_high: 60,
        high: 60,
    };
    assert_eq!(
        (
            edit::nearest_end(one, 55.0),
            edit::nearest_end(one, 60.0),
            edit::nearest_end(one, 65.0)
        ),
        (0, 1, 1)
    );
}
