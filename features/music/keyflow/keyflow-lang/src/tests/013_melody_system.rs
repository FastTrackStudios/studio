//! Test 013: Melody System
//!
//! Tests the melody notation system including:
//! - m{ } melody blocks
//! - $varName melody references
//! - Scale degrees (1-7)
//! - Octave modifiers (' and ,)
//! - Relative pitch mode

#[test]
fn test_melody_variable_definition() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
mainRiff = m{ C_8 D_8 E_4 }
Cmaj7/// Dm7/// Em7/// Fmaj7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    // Should have the melody variable defined
    assert!(chart.melody_variables.get("mainRiff").is_some());

    let melody = chart.melody_variables.get("mainRiff").unwrap();
    assert_eq!(melody.notes.len(), 3);
    assert_eq!(melody.notes[0].pitch, "C");
    assert_eq!(melody.notes[1].pitch, "D");
    assert_eq!(melody.notes[2].pitch, "E");
}

#[test]
fn test_inline_melody_in_chord_line() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
Cmaj7/// m{ C_8 D_8 E_4 F_4 } Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    // The measure should have a melody attached
    let first_measure = &chart.sections[0].measures()[0];
    assert_eq!(first_measure.melodies.len(), 1);

    let melody = &first_measure.melodies[0];
    assert_eq!(melody.notes.len(), 4);
}

#[test]
fn test_parallel_measure_container_parses() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
<< Cmaj7/// ; m{ r2 r4t Bb4t B4t } >> | Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    let first_measure = &chart.sections[0].measures()[0];

    assert_eq!(first_measure.chords.len(), 1);
    assert_eq!(first_measure.melodies.len(), 1);
    assert_eq!(first_measure.chords[0].full_symbol, "Cmaj7");
    // Post-processing resolves relative melody notes to absolute octaves (via
    // `resolve_melody_octaves`), which Display renders with the `:` octave form.
    // From the default C4 reference, Bb and B both resolve to octave 3.
    assert_eq!(format!("{}", first_measure.melodies[0]), "m{ r2 r4t Bb:34t B:34t }");
}

#[test]
#[ignore = "lineage divergence: MIDI-import/chart-Display canonicality undecided"]
fn test_parallel_measure_container_round_trips() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
<< Cmaj7/// ; m{ r2 r4t Bb4t B4t } >> | Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    let rendered = format!("{}", chart);

    // Octaves are resolved to absolute during post-processing and render via `:`.
    assert!(rendered.contains("<< Cmaj7/// ; m{ r2 r4t Bb:34t B:34t } >>"));
}

#[test]
fn test_melody_variable_reference() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
mainRiff = m{ C_8 D_8 E_4 }
Cmaj7/// $mainRiff Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    // The melody variable should be defined
    assert!(chart.melody_variables.get("mainRiff").is_some());

    // The first measure should have the melody attached via reference
    let first_measure = &chart.sections[0].measures()[0];
    assert_eq!(first_measure.melodies.len(), 1);
}

#[test]
fn test_melody_with_scale_degrees() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
riff = m{ 1_4 3_4 5_4 1'_4 }
Cmaj7/// $riff
"#;

    let chart = crate::parse(input).unwrap();

    let melody = chart.melody_variables.get("riff").unwrap();
    assert_eq!(melody.notes.len(), 4);

    // 1 = C, 3 = E, 5 = G
    assert_eq!(melody.notes[0].pitch, "C");
    assert_eq!(melody.notes[0].scale_degree, Some(1));

    assert_eq!(melody.notes[1].pitch, "E");
    assert_eq!(melody.notes[1].scale_degree, Some(3));

    assert_eq!(melody.notes[2].pitch, "G");
    assert_eq!(melody.notes[2].scale_degree, Some(5));

    // 1' should be C with octave up modifier
    assert_eq!(melody.notes[3].pitch, "C");
    assert_eq!(melody.notes[3].scale_degree, Some(1));
    assert_eq!(melody.notes[3].octave_modifier, chord_chart::chart::OctaveModifier::Up);
}

