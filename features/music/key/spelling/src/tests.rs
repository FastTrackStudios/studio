use alloc::{string::ToString, vec, vec::Vec};

use proptest::prelude::*;

use super::*;

fn s(text: &str) -> Spelling {
    Spelling::parse(text).unwrap_or_else(|| panic!("{text}"))
}

fn key(text: &str) -> KeySignature {
    match text.strip_suffix('m') {
        Some(tonic) => KeySignature::new(s(tonic), true),
        None => KeySignature::new(s(text), false),
    }
}

#[test]
fn spellings_read_and_write_back() {
    for text in ["C", "C#", "Db", "F##", "Ebb", "B", "Cb", "E#"] {
        assert_eq!(s(text).to_string(), text);
    }
    assert_eq!(s("Fx"), s("F##"));
    assert_eq!(s("B♭"), s("Bb"));
    assert_eq!(s("c#"), s("C#"));
    for bad in ["", "H", "C###", "Cbbb", "C#b?", "Cq"] {
        assert_eq!(Spelling::parse(bad), None, "{bad}");
    }
    assert_eq!(serde_json::to_string(&s("Db")).unwrap(), "\"Db\"");
    assert_eq!(serde_json::from_str::<Spelling>("\"C#\"").unwrap(), s("C#"));
    assert!(serde_json::from_str::<Spelling>("\"Q\"").is_err());
}

#[test]
fn the_schema_lists_every_spelling() {
    let schema = serde_json::to_value(schemars::schema_for!(Spelling)).unwrap();
    let names = schema["enum"].as_array().unwrap();
    assert_eq!(names.len(), 35);
    assert!(names.iter().all(|n| Spelling::parse(n.as_str().unwrap()).is_some()));
    assert_eq!(names[0], "Cbb");
}

#[test]
fn c_sharp_and_d_flat_are_one_pitch_two_spellings() {
    assert_eq!(s("C#").pitch_class(), s("Db").pitch_class());
    assert_ne!(s("C#"), s("Db"));
    assert_eq!(s("B#").pitch_class(), 0);
    assert_eq!(s("Cb").pitch_class(), 11);
    assert!(s("Db").names(61) && !s("Db").names(62));
}

#[test]
fn key_signatures_count_their_sharps_and_flats() {
    for (name, sharps) in [
        ("C", 0),
        ("G", 1),
        ("F#", 6),
        ("C#", 7),
        ("F", -1),
        ("Db", -5),
        ("Gb", -6),
        ("Am", 0),
        ("Em", 1),
        ("Dm", -1),
        ("Bbm", -5),
        ("G#m", 5),
        ("D#", 9),
    ] {
        assert_eq!(key(name).sharps(), sharps, "{name}");
        if (-7..=7).contains(&sharps) {
            assert_eq!(KeySignature::from_sharps(sharps, key(name).minor), key(name), "{name}");
        }
    }
}

