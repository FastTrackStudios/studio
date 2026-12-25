// Duration trait removed - unused

#[test]
fn test_section_padding_to_declared_length() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
Cmaj7/// Dm7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    let section = &chart.sections[0];

    // Section declared as 8 measures, but only has 2 measures of chords
    // Should be padded with 6 space measures
    assert_eq!(section.measures().len(), 8, "Section should have exactly 8 measures");

    // First two measures have actual chords
    assert!(!section.measures()[0].chords.is_empty());
    assert_eq!(section.measures()[0].chords[0].full_symbol, "Cmaj7");
    assert!(!section.measures()[1].chords.is_empty());
    assert_eq!(section.measures()[1].chords[0].full_symbol, "Dm7");

    // Remaining measures should contain space chords "s"
    for i in 2..8 {
        assert!(!section.measures()[i].chords.is_empty(), "Measure {} should have a space chord", i);
        assert_eq!(
            section.measures()[i].chords[0].full_symbol,
            "s",
            "Measure {} should be a space chord",
            i
        );
    }

    // Check absolute positions
    let all_chords: Vec<_> = section.measures().iter().flat_map(|m| &m.chords).collect();

    // Should have 8 chords total (2 actual + 6 space)
    assert_eq!(all_chords.len(), 8);

    // Dm7 (second chord) starts its own bar, though the one before it is a
    // beat short.
    assert_eq!(all_chords[1].position.total_duration.measure, 1);
    assert_eq!(all_chords[1].position.total_duration.beat, 0);

    // The last space chord starts the eighth bar.
    let last_space = all_chords.last().unwrap();
    assert_eq!(last_space.full_symbol, "s");
    assert_eq!(last_space.position.total_duration.measure, 7);
    assert_eq!(last_space.position.total_duration.beat, 0);
}

#[test]
fn test_positions_continue_after_padded_section() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
Cmaj7/// Dm7///

CH 4
Em7/// Fmaj7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    assert_eq!(chart.sections.len(), 2);

    // Verse: 8 measures (2 with chords, 6 empty)
    assert_eq!(chart.sections[0].measures().len(), 8);

    // Chorus should start at measure 8 (after the padded verse)
    let chorus_first_chord = chart.sections[1]
        .measures()
        .iter()
        .flat_map(|m| &m.chords)
        .next()
        .expect("Chorus should have chords");

    assert_eq!(chorus_first_chord.position.total_duration.measure, 8);
    assert_eq!(chorus_first_chord.position.total_duration.beat, 0);
    assert_eq!(chorus_first_chord.position.total_duration.subdivision, 0);
}

#[test]
fn test_basic_absolute_positions() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS
Cmaj7/// Dm7/// Em7/// Fmaj7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    let section = &chart.sections[0];
    assert_eq!(section.measures().len(), 4);

    // Each chord is 3 beats (///) in 4/4 time, in a bar of its own: each
    // starts its bar.
    let chords: Vec<_> = section.measures().iter().flat_map(|m| &m.chords).collect();

    assert_eq!(chords.len(), 4);

    // First chord at beginning
    assert_eq!(chords[0].position.total_duration.measure, 0);
    assert_eq!(chords[0].position.total_duration.beat, 0);
    assert_eq!(chords[0].position.total_duration.subdivision, 0);

    for (bar, chord) in (0..).zip(&chords) {
        assert_eq!(chord.position.total_duration.measure, bar);
        assert_eq!(chord.position.total_duration.beat, 0);
    }
}

#[test]
fn test_absolute_positions_with_time_signature_change() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS
Cmaj7/// Dm7/// 6/8 Em7/. Fmaj7/.
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    let section = &chart.sections[0];
    let chords: Vec<_> = section.measures().iter().flat_map(|m| &m.chords).collect();

    assert_eq!(chords.len(), 4);

    // Each starts its bar, the 6/8 bar's second a dotted slash later.
    let places: Vec<_> = chords
        .iter()
        .map(|chord| {
            let at = &chord.position.total_duration;
            (at.measure, at.beat, at.subdivision)
        })
        .collect();
    assert_eq!(places, [(0, 0, 0), (1, 0, 0), (2, 0, 0), (2, 1, 500)]);
}

#[test]
fn test_cue_positions_match_chord_positions() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 8
Cmaj7/// @keys "here" Dm7/// Em7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    let section = &chart.sections[0];

    // Find the measure with the cue
    let cue_measure = section
        .measures()
        .iter()
        .find(|m| !m.text_cues.is_empty())
        .expect("Should have a measure with cues");

    // The cue should be at the same position as the chord in that measure
    assert!(!cue_measure.chords.is_empty());
    let chord_position = &cue_measure.chords[0].position;

    // The second bar's first beat, though the first is a beat short.
    assert_eq!(chord_position.total_duration.measure, 1);
    assert_eq!(chord_position.total_duration.beat, 0);
    assert_eq!(chord_position.total_duration.subdivision, 0);
}