#[test]
fn test_melody_with_octave_modifiers() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
riff = m{ C_4 G'_4 C,_4 E_4 }
Cmaj7///
"#;

    let chart = crate::parse(input).unwrap();

    let melody = chart.melody_variables.get("riff").unwrap();
    assert_eq!(melody.notes.len(), 4);

    // G' should have octave up modifier
    assert_eq!(melody.notes[1].pitch, "G");
    assert_eq!(melody.notes[1].octave_modifier, chord_chart::chart::OctaveModifier::Up);

    // C, should have octave down modifier
    assert_eq!(melody.notes[2].pitch, "C");
    assert_eq!(melody.notes[2].octave_modifier, chord_chart::chart::OctaveModifier::Down);
}

#[test]
fn test_melody_with_accidentals() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
blues = m{ C_4 Eb_4 F_4 F#_4 G_4 Bb_4 C'_4 }
Cmaj7///
"#;

    let chart = crate::parse(input).unwrap();

    let melody = chart.melody_variables.get("blues").unwrap();
    assert_eq!(melody.notes.len(), 7);

    assert_eq!(melody.notes[1].pitch, "Eb");
    assert_eq!(melody.notes[3].pitch, "F#");
    assert_eq!(melody.notes[5].pitch, "Bb");
}

#[test]
fn test_melody_with_rests() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
phrase = m{ C_4 r_4 E_4 r_4 }
Cmaj7///
"#;

    let chart = crate::parse(input).unwrap();

    let melody = chart.melody_variables.get("phrase").unwrap();
    assert_eq!(melody.notes.len(), 4);

    assert!(!melody.notes[0].is_rest());
    assert!(melody.notes[1].is_rest());
    assert!(!melody.notes[2].is_rest());
    assert!(melody.notes[3].is_rest());
}

#[test]
fn test_melody_with_dotted_notes() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
swing = m{ C_4. D_8 E_4. F_8 }
Cmaj7///
"#;

    let chart = crate::parse(input).unwrap();

    let melody = chart.melody_variables.get("swing").unwrap();
    assert_eq!(melody.notes.len(), 4);

    assert!(melody.notes[0].dotted);
    assert!(!melody.notes[1].dotted);
    assert!(melody.notes[2].dotted);
    assert!(!melody.notes[3].dotted);
}

#[test]
fn test_multiple_melodies_in_chart() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
intro = m{ C_4 D_4 E_4 F_4 }
outro = m{ G_4 F_4 E_4 D_4 }
Cmaj7/// $intro Dm7/// $outro
"#;

    let chart = crate::parse(input).unwrap();

    // Both melodies should be defined
    assert!(chart.melody_variables.get("intro").is_some());
    assert!(chart.melody_variables.get("outro").is_some());

    // First measure should have intro melody
    let first_measure = &chart.sections[0].measures()[0];
    assert_eq!(first_measure.melodies.len(), 1);

    // Second measure should have outro melody
    let second_measure = &chart.sections[0].measures()[1];
    assert_eq!(second_measure.melodies.len(), 1);
}

#[test]
fn test_melody_round_trip() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
mainRiff = m{ C_8 D_8 E_4 F_4 }
Cmaj7/// $mainRiff Dm7/// Em7/// Fmaj7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("Original parsed chart:");
    println!("{}", chart);

    // Serialize the chart
    let syntax = chart.to_syntax();
    println!("Serialized syntax:");
    println!("{}", syntax);

    // Re-parse the serialized syntax
    let reparsed = crate::parse(&syntax).unwrap();
    println!("Re-parsed chart:");
    println!("{}", reparsed);

    // Verify the melody variable exists in both
    assert!(chart.melody_variables.get("mainRiff").is_some());
    assert!(reparsed.melody_variables.get("mainRiff").is_some());

    // Verify the melody content matches
    let original_melody = chart.melody_variables.get("mainRiff").unwrap();
    let reparsed_melody = reparsed.melody_variables.get("mainRiff").unwrap();
    assert_eq!(original_melody.notes.len(), reparsed_melody.notes.len());
}

#[test]
fn test_inline_melody_serialization() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
Cmaj7/// m{ C_4 E_4 G_4 C'_4 } Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    let syntax = chart.to_syntax();
    println!("Serialized: {}", syntax);

    // The syntax should contain the inline melody block
    assert!(syntax.contains("m{"));
    assert!(syntax.contains("}"));
}