#[test]
fn a_key_is_named_with_the_fewest_accidentals() {
    let major: Vec<String> = (0..12).map(|pc| KeySignature::fewest(pc, false).name()).collect();
    assert_eq!(major, ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"]);
    let minor: Vec<String> = (0..12).map(|pc| KeySignature::fewest(pc, true).name()).collect();
    assert_eq!(minor, ["Cm", "C#m", "Dm", "D#m", "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm"]);
}

#[test]
fn a_scale_has_each_letter_once() {
    let names = |k: &str| key(k).scale().iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(names("Eb"), ["Eb", "F", "G", "Ab", "Bb", "C", "D"]);
    assert_eq!(names("C#"), ["C#", "D#", "E#", "F#", "G#", "A#", "B#"]);
    assert_eq!(names("F#m"), ["F#", "G#", "A", "B", "C#", "D", "E"]);
    assert_eq!(names("Gb"), ["Gb", "Ab", "Bb", "Cb", "Db", "Eb", "F"]);
}

#[test]
fn the_key_signature_spells_what_isnt_a_chord_tone() {
    let spelt = |k: &str, pc: u8| key(k).spell(pc).to_string();
    // Scale tones as the scale writes them.
    assert_eq!(spelt("Db", 1), "Db");
    assert_eq!(spelt("A", 1), "C#");
    assert_eq!(spelt("Gb", 11), "Cb");
    // Outside the scale: the fewer accidentals first.
    assert_eq!(spelt("G", 5), "F", "the flat seventh of G is F, not E#");
    assert_eq!(spelt("F", 11), "B", "the #4 of F is B");
    // A tie goes the signature's way...
    assert_eq!(spelt("D", 3), "D#");
    assert_eq!(spelt("Eb", 4), "E", "E natural in Eb: no tie, the natural wins");
    assert_eq!(spelt("C", 1), "Db");
    assert_eq!(spelt("C", 10), "Bb");
    // ...except a raised degree.
    assert_eq!(spelt("C", 6), "F#");
    assert_eq!(spelt("Am", 8), "G#", "the leading tone of A minor");
    assert_eq!(spelt("Am", 6), "F#");
    assert_eq!(spelt("Am", 1), "C#", "the major third (picardy) of A minor");
    assert_eq!(spelt("Am", 10), "Bb");
}

#[test]
fn a_chord_spells_its_own_tones() {
    let tones = |semitones: &[u8]| chord_tones(semitones);
    let spelt = |root: &str, semitones: &[u8], pc: u8| {
        let tones = tones(semitones);
        Chord {
            root: s(root),
            tones: &tones,
        }
        .spell(pc)
        .map(|s| s.to_string())
    };
    assert_eq!(spelt("A", &[4, 7], 1).as_deref(), Some("C#"), "the third of A major is C#, not Db");
    assert_eq!(spelt("Db", &[4, 7], 5).as_deref(), Some("F"));
    assert_eq!(spelt("C#", &[4, 7], 5).as_deref(), Some("E#"));
    assert_eq!(spelt("C", &[4, 7, 10, 13], 1).as_deref(), Some("Db"), "a b9 is a flat");
    assert_eq!(spelt("C", &[4, 7, 10, 18], 6).as_deref(), Some("F#"), "a #11 a sharp");
    assert_eq!(spelt("C", &[4, 7, 10, 15], 3).as_deref(), Some("D#"), "a #9 beside a major third");
    assert_eq!(spelt("C", &[3, 6, 10], 6).as_deref(), Some("Gb"), "m7b5: a flat five");
    assert_eq!(spelt("C", &[4, 8], 8).as_deref(), Some("G#"), "aug: a sharp five");
    assert_eq!(spelt("C", &[3, 6, 9], 9).as_deref(), Some("Bbb"), "dim7: a double-flat seventh");
    assert_eq!(spelt("C", &[4, 7], 2), None, "not a tone of the chord");
}

#[test]
fn an_explicit_spelling_wins_then_the_chord_then_the_region_then_the_key() {
    let a_major = chord_tones(&[4, 7]);
    let chord = Chord {
        root: s("A"),
        tones: &a_major,
    };
    let flat_key = Some(key("Ab"));
    // Explicit beats everything, even the chord's theory.
    let spelt = spell(
        1,
        Some(s("Db")),
        &Context {
            key: flat_key,
            chord: Some(chord),
            chosen: &[],
        },
    );
    assert_eq!(spelt, s("Db"));
    // An explicit spelling of another pitch is no spelling of this one.
    assert_eq!(
        spell(
            1,
            Some(s("D")),
            &Context {
                key: flat_key,
                ..Context::default()
            }
        ),
        s("Db")
    );
    // Chord beats the region's choice.
    assert_eq!(
        spell(
            1,
            None,
            &Context {
                key: flat_key,
                chord: Some(chord),
                chosen: &[s("Db")]
            }
        ),
        s("C#")
    );
    // The region's choice beats the key.
    assert_eq!(
        spell(
            1,
            None,
            &Context {
                key: Some(key("E")),
                chord: None,
                chosen: &[s("Db")]
            }
        ),
        s("Db")
    );
    // And the key decides last.
    assert_eq!(
        spell(
            1,
            None,
            &Context {
                key: Some(key("E")),
                ..Context::default()
            }
        ),
        s("C#")
    );
}

#[test]
fn a_choice_holds_for_the_rest_of_its_region() {
    let mut region = Region::new(Some(key("E")));
    assert_eq!(region.spell(61, None, None), s("C#"));
    assert_eq!(region.spell(73, Some(s("Db")), None), s("Db"));
    assert_eq!(region.spell(49, None, None), s("Db"), "chosen Db: Db the whole time there");
    let d_flat = chord_tones(&[4, 7]);
    let a = Chord {
        root: s("A"),
        tones: &d_flat,
    };
    assert_eq!(region.spell(61, None, Some(a)), s("C#"), "unless the theory there says C#");
    assert_eq!(region.chosen(), [s("Db")]);
    region.choose(s("C#"));
    assert_eq!(region.chosen(), [s("C#")], "one choice per pitch class");
    assert_eq!(
        Region::new(Some(key("E"))).spell(61, None, None),
        s("C#"),
        "a new region starts again"
    );
}

#[test]
fn transposition_moves_the_letter_by_the_interval() {
    assert_eq!(s("Db").transposed(Interval::MAJOR_THIRD), s("F"));
    assert_eq!(s("C#").transposed(Interval::MAJOR_THIRD), s("E#"));
    assert_eq!(
        s("B##").transposed(Interval::MAJOR_THIRD),
        s("E#"),
        "beyond a double sharp: the next letter"
    );
    assert_eq!(s("Fb").transposed(Interval::new(-1, -1)), s("Eb"));
    assert_eq!(s("Gbb").transposed(Interval::new(-1, -2)), s("Fbb"));
    assert_eq!(s("Gb").transposed(Interval::for_semitones(-1)), s("F"));
    assert_eq!(
        s("C").transposed(Interval::for_semitones(6)),
        s("F#"),
        "the tritone is an augmented fourth"
    );
    assert_eq!(s("Eb").transposed(Interval::for_semitones(-14)), s("Db"));
    assert_eq!(Interval::between(s("Db"), s("F")), Interval::MAJOR_THIRD);
    assert_eq!(key("Db").transposed(Interval::for_semitones(2)), key("Eb"));
}

#[test]
fn simplifying_keeps_double_accidentals() {
    assert_eq!(s("F##").simplified(), s("F##"));
    assert_eq!(Spelling::new(Letter::C, 3).simplified(), s("D#"));
    assert_eq!(Spelling::new(Letter::F, -3).simplified(), s("Ebb"));
    assert_eq!(Spelling::from_fifths(-5), s("Db"));
    assert_eq!(Spelling::plain(61, true), s("C#"));
    assert_eq!(Spelling::plain(61, false), s("Db"));
}

proptest! {
    #[test]
    fn every_spelling_names_the_pitch_it_was_asked_for(pitch in 0u8..128, sharps in -7i32..=7, minor: bool, explicit in proptest::option::of(0usize..35)) {
        let all: Vec<Spelling> = Letter::ALL.iter().flat_map(|l| (-2..=2).map(move |a| Spelling::new(*l, a))).collect();
        let explicit = explicit.map(|n| all[n]);
        let k = KeySignature::from_sharps(sharps, minor);
        let spelt = spell(pitch, explicit, &Context { key: Some(k), ..Context::default() });
        prop_assert!(spelt.names(pitch));
        prop_assert!(spelt.is_valid());
        if let Some(e) = explicit.filter(|e| e.names(pitch)) {
            prop_assert_eq!(spelt, e);
        }
    }

    #[test]
    fn transposing_up_and_back_returns_the_spelling(n in 0usize..35, semitones in -24i32..=24) {
        let all: Vec<Spelling> = Letter::ALL.iter().flat_map(|l| (-1..=1).map(move |a| Spelling::new(*l, a))).collect();
        let start = all[n % all.len()];
        let interval = Interval::for_semitones(semitones);
        let there = start.transposed(interval);
        prop_assert!(there.is_valid());
        prop_assert_eq!(i32::from(there.pitch_class()), (i32::from(start.pitch_class()) + semitones).rem_euclid(12));
        // Within single accidentals nothing is simplified, so it comes back.
        if there.accidental.abs() <= 2 && start.moved(interval).accidental.abs() <= 2 {
            prop_assert_eq!(there.transposed(interval.inverse()), start);
        }
    }
}

#[test]
fn the_crate_names_letters_both_ways() {
    for letter in Letter::ALL {
        assert_eq!(Letter::from_char(letter.name()), Some(letter));
        assert_eq!(Letter::at(letter.index() + 7), letter);
    }
    let _ = vec![0u8];
}
