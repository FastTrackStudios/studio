use super::*;

#[test]
fn group_splits_a_bar_equally() {
    let ts = TimeSignature::common_time();
    let measures = parse_line("(C G)");
    assert_eq!(measures.len(), 1);
    assert_eq!(measures[0].chords.len(), 2);
    assert_eq!(measures[0].chords[0].full_symbol, "C");
    assert_eq!(measures[0].chords[0].duration.to_beats(ts), 2.0);
    assert_eq!(measures[0].chords[1].full_symbol, "G");
    assert_eq!(measures[0].chords[1].duration.to_beats(ts), 2.0);
}

#[test]
fn group_of_three_is_a_whole_measure_triplet() {
    let ts = TimeSignature::common_time();
    let measures = parse_line("(D Em G)");
    assert_eq!(measures.len(), 1);
    assert_eq!(measures[0].chords.len(), 3);
    for chord in &measures[0].chords {
        // Duration is stored at milli-beat resolution, so 4/3 lands on 1.333.
        assert!((chord.duration.to_beats(ts) - 4.0 / 3.0).abs() < 1e-3);
        // The notation carries a triplet so the engraver brackets it.
        match &chord.rhythm {
            ChordRhythm::Explicit(nd) => assert!(nd.tuplet.is_some(), "expected a tuplet on a triplet group member"),
            other => panic!("expected Explicit rhythm, got {other:?}"),
        }
    }
}

#[test]
fn group_is_one_element_among_bare_chords() {
    let ts = TimeSignature::common_time();
    let measures = parse_line_n("G C (Em D) G", 4);
    assert_eq!(measures.len(), 4);
    // The three bare chords each own a whole bar.
    assert_eq!(measures[0].chords[0].full_symbol, "G");
    assert_eq!(measures[0].chords[0].duration.to_beats(ts), 4.0);
    assert_eq!(measures[1].chords[0].full_symbol, "C");
    // The grouped bar holds both chords, half each.
    assert_eq!(measures[2].chords.len(), 2);
    assert_eq!(measures[2].chords[0].full_symbol, "Em");
    assert_eq!(measures[2].chords[0].duration.to_beats(ts), 2.0);
    assert_eq!(measures[2].chords[1].full_symbol, "D");
    assert_eq!(measures[2].chords[1].duration.to_beats(ts), 2.0);
    assert_eq!(measures[3].chords[0].full_symbol, "G");
}

#[test]
fn group_slash_target_sets_total_beats() {
    let ts = TimeSignature::common_time();
    // `(D Em)//` → two beats split one each.
    let measures = parse_line("(D Em)//");
    assert_eq!(measures[0].chords.len(), 2);
    assert_eq!(measures[0].chords[0].duration.to_beats(ts), 1.0);
    assert_eq!(measures[0].chords[1].duration.to_beats(ts), 1.0);
}

// --- `|` bar lines ----------------------------------------------------

#[test]
fn chords_inside_one_bar_split_it_evenly() {
    let ts = TimeSignature::common_time();
    // `| G C Em D |` → one bar, four chords, one beat each in 4/4.
    let measures = parse_line("| G C Em D |");
    assert_eq!(measures.len(), 1);
    assert_eq!(measures[0].chords.len(), 4);
    for (chord, name) in measures[0].chords.iter().zip(["G", "C", "Em", "D"]) {
        assert_eq!(chord.full_symbol, name);
        assert_eq!(chord.duration.to_beats(ts), 1.0);
    }
}

#[test]
fn bar_line_per_chord_is_one_chord_per_bar() {
    let ts = TimeSignature::common_time();
    // A leading `|` before each chord opens a fresh bar; each chord fills it.
    // Works with or without spaces around the bars.
    for line in ["|G |C |Em |D", "|G|C|Em|D"] {
        let measures = parse_line_n(line, 4);
        assert_eq!(measures.len(), 4, "line: {line}");
        for (m, name) in measures.iter().zip(["G", "C", "Em", "D"]) {
            assert_eq!(m.chords.len(), 1, "line: {line}");
            assert_eq!(m.chords[0].full_symbol, name);
            assert_eq!(m.chords[0].duration.to_beats(ts), 4.0);
        }
    }
}