/// A melody opens in the clef its notes sit in, unless one is named; a chart
/// of slashes stays in the bass.
#[test]
fn a_melody_names_its_clef_by_its_notes() {
    use chord_chart::chart::ChartClef;
    let clef = |header: &str, bars: &str| {
        crate::parse(format!("Tune - Test\n#C 96bpm 4/4{header}\n\nVS 2\n{bars}\n").as_str())
            .expect("the chart parses")
            .clef()
    };
    let high = "<< C ; m{ C:44 E:44 G:42 } >>\n<< G ; m{ B:34 D:44 G:42 } >>";
    let low = "<< C ; m{ C:34 E:34 G:32 } >>\n<< G ; m{ G:22 D:42 } >>";
    assert_eq!(clef("", high), ChartClef::Treble);
    assert_eq!(clef("", low), ChartClef::Bass);
    assert_eq!(clef("", "C //// G ////"), ChartClef::Bass);
    assert_eq!(clef(" bass", high), ChartClef::Bass);
    assert_eq!(clef(" alto", low), ChartClef::Alto);
}

/// Each bar of `line`, one of notes among bars of chords, as its chords and
/// how many notes it has.
fn bars_of(line: &str, count: usize) -> Vec<(String, usize)> {
    let chart = crate::text::chart::parse_chart(&format!("T\n#D 72bpm 4/4 treble\n\nVS {count}\n{line}\n")).expect("it reads");
    let bars = chart.sections.iter().flat_map(|section| section.measures());
    bars.map(|bar| {
        let chords = bar
            .chords
            .iter()
            .filter(|chord| chord.full_symbol != "s")
            .map(|chord| chord.full_symbol.clone());
        let notes = bar.melodies.iter().map(|melody| melody.notes.len()).sum();
        (chords.collect::<Vec<_>>().join(" "), notes)
    })
    .collect()
}

#[test]
fn notes_between_barlines_are_in_their_own_bar() {
    let says = |bars: &[(&str, usize)]| {
        bars.iter()
            .map(|(chords, notes)| ((*chords).to_owned(), *notes))
            .collect::<Vec<_>>()
    };
    let notes = "m{ D:44 F#:44 E:42 }";
    assert_eq!(bars_of(&format!("C | {notes} | D"), 3), says(&[("C", 0), ("", 3), ("D", 0)]));
    assert_eq!(bars_of(&format!("C // D // | {notes}"), 2), says(&[("C D", 0), ("", 3)]));
    // The first on its line, and the rest of the line after it.
    assert_eq!(bars_of(&format!("{notes} | D"), 2), says(&[("", 3), ("D", 0)]));
    assert_eq!(bars_of(&format!("{notes} | {notes} | D"), 3), says(&[("", 3), ("", 3), ("D", 0)]));
    // Beside the chord they are played over, as before.
    assert_eq!(bars_of(&format!("C | D {notes} | D"), 3), says(&[("C", 0), ("D", 3), ("D", 0)]));
    assert_eq!(bars_of(&format!("|: C | {notes} | D :|"), 3), says(&[("C", 0), ("", 3), ("D", 0)]));
    // The last before a repeat sign, and before a `%`.
    assert_eq!(bars_of(&format!("|: C | {notes} :|"), 2), says(&[("C", 0), ("", 3)]));
    assert_eq!(
        bars_of(&format!("C | {notes} % | D"), 4),
        says(&[("C", 0), ("", 3), ("", 3), ("D", 0)])
    );
    // After a rest that begins the bar.
    assert_eq!(bars_of("C | r2 m{ D:44 E:44 } | D", 3), says(&[("C", 0), ("", 2), ("D", 0)]));
}

#[test]
fn a_section_played_again_in_another_key_keeps_its_chords_and_notes() {
    let text = "T\n#G 72bpm 4/4 treble\n\nVS 4\nGmaj7 // Em //\nD/F# // Asus4 //\n<< C ; m{ G:44 F#:44 B:42 } >>\nBb\n\nCH 1 #A\nA\n\nVS\n";
    let chart = crate::text::chart::parse_chart(text).expect("it reads");
    let again = chart.sections.last().expect("the verse again").measures();
    let chords: Vec<String> = again
        .iter()
        .flat_map(|bar| &bar.chords)
        .map(|chord| chord.full_symbol.clone())
        .collect();
    assert_eq!(chords, ["Amaj7", "F#m", "E/G#", "Bsus4", "D", "C"]);
    let notes: Vec<(String, Option<u8>)> = again[2].melodies[0]
        .notes
        .iter()
        .map(|note| (note.pitch.clone(), note.octave))
        .collect();
    assert_eq!(
        notes,
        [("A".to_owned(), Some(4)), ("G#".to_owned(), Some(4)), ("C#".to_owned(), Some(5))]
    );
}

