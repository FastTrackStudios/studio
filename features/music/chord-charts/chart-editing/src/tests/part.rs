use crate::part_of;

const TUNE: &str = "Made Up - Nobody\n#C 100bpm 4/4\n\nVS 2\nm{ C:44 D:44 E:44 F:44 }\nm{ G:42 C:52 }\n";

#[test]
fn a_part_is_moved_named_and_in_treble() {
    let part = part_of(TUNE, &[2], "B♭ part", true).unwrap();
    assert_eq!((part.steps, part.semitones), (1, 2));
    assert!(
        part.text.contains("#D 100bpm 4/4 treble\n") && part.text.contains("\\part \"B♭ part\"\n"),
        "{}",
        part.text
    );
    assert!(part.text.contains("m{ D:44 E:44 F#:44 G:44 }"), "{}", part.text);
    let chart = keyflow_lang::text::chart::parse_chart(&part.text).unwrap();
    assert_eq!(chart.metadata.part_name.as_deref(), Some("B♭ part"));
    assert_eq!(chart.sections.len(), 1);
}

#[test]
fn its_melody_is_in_the_octave_that_sits_on_the_staff() {
    // A low tune goes up a sixth for E♭, a high one down a third; chords alone go the shorter way.
    let by = |text: &str| {
        part_of(text, &[-3, 9], "E♭ part", true)
            .map(|part| (part.steps, part.semitones))
            .unwrap()
    };
    assert_eq!(by(TUNE), (5, 9));
    assert_eq!(by("Made Up\n#C 100bpm 4/4\n\nVS 1\nm{ C:54 D:54 E:54 F:54 }\n"), (-2, -3));
    assert_eq!(by("Made Up\n#C 100bpm 4/4\n\nVS 2\nC | F\n"), (-2, -3));
}

#[test]
fn a_part_s_letters_are_counted_between_its_keys() {
    // B up a tone is written D♭, as a chart names it: two letters up.
    let steps = |key: &str| {
        part_of(&format!("Made Up\n{key} 100bpm 4/4\n\nVS 1\n1\n"), &[2], "B♭ part", true)
            .unwrap()
            .steps
    };
    assert_eq!((steps("#B"), steps("bBb"), steps("#G")), (2, 1, 1));
}