#[test]
fn bars_split_independently() {
    let ts = TimeSignature::common_time();
    // `| G C | Em D | F |` → two half-bar pairs, then a whole-bar F.
    let measures = parse_line_n("| G C | Em D | F |", 3);
    assert_eq!(measures.len(), 3);
    assert_eq!(measures[0].chords[0].duration.to_beats(ts), 2.0);
    assert_eq!(measures[0].chords[1].duration.to_beats(ts), 2.0);
    assert_eq!(measures[1].chords[0].full_symbol, "Em");
    assert_eq!(measures[1].chords[1].duration.to_beats(ts), 2.0);
    assert_eq!(measures[2].chords[0].full_symbol, "F");
    assert_eq!(measures[2].chords[0].duration.to_beats(ts), 4.0);
}

/// A tempo, a meter, an ending or a key written in a bar between barlines
/// takes no beats: each bar keeps its one chord, and the mark is read.
#[test]
fn a_mark_between_barlines_takes_no_beats_and_is_read() {
    let chart = crate::text::chart::parse_chart("T - X\n#G 100bpm 4/4\n\nVS 4\nG | ->120 C | [1] D | #A E\n").expect("it reads");
    let measures = chart.sections[0].measures();
    assert_eq!(measures.len(), 4, "four bars of one chord");
    assert!(
        measures.iter().all(|m| m.chords.len() == 1),
        "{:?}",
        measures.iter().map(|m| m.chords.len()).collect::<Vec<_>>()
    );
    assert_eq!(chart.tempo_changes.len(), 1, "the tempo change is read");
    assert_eq!(chart.tempo_changes[0].position.total_duration.measure, 1, "on the second bar");
    assert_eq!(chart.tempo_changes[0].to_tempo.bpm, 120.0);
    assert_eq!(measures[2].volta_start.as_ref().map(|v| v.numbers.clone()), Some(vec![1]));
    let meter = crate::text::chart::parse_chart("T - X\n#G 100bpm 4/4\n\nVS 2\nG | T3/4 C\n").expect("it reads");
    assert_eq!(meter.sections[0].measures()[1].time_signature, (3, 4));
}

/// Bare chords share a bar of five or seven beats by its groups: each is
/// one note long, and the bar is one bar.
#[test]
fn bare_chords_share_an_odd_bar_by_its_groups() {
    for (meter, line, want) in [
        ("7/8", "G C | D", vec![vec![3.0, 4.0], vec![7.0]]),
        ("7/8", "| G C D | G |", vec![vec![3.0, 2.0, 2.0], vec![7.0]]),
        ("7/4", "G C | D", vec![vec![4.0, 3.0], vec![7.0]]),
        ("5/4", "G C | D", vec![vec![3.0, 2.0], vec![5.0]]),
        ("5/8", "G \"In\" C | D", vec![vec![3.0, 2.0], vec![5.0]]),
        ("6/8", "G C | D", vec![vec![3.0, 3.0], vec![6.0]]),
    ] {
        let chart = crate::text::chart::parse_chart(&format!("T - X\n#G 100bpm {meter}\n\nVS\n{line}\n")).expect("it reads");
        let ts = chart.time_signature.expect("a meter");
        let ts = TimeSignature::new(ts.numerator, ts.denominator);
        let lengths: Vec<Vec<f64>> = chart.sections[0]
            .measures()
            .iter()
            .map(|bar| bar.chords.iter().map(|chord| chord.duration.to_beats(ts)).collect())
            .collect();
        assert_eq!(lengths, want, "{meter}: {line}");
    }
}

/// In a bar of another meter the chords share that bar's beats: `G` in one
/// bar of 2/4 was a whole note, drawn as four slashes and played two beats
/// too long.
#[test]
fn bare_chords_share_the_beats_of_their_own_bar() {
    for (line, want) in [
        ("!T2/4 G | C | T3/4 F | C", vec![2.0, 4.0, 3.0, 3.0]),
        ("| G | !T2/4 \"In\" C D | C |", vec![4.0, 1.0, 1.0, 4.0]),
        ("| T3/4 G | T4/4 C D |", vec![3.0, 2.0, 2.0]),
    ] {
        let chart = crate::text::chart::parse_chart(&format!("T - X\n#G 100bpm 4/4\n\nVS\n{line}\n")).expect("it reads");
        let lengths: Vec<f64> = chart.sections[0]
            .measures()
            .iter()
            .flat_map(|bar| {
                let ts = TimeSignature::new(bar.time_signature.0.into(), bar.time_signature.1.into());
                bar.chords.iter().map(move |chord| chord.duration.to_beats(ts))
            })
            .collect();
        assert_eq!(lengths, want, "{line}");
    }
}