/// The verse `line` in G, played again under A: its chords as they are
/// shown, and its melodies.
fn again_in_a(line: &str, bars: usize) -> (Vec<String>, Vec<String>) {
    let text = format!("T\n#G 72bpm 4/4 treble\n\nVS {bars}\n{line}\n\nCH 1 #A\nA\n\nVS\n");
    let chart = crate::text::chart::parse_chart(&text).expect("it reads");
    let again = chart.sections.last().expect("the verse again").measures();
    let shown = |chord: &crate::text::chart::types::ChordInstance| chord.display_override.clone().unwrap_or(chord.full_symbol.clone());
    (
        again.iter().flat_map(|bar| &bar.chords).map(shown).collect(),
        again.iter().flat_map(|bar| &bar.melodies).map(ToString::to_string).collect(),
    )
}

#[test]
fn what_a_section_played_again_in_another_key_shows() {
    // Bars left blank stay blank, a bass shown alone is the new bass, and a
    // chord held under a figure isn't printed again.
    assert_eq!(again_in_a("G | C", 4).0, ["A", "D", "s", "s"]);
    assert_eq!(again_in_a("G // /B //", 1).0, ["A", "/C#"]);
    let held = again_in_a("G 4-3 ///", 2).0;
    assert!(held.contains(&String::new()), "{held:?}");
    // Grace notes move with their note, notes with no octave stay beside the
    // one before, and degrees say the same in every key.
    let notes = |line: &str| again_in_a(line, 1).1.concat();
    assert!(
        notes("m{ G:42-grace:F#4 A:42 }").contains("A:42-grace:G#4"),
        "{}",
        notes("m{ G:42-grace:F#4 A:42 }")
    );
    assert!(notes("m{ F_2 G_2 }").contains("G:42 A:42"), "{}", notes("m{ F_2 G_2 }"));
    assert!(notes("m{ 1:42 5:42 }").contains("1:4_2 5:4_2"), "{}", notes("m{ 1:42 5:42 }"));
}