#[test]
fn test_positions_across_sections() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
Cmaj7/// Dm7///

CH 4
Em7/// Fmaj7///
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    assert_eq!(chart.sections.len(), 2);

    // Verse chords
    let verse_chords: Vec<_> = chart.sections[0].measures().iter().flat_map(|m| &m.chords).collect();

    assert_eq!(verse_chords[0].position.total_duration.measure, 0);
    assert_eq!(verse_chords[1].position.total_duration.measure, 1);
    assert_eq!(verse_chords[1].position.total_duration.beat, 0);

    // The verse is 4 measures (2 chords and 2 spaces), so the chorus starts
    // at the fifth.
    let chorus_chords: Vec<_> = chart.sections[1].measures().iter().flat_map(|m| &m.chords).collect();

    // First chorus chord starts where verse ended
    assert_eq!(chorus_chords[0].position.total_duration.measure, 4);
    assert_eq!(chorus_chords[0].position.total_duration.beat, 0);

    // Second chorus chord
    assert_eq!(chorus_chords[1].position.total_duration.measure, 5);
    assert_eq!(chorus_chords[1].position.total_duration.beat, 0);
}

#[test]
fn test_positions_with_push_pull() {
    let input = r#"
Test Song - Artist
120bpm 4/4 #C

VS 4
Cmaj7//// 'Dm7////
"#;

    let chart = crate::parse(input).unwrap();
    println!("{}", chart);

    let section = &chart.sections[0];
    let chords: Vec<_> = section.measures().iter().flat_map(|m| &m.chords).collect();

    // With push, there might be a space inserted, but positions should still be sequential
    // The pushed chord should still have a position
    for (i, chord) in chords.iter().enumerate() {
        println!(
            "Chord {}: {} at {}.{}.{}",
            i,
            chord.full_symbol,
            chord.position.total_duration.measure,
            chord.position.total_duration.beat,
            chord.position.total_duration.subdivision
        );
    }

    // All chords should have valid positions
    for chord in chords {
        let pos = &chord.position.total_duration;
        // Check that position is non-negative
        assert!(pos.measure >= 0 && pos.beat >= 0 && pos.subdivision >= 0);
    }
}

/// Where each chord of `lines` sounds, as `bar.beat.thousandths`.
fn places(lines: &str) -> Vec<String> {
    let chart = crate::parse(&format!("T\n#C 100bpm 4/4\n\nVS\n{lines}\n")).unwrap();
    let chords = chart.sections.iter().flat_map(|s| s.measures()).flat_map(|m| &m.chords);
    chords
        .map(|chord| {
            let at = &chord.position.total_duration;
            format!("{} {}.{}.{}", chord.full_symbol, at.measure, at.beat, at.subdivision)
        })
        .collect()
}

#[test]
fn a_bar_that_is_not_full_moves_no_chord_after_it() {
    assert_eq!(places("C | F_2 G_4 | Am"), ["C 0.0.0", "F 1.0.0", "G 1.2.0", "Am 2.0.0"]);
    assert_eq!(places("C | m{ C:42 D:42 } | G"), ["C 0.0.0", "G 2.0.0"]);
}

#[test]
fn a_push_sounds_at_the_end_of_the_bar_before() {
    assert_eq!(places("C | F | !T3/4 'G | Am"), ["C 0.0.0", "F 1.0.0", "G 1.2.500", "Am 3.0.0"]);
    assert_eq!(places("!T1/4 pickup C\n'Am | F"), ["C 0.0.0", "Am 0.3.500", "F 2.0.0"]);
}

/// A push is as long as it is in its own bar, whatever meter the section
/// opens in.
#[test]
fn a_push_after_a_pickup_keeps_its_length() {
    let chart = crate::parse("T\n#C 100bpm 4/4\n\nVS\n!T1/4 pickup C\n'Am | F\n").unwrap();
    let bars = chart.sections[0].measures();
    let lasts = |bar: usize| {
        (
            bars[bar].chords[0].duration.measure,
            bars[bar].chords[0].duration.beat,
            bars[bar].chords[0].duration.subdivision,
        )
    };
    assert_eq!((lasts(1), lasts(2)), ((0, 3, 500), (1, 0, 0)));
}
