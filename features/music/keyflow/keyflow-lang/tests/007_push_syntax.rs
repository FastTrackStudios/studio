use chord_chart::chart::types::ChordInstance;
use chord_chart::chord::ChordRhythm;
use chord_chart::sections::SectionType;

// Helper function to find a chord by symbol in a section
fn find_chord_by_symbol<'a>(section: &'a chord_chart::chart::ChartSection, symbol: &str) -> Option<&'a ChordInstance> {
    for measure in section.measures() {
        for chord in &measure.chords {
            if chord.full_symbol == symbol && chord.full_symbol != "s" {
                return Some(chord);
            }
        }
    }
    None
}

#[test]
fn test_push_syntax_anticipation() {
    let input = r#"Push Syntax Test - Demo
120bpm 4/4 #C

vs
'C Dm 'Em F
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart to show push notation
    println!("\n{}", chart);

    // Test metadata
    assert_eq!(chart.metadata.title, Some("Push Syntax Test".to_string()));
    assert_eq!(chart.metadata.artist, Some("Demo".to_string()));

    // Test sections
    assert_eq!(chart.sections.len(), 1);

    // Test Verse section
    let verse_section = &chart.sections[0];
    assert_eq!(verse_section.section.section_type, SectionType::Verse);

    // Find chords by symbol instead of index
    let chord_c = find_chord_by_symbol(verse_section, "C").expect("Should find C chord");
    assert_eq!(chord_c.full_symbol, "C");
    match chord_c.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Push for 'C, got {:?}", chord_c.push_pull),
    }

    // Check normal Dm (no push)
    let chord_dm = find_chord_by_symbol(verse_section, "Dm").expect("Should find Dm chord");
    assert_eq!(chord_dm.full_symbol, "Dm");
    assert_eq!(chord_dm.rhythm, ChordRhythm::Default);

    // Check push notation on 'Em
    let chord_em = find_chord_by_symbol(verse_section, "Em").expect("Should find Em chord");
    assert_eq!(chord_em.full_symbol, "Em");
    match chord_em.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Push for 'Em, got {:?}", chord_em.push_pull),
    }

    // Check normal F (no push)
    let chord_f = find_chord_by_symbol(verse_section, "F").expect("Should find F chord");
    assert_eq!(chord_f.full_symbol, "F");
    assert_eq!(chord_f.rhythm, ChordRhythm::Default);
}

#[test]
fn test_pull_syntax_delay() {
    let input = r#"Pull Syntax Test - Demo
120bpm 4/4 #C

vs
C' Dm Em' F
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart to show pull notation
    println!("\n{}", chart);

    // Test Verse section
    let verse_section = &chart.sections[0];
    assert_eq!(verse_section.measures().len(), 4);

    // Check pull notation on C'
    let chord1 = &verse_section.measures()[0].chords[0];
    assert_eq!(chord1.full_symbol, "C");
    match chord1.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Pull for C', got {:?}", chord1.push_pull),
    }

    // Check normal Dm (no pull)
    let chord2 = &verse_section.measures()[1].chords[0];
    assert_eq!(chord2.full_symbol, "Dm");
    assert_eq!(chord2.rhythm, ChordRhythm::Default);

    // Check pull notation on Em'
    let chord3 = &verse_section.measures()[2].chords[0];
    assert_eq!(chord3.full_symbol, "Em");
    match chord3.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Pull for Em', got {:?}", chord3.push_pull),
    }

    // Check normal F (no pull)
    let chord4 = &verse_section.measures()[3].chords[0];
    assert_eq!(chord4.full_symbol, "F");
    assert_eq!(chord4.rhythm, ChordRhythm::Default);
}