#[test]
fn a_cell_of_two_bars_gives_each_its_own_text() {
    let texts = |line: &str| {
        let text = format!("T\n#D 72bpm 4/4 treble\n\nVS\n{line}\n");
        let chart = crate::text::chart::parse_chart(&text).expect("it reads");
        let bars = chart.sections.iter().flat_map(|section| section.measures());
        bars.map(|bar| {
            bar.source_span
                .map_or("", |span| &text[span.start..span.start + span.len])
                .to_owned()
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(texts("C % | G"), ["C", "%", "G"]);
    assert_eq!(texts("C // G // Am | F"), ["C // G //", "Am", "F"]);
    assert_eq!(texts("C m{ D:41 } G m{ E:41 } | F"), ["C m{ D:41 }", "G m{ E:41 }", "F"]);
    // Beside a block, where the bars after a cell's first were dropped.
    let block = "<< C // F // ; m{ D:51 } >>";
    assert_eq!(
        texts(&format!("F // Bb // C // F // | {block} | F")),
        ["F // Bb //", "C // F //", block, "F"]
    );
    assert_eq!(texts(&format!("C | Dm % | {block}")), ["C", "Dm", "%", block]);
    // Text at a bar's end is that bar's: it opens no other.
    assert_eq!(texts("C \"hey\" | G"), ["C \"hey\"", "G"]);
    assert_eq!(texts("C \"hey\" | G %"), ["C \"hey\"", "G", "%"]);
    assert_eq!(texts("C \"a\" | \"b\" | G %")[0], "C \"a\"");
    // What a line's `x2` plays again has no text, and `x2` is no bar's.
    let block = "<< C ; m{ D:51 } >>";
    assert_eq!(texts(&format!("{block} x2")), [block, ""]);
    assert_eq!(texts(&format!("\"Hit\" {block} x2")), [&format!("\"Hit\" {block}"), ""]);
    assert_eq!(texts(&format!("{block} | G | x2")), [block, "G", "", ""]);
    assert_eq!(texts("| C | G | x2"), ["C", "G", "", ""]);
    assert_eq!(texts("\\duration /\nC // F // | G | x2"), ["C // F //", "G", "", ""]);
    assert_eq!(texts("C | x2"), ["C", ""]);
    assert_eq!(texts("\"it's | here\" C F | G"), ["\"it's | here\" C F", "G"]);
    assert_eq!(texts("\\duration /\n\"Segno\" |: C // F // | G :|"), ["C // F //", "G"]);
    // Words before a repeat's sign, or a `%`, are its first bar's.
    assert_eq!(texts("C | \"Tracks\" % | F"), ["C", "\"Tracks\" %", "F"]);
    assert_eq!(texts("\"Segno\" |: C | G :| F"), ["C", "G", "F"]);
    assert_eq!(texts("| \"Drums\" |: G | F :|"), ["\"Drums\"", "G", "F"]);
    // A line that sets something is no bar either.
    assert_eq!(texts(&format!("\\octave 4\n\"Hit\" {block} | D % | G")), ["", "", "", ""]);
    assert_eq!(texts("\\duration /\n|: C // F // | G :|"), ["C // F //", "G"]);
    // Rewritten to be read, a line's bars have no text rather than another's.
    assert_eq!(texts(&format!("\"Hit\" {block} | D % | G")), ["", "", "", ""]);
    assert_eq!(texts("|: C % | G :|"), ["", "", ""]);
}

/// A bar of notes alone after `|:` is where the repeat starts, not the bar
/// after it too.
#[test]
fn a_repeat_starts_on_its_first_bar_of_notes() {
    let text = "T\n#D 72bpm 4/4 treble\n\nVS\n|: m{ D:41 } | C | G :|\n";
    let chart = crate::text::chart::parse_chart(text).expect("it reads");
    let starts: Vec<bool> = chart.sections[0]
        .measures()
        .iter()
        .map(|bar| bar.start_repeat == chord_chart::chart::RepeatMark::Forward)
        .collect();
    assert_eq!(starts, [true, false, false]);
}

/// A repeat's signs are read under a default length too, with their count.
#[test]
fn a_repeat_under_a_default_length_is_one() {
    let text = "T\n#D 72bpm 4/4 treble\n\nVS\n\\duration /\n\"Segno\" |: C // F // | G :|x3: A\n";
    let chart = crate::text::chart::parse_chart(text).expect("it reads");
    let bars = chart.sections[0].measures();
    let signs: Vec<(bool, usize, usize)> = bars
        .iter()
        .map(|bar| {
            let starts = bar.start_repeat == chord_chart::chart::RepeatMark::Forward;
            (starts, bar.repeat_count, bar.staff_text.len())
        })
        .collect();
    assert_eq!(signs, [(true, 1, 1), (false, 3, 0), (true, 1, 0)]);
}

/// `x2` plays the whole line again, whatever is on it.
#[test]
fn a_line_with_a_block_or_a_default_length_is_played_again() {
    let bars = |lines: &str| {
        let chart = crate::text::chart::parse_chart(&format!("T\n#D 72bpm 4/4 treble\n\nVS\n{lines}\n")).expect("it reads");
        let bars: Vec<(String, bool)> = chart.sections[0]
            .measures()
            .iter()
            .map(|bar| (bar.chords[0].full_symbol.clone(), bar.source_span.is_some()))
            .collect();
        bars
    };
    let twice = [
        ("C".to_owned(), true),
        ("G".to_owned(), true),
        ("C".to_owned(), false),
        ("G".to_owned(), false),
    ];
    assert_eq!(bars("C | G x2"), twice);
    assert_eq!(bars("<< C ; m{ D:51 } >> | G x2"), twice);
    assert_eq!(bars("<< C ; m{ D:51 } >> x2"), [twice[0].clone(), twice[2].clone()]);
    assert_eq!(bars("\\duration /\nC // G // | G x2").len(), 4);
    // The meter a line sets is the one its `x^` counts in.
    let filled = "T\n#D 72bpm 4/4 treble\n\nVS 8\n<< T3/4 C ; m{ D_2. } >> x^\n";
    let chart = crate::text::chart::parse_chart(filled).expect("it reads");
    assert_eq!(chart.sections[0].measures().len(), 8);
}
