use keyflow_lang::text::chart::read_document;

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

#[test]
fn a_part_keeps_the_header_line_however_it_is_written() {
    for (line, moved) in [
        ("#G 100 BPM 4/4", "#A 100 BPM 4/4 treble\n"),
        ("#G 4=100 4/4", "#A 4=100 4/4 treble\n"),
        ("#Em 100bpm 4/4 ; live", "#F#m 100bpm 4/4 treble ; live\n"),
        ("#Emin 100bpm 4/4", "#F#m 100bpm 4/4 treble\n"),
        ("#em 100bpm 4/4", "#F#m 100bpm 4/4 treble\n"),
    ] {
        let part = part_of(&format!("Made Up\n{line}\n\nVS 1\nG\n"), &[2], "B♭ part", true).unwrap();
        assert!(part.text.contains(moved), "{}", part.text);
        let chart = keyflow_lang::text::chart::parse_chart(&part.text).unwrap();
        assert_eq!(chart.metadata.part_name.as_deref(), Some("B♭ part"), "{}", part.text);
        assert_eq!(chart.tempo.map(|tempo| tempo.bpm()), Some(100.0), "{}", part.text);
    }
}

#[test]
fn a_part_of_a_chart_with_no_title_or_key() {
    let part = part_of("VS 2\nG\nD\n", &[2], "B♭ part", true).unwrap();
    assert!(part.text.contains("VS 2\nA\nE\n"), "{}", part.text);
    assert_eq!((part.steps, part.semitones), (1, 2));
    let chart = keyflow_lang::text::chart::parse_chart(&part.text).unwrap();
    assert_eq!(chart.sections.len(), 1, "{}", part.text);
    assert_eq!(chart.metadata.part_name.as_deref(), Some("B♭ part"));
    assert_eq!(chart.metadata.title, None, "{}", part.text);
    let numbers = part_of("Made Up\n100bpm 4/4\n\nVS 2\n1\n4\n", &[-3, 9], "E♭ part", true).unwrap();
    assert!(numbers.text.contains("VS 2\n1\n4\n"), "{}", numbers.text);
    assert_eq!((numbers.steps, numbers.semitones), (-2, -3));
}

#[test]
fn notes_by_number_with_no_key_are_given_the_parts() {
    let part = part_of("Made Up\n4/4\n\nVS 1\n<< 1 ; m{ 1_4 3_4 5_4 1_4 } >>\n", &[2], "B♭ part", true).unwrap();
    let chart = keyflow_lang::text::chart::parse_chart(&part.text).unwrap();
    let key = chart.key_changes.last().map(|change| &change.to_key).or(chart.initial_key.as_ref());
    assert_eq!(key.map(|key| key.short_name()).as_deref(), Some("D"), "{}", part.text);
}

/// A tune by the key's numbers is moved as one by letters is, not to the
/// tonic nearest C in the new key.
#[test]
fn a_tune_in_numbers_keeps_its_octave() {
    let part = |key: &str, notes: &str, ways: &[i8]| {
        let text = format!("Made Up\n#{key} 100bpm 4/4\n\nVS 1\n<< 1 ; m{{ {notes} }} >>\n");
        part_of(&text, ways, "Their part", true).unwrap().text
    };
    let alto = part("C", "1_4 3_4 5_4 1_4", &[-3, 9]);
    let read = read_document(&alto).unwrap();
    let notes = &read.sections[0].measures()[0].melodies[0].notes;
    let heard: Vec<(&str, Option<u8>)> = notes.iter().map(|note| (note.pitch.as_str(), note.octave)).collect();
    assert_eq!(heard, [("A", Some(4)), ("C#", Some(5)), ("E", Some(5)), ("A", Some(5))], "{alto}");
    let tenor = part("F", "1_2 3_2", &[2]);
    let read = read_document(&tenor).unwrap();
    let notes = &read.sections[0].measures()[0].melodies[0].notes;
    let heard: Vec<(&str, Option<u8>)> = notes.iter().map(|note| (note.pitch.as_str(), note.octave)).collect();
    assert_eq!(heard, [("G", Some(4)), ("B", Some(4))], "{tenor}");
    // From the octave said for it.
    let high = "Made Up\n#F 100bpm 4/4\n\nVS 1\n\\octave 5\n<< 1 ; m{ 1_2 3_2 } >>\n";
    let high = part_of(high, &[2], "Their part", true).unwrap().text;
    let read = read_document(&high).unwrap();
    let octaves: Vec<Option<u8>> = read.sections[0].measures()[0].melodies[0]
        .notes
        .iter()
        .map(|note| note.octave)
        .collect();
    assert_eq!(octaves, [Some(5), Some(5)], "{high}");
    // And from where the line before it ended.
    let two = "Made Up\n#G 100bpm 4/4\n\nVS 2\n\\octave 5\nm{ 1_2 3_2 }\nm{ 1_2 3_2 }\n";
    let two = part_of(two, &[-3, 9], "Their part", true).unwrap().text;
    let read = read_document(&two).unwrap();
    let bars = read.sections[0].measures();
    let tune = |bar: usize| -> Vec<(String, Option<u8>)> {
        bars[bar].melodies[0]
            .notes
            .iter()
            .map(|note| (note.pitch.clone(), note.octave))
            .collect()
    };
    assert_eq!(tune(0), [("E".to_owned(), Some(4)), ("G#".to_owned(), Some(4))], "{two}");
    assert_eq!(tune(1), tune(0), "{two}");
}