#[test]
fn test_double_apostrophe_push() {
    let input = r#"Double Push Test - Demo
120bpm 4/4 #C

vs
''C D ''Em F
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart
    println!("\n{}", chart);

    // Test Verse section
    let verse_section = &chart.sections[0];

    // Check double push on ''C (sixteenth note anticipation)
    let chord_c = find_chord_by_symbol(verse_section, "C").expect("Should find C chord");
    assert_eq!(chord_c.full_symbol, "C");
    match chord_c.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::sixteenth());
        }
        _ => panic!("Expected Push(Sixteenth) for ''C, got {:?}", chord_c.push_pull),
    }

    // Check double push on ''Em
    let chord_em = find_chord_by_symbol(verse_section, "Em").expect("Should find Em chord");
    assert_eq!(chord_em.full_symbol, "Em");
    match chord_em.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::sixteenth());
        }
        _ => panic!("Expected Push(Sixteenth) for ''Em, got {:?}", chord_em.push_pull),
    }
}

#[test]
fn test_triple_apostrophe_pull() {
    let input = r#"Triple Pull Test - Demo
120bpm 4/4 #C

vs
C''' D Em''' F
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart
    println!("\n{}", chart);

    // Test Verse section
    let verse_section = &chart.sections[0];

    // Check triple pull on C''' (32nd note delay)
    let chord1 = &verse_section.measures()[0].chords[0];
    assert_eq!(chord1.full_symbol, "C");
    match chord1.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::thirty_second());
        }
        _ => panic!("Expected Pull(ThirtySecond) for C''', got {:?}", chord1.push_pull),
    }

    // Check triple pull on Em'''
    let chord3 = &verse_section.measures()[2].chords[0];
    assert_eq!(chord3.full_symbol, "Em");
    match chord3.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::thirty_second());
        }
        _ => panic!("Expected Pull(ThirtySecond) for Em''', got {:?}", chord3.push_pull),
    }
}

#[test]
fn test_mixed_push_pull() {
    let input = r#"Mixed Push/Pull Test - Demo
120bpm 4/4 #C

vs
'C Dm' ''Em F'''
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart
    println!("\n{}", chart);

    // Test Verse section
    let verse_section = &chart.sections[0];

    // Check push on 'C (eighth note early)
    let chord_c = find_chord_by_symbol(verse_section, "C").expect("Should find C chord");
    assert_eq!(chord_c.full_symbol, "C");
    match chord_c.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Push(Eighth) for 'C"),
    }

    // Check pull on Dm' (eighth note late)
    let chord_dm = find_chord_by_symbol(verse_section, "Dm").expect("Should find Dm chord");
    assert_eq!(chord_dm.full_symbol, "Dm");
    match chord_dm.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::eighth());
        }
        _ => panic!("Expected Pull(Eighth) for D'"),
    }

    // Check push on ''Em (sixteenth note early)
    let chord_em = find_chord_by_symbol(verse_section, "Em").expect("Should find Em chord");
    assert_eq!(chord_em.full_symbol, "Em");
    match chord_em.push_pull {
        Some((true, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::sixteenth());
        }
        _ => panic!("Expected Push(Sixteenth) for ''Em"),
    }

    // Check pull on F''' (32nd note late)
    let chord_f = find_chord_by_symbol(verse_section, "F").expect("Should find F chord");
    assert_eq!(chord_f.full_symbol, "F");
    match chord_f.push_pull {
        Some((false, amount)) => {
            use chord_chart::chord::PushPullAmount;
            assert_eq!(amount, PushPullAmount::thirty_second());
        }
        _ => panic!("Expected Pull(ThirtySecond) for F'''"),
    }
}

#[test]
fn test_push_pull_with_slash_notation() {
    let input = r#"Push/Pull + Slashes Test - Demo
120bpm 4/4 #C

vs
'C//// D'// 'Em// F////
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart
    println!("\n{}", chart);

    // Test Verse section - measures may be grouped differently with push/pull
    let verse_section = &chart.sections[0];

    // Check 'C//// - push with slash notation
    // Note: push/pull is separate from rhythm notation
    // Find the first chord
    let mut found_c = false;
    for measure in verse_section.measures() {
        for chord in &measure.chords {
            if chord.full_symbol == "C" {
                // Should have push notation
                assert!(chord.push_pull.is_some());
                if let Some((is_push, _)) = chord.push_pull {
                    assert!(is_push, "Expected 'C to have push notation");
                }
                // Should also have slash rhythm
                assert!(matches!(chord.rhythm, ChordRhythm::Slashes { .. }));
                found_c = true;
                break;
            }
        }
        if found_c {
            break;
        }
    }
    assert!(found_c, "Should have found C chord");
}

#[test]
fn test_push_pull_with_scale_degrees() {
    let input = r#"Push/Pull Scale Degrees - Demo
120bpm 4/4 #C

vs
'1 '4 5' 6'
"#;

    let chart = keyflow_lang::parse(input).unwrap();

    // Display the chart
    println!("\n{}", chart);

    // Test Verse section
    let verse_section = &chart.sections[0];

    // All chords should parse correctly with push/pull
    let chord1 = find_chord_by_symbol(verse_section, "1").expect("Should find 1 chord");
    assert_eq!(chord1.full_symbol, "1"); // I chord (C major)

    let chord4 = find_chord_by_symbol(verse_section, "4").expect("Should find 4 chord");
    assert_eq!(chord4.full_symbol, "4"); // IV chord (F major)

    let chord5 = find_chord_by_symbol(verse_section, "5").expect("Should find 5 chord");
    assert_eq!(chord5.full_symbol, "5"); // V chord (G major)

    let chord6 = find_chord_by_symbol(verse_section, "6").expect("Should find 6 chord");
    assert_eq!(chord6.full_symbol, "6"); // vi chord (quality implied by key)
}

/// A push into the next bar after a bar ending in a rest takes its eighth
/// from the rest, not from the last chord before it: `G_4 A_4 r2 | 'D` is
/// G a beat, A a beat, the rest a beat and a half (the D sounds on the
/// and of 4). Before, A grew to a beat and a half and the bar held four
/// and a half beats.
#[test]
fn a_push_after_a_rest_takes_its_time_from_the_rest() {
    use chord_chart::chart::types::RhythmElement;
    use chord_chart::time::{MusicalPositionExt as _, TimeSignature};
    let chart = keyflow_lang::parse("S\n120bpm 4/4\n\nVS 2\nG_4 A_4 r2 'D\n").unwrap();
    let measures = chart.sections.iter().flat_map(|s| s.measures().iter()).collect::<Vec<_>>();
    let four = TimeSignature::new(4, 4);
    let beats = |m: usize| {
        measures[m]
            .rhythm_elements
            .iter()
            .map(|e| e.duration().to_beats(four))
            .collect::<Vec<_>>()
    };
    assert_eq!(beats(0), vec![1.0, 1.0, 1.5], "G, A, the rest");
    assert!(matches!(measures[0].rhythm_elements[2], RhythmElement::Rest(_)));
    assert_eq!(beats(0).iter().sum::<f64>() + 0.5, 4.0, "the push's eighth completes the bar");
    // A push after a chord still takes its time from the chord.
    let chart = keyflow_lang::parse("S\n120bpm 4/4\n\nVS 2\nG_2 A_2 'D\n").unwrap();
    let measures = chart.sections.iter().flat_map(|s| s.measures().iter()).collect::<Vec<_>>();
    assert_eq!(
        measures[0]
            .rhythm_elements
            .iter()
            .map(|e| e.duration().to_beats(four))
            .collect::<Vec<_>>(),
        vec![2.0, 2.5]
    );
}

/// A tempo change doesn't move the chart's opening tempo: `chart.tempo` is
/// the header's, each change runs from the one in force before it. (It
/// ended as the last `->N`, so a chart written back from its MIDI opened
/// at that tempo.)
#[test]
fn a_tempo_change_leaves_the_opening_tempo_the_header_s() {
    let chart = keyflow_lang::parse("S\n92bpm 4/4\n\nVS 2\nG\n->84bpm D\n\nCH 1\n->70bpm C\n").unwrap();
    assert_eq!(chart.tempo.as_ref().map(|t| t.bpm), Some(92.0));
    let changes: Vec<(Option<f64>, f64)> = chart
        .tempo_changes
        .iter()
        .map(|c| (c.from_tempo.as_ref().map(|t| t.bpm), c.to_tempo.bpm))
        .collect();
    assert_eq!(changes, vec![(Some(92.0), 84.0), (Some(84.0), 70.0)]);
}
