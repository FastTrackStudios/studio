use midi_item::MidiItemAction;

use super::*;

const CHART: &str = "Song - Band\nTranscribed By Someone\n#Db 90bpm 4/4\n\nCount 2\n\nVS 4\nDb // Bbm7 //\nGb_2 'Ab_2\nr4 >Db_4 C#m7/G# //\nF7(b9)\n";

/// Every feature the owner's charts use, in one made-up chart.
const EVERYTHING: &str = "Made Up - Nobody\nTranscribed By Someone\n#A 120bpm 4/4\n\\repeat_chord_symbols = clusters\n\nCount 2\n\nIN 2\n\"Keys only\" A\n%\n\nVS 4 (soft)\ndyn mp\n@drums \"Brushes\"\nA // 'E //\nF#m_2 ~ F#m_4 r4\nhairpin < 1..4\nD // E \\fermata //\n->110 A\n[lyrics lrc]\n@1 Ama- @1:3 zing @2 grace\n\nCH 6 #Bb\nBb Gm x2\n!T3/4 Eb_2.\nF_2 r4\n\n[Tag] 1\n<< Bb ; m{ D:58 F:58 Bb:44 } >>\n";

fn parse(text: &str) -> Chart {
    keyflow_lang::text::chart::parse_document(text).unwrap_or_else(|e| panic!("{e}\n{text}")).0
}

fn round_trip(text: &str) -> (Chart, Chart, String) {
    let chart = parse(text);
    let midi = write(&chart, &written_bars(&chart));
    let back = read(&midi).unwrap();
    (chart, parse(&back), back)
}

#[test]
fn a_chart_reads_back_from_its_midi() {
    let (chart, back, text) = round_trip(CHART);
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
}

#[test]
fn every_feature_the_owners_charts_use_comes_back() {
    let (chart, back, text) = round_trip(EVERYTHING);
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
    let used = shape::shape(&chart).features();
    for feature in [Feature::Cue, Feature::StaffText, Feature::Dynamic, Feature::Hairpin, Feature::KeyChange, Feature::TempoChange, Feature::Lyrics, Feature::Melody, Feature::Push, Feature::Articulation, Feature::Rest, Feature::Repeat, Feature::Simile, Feature::Meter] {
        assert!(used.contains(&feature), "the sample uses {feature:?}");
    }
}

use shape::Feature;

#[test]
fn every_note_is_spelt_as_its_chord_says() {
    let chart = parse("Song - Band\n#Ab 90bpm 4/4\n\nVS 3\nDb\nA\nC#m7/G#\n");
    let midi = write(&chart, &written_bars(&chart));
    let spelt = |start: i64| -> Vec<String> {
        let mut notes: Vec<&Note> = midi.notes.values().filter(|n| n.start == start).collect();
        notes.sort_by_key(|n| n.pitch);
        notes.iter().map(|n| n.spelling.unwrap().to_string()).collect()
    };
    assert_eq!(spelt(0), ["Db", "F", "Ab"]);
    assert_eq!(spelt(3840), ["A", "C#", "E"], "the third of A major is C#, not Db, in a flat key");
    assert_eq!(spelt(7680), ["C#", "E", "G#", "B"], "the root as the chart gave it");
    assert_eq!(misspelt_notes(&midi), 0);
}

#[test]
fn a_chord_whose_notes_moved_is_renamed_on_its_new_root() {
    let chart = parse("Song - Band\n#C 90bpm 4/4\n\nVS 2\nC#m7_2 G_2\nF\n");
    let midi = write(&chart, &written_bars(&chart));
    let chord: Vec<NoteId> = midi.notes.iter().filter(|(_, n)| n.start == 0).map(|(id, _)| *id).collect();
    // Up a minor second, as the MIDI editor transposes: C#m7 becomes Dm7.
    let moved = midi.apply(&MidiItemAction::TransposeNotes { id: item::ItemId(1), notes: chord.clone().into(), semitones: 1 }).unwrap();
    let text = read(&moved).unwrap();
    assert!(text.contains("Dm7_2 G_2"), "{text}");
    // Spelt by its root note when that says: a person chose Ebb.
    let root = *chord.iter().min_by_key(|id| midi.notes[id].pitch).unwrap();
    let chosen = moved.apply(&MidiItemAction::SetNoteSpelling { id: item::ItemId(1), note: root, spelling: Spelling::parse("Ebb").unwrap() }).unwrap();
    assert!(read(&chosen).unwrap().contains("Ebbm7_2"), "an explicit spelling wins");
}

#[test]
fn a_chord_whose_notes_were_shortened_is_written_with_the_length_they_have() {
    let chart = parse("Song - Band\n#C 90bpm 4/4\n\nVS 1\nC_2 G_2\n");
    let midi = write(&chart, &written_bars(&chart));
    let first: Vec<NoteId> = midi.notes.iter().filter(|(_, n)| n.start == 0).map(|(id, _)| *id).collect();
    let mut shorter = midi.clone();
    for id in first {
        shorter.notes.get_mut(&id).unwrap().length = 960;
    }
    let text = read(&shorter).unwrap();
    assert!(text.contains("C_4 G_2"), "{text}");
}

#[test]
fn a_melody_is_spelt_notes_on_its_own_channel() {
    let chart = parse("Song - Band\n#C 90bpm 4/4\n\nVS 1\n<< C ; m{ C#:48 Db:48 E:42 } >>\n");
    let midi = write(&chart, &written_bars(&chart));
    let melody: Vec<(u8, String)> = midi.notes.values().filter(|n| n.channel == MELODY_CHANNEL).map(|n| (n.pitch, n.spelling.unwrap().to_string())).collect();
    assert_eq!(melody, [(61, "C#".to_string()), (61, "Db".to_string()), (64, "E".to_string())], "one pitch, two spellings, kept");
    // A melody note moved in the MIDI is written where it is now.
    let id = *midi.notes.iter().find(|(_, n)| n.channel == MELODY_CHANNEL && n.pitch == 64).unwrap().0;
    let moved = midi.apply(&MidiItemAction::TransposeNotes { id: item::ItemId(1), notes: vec![id].into(), semitones: 1 }).unwrap();
    assert!(read(&moved).unwrap().contains("F:42"), "{}", read(&moved).unwrap());
}

#[test]
fn an_item_without_bars_isnt_a_chart() {
    assert_eq!(read(&MidiItem::new()), Err(NotAChart::NoBars));
}

#[test]
fn written_symbols_drop_marks_pushes_and_lengths() {
    for (token, symbol) in [(">'Cb6add9_4", "Cb6add9"), ("'_4G", "G"), ("''tC#m", "C#m"), ("G'", "G"), (">.C/E_8.", "C/E"), ("':5Ab7", "Ab7")] {
        assert_eq!(written_symbol(token).as_deref(), Some(symbol), "{token}");
    }
    assert_eq!(push_beats("'"), 0.5);
    assert_eq!(push_beats("''"), 0.25);
    assert_eq!(push_beats("'_4"), 1.0);
    assert!((push_beats("'t") - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(written_length(1.5).as_deref(), Some("4."));
    assert_eq!(written_length(0.3), None);
}

/// The chart's MIDI as a pianist plays it: each chord a bass note low and
/// a close voicing in the middle, the voices moving as little as they can,
/// the melody as written.
#[test]
fn a_chart_is_voiced_for_the_piano_bass_low_and_the_voices_close() {
    let chart = parse("Voiced - Test\n#C 120bpm 4/4\n\nVS 3\nC\nF\nG/B\n");
    let notation = write(&chart, &written_bars(&chart));
    let heard = piano::piano(&notation);
    let mut chords: std::collections::BTreeMap<i64, Vec<u8>> = std::collections::BTreeMap::new();
    for note in heard.notes.values() {
        chords.entry(note.start).or_default().push(note.pitch);
    }
    let chords: Vec<Vec<u8>> = chords.into_values().map(|mut pitches| {
        pitches.sort_unstable();
        pitches
    }).collect();
    assert_eq!(chords.len(), 3, "{chords:?}");
    for chord in &chords {
        assert!((38..=49).contains(&chord[0]), "the bass low: {chords:?}");
        assert!(chord[1..].iter().all(|pitch| (52..=76).contains(pitch)), "the voicing in the middle: {chords:?}");
        assert!(chord[1] - chord[0] >= 5, "the bass apart from the voicing: {chords:?}");
    }
    assert_eq!(chords[0][0] % 12, 0, "C's bass is C");
    assert_eq!(chords[2][0] % 12, 11, "G/B's bass is B");
    let classes = |chord: &[u8]| {
        let mut classes: Vec<u8> = chord[1..].iter().map(|pitch| pitch % 12).collect();
        classes.sort_unstable();
        classes
    };
    assert_eq!(classes(&chords[0]), [0, 4, 7], "C's tones");
    assert_eq!(classes(&chords[1]), [0, 5, 9], "F's tones");
    // C to F: the common tone stays, the others move a step or two.
    let moved: u32 = chords[0][1..].iter().zip(&chords[1][1..]).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    assert!(moved <= 4, "the voices lead: {:?} to {:?}", &chords[0][1..], &chords[1][1..]);
}

#[test]
fn a_long_rest_comes_back_as_one() {
    for meter in ["4/4", "3/4", "6/8", "5/4"] {
        for line in ["R1*4\nC", "C\n\"Drums\" R1*3\nG", "|: R1*2 | C :|", "C\nG\n\\break R1*2\n\\pageBreak G", "^\"D.S. al Coda\" R1*8", "R1*2\nr1\nC", "->90 R1*2\nT2/4 R1*3\nC"] {
            let text = format!("Song - Band\n#Db 90bpm {meter}\n\nCount 1\n\nVS\n{}\n", if meter == "4/4" { line.to_owned() } else { line.replace("\nr1", "") });
            let (chart, back, written) = round_trip(&text);
            assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}\ncame back\n{written}");
            assert!(shape::shape(&back).features().contains(&Feature::LongRest), "{written}");
        }
    }
}

#[test]
fn a_downbeat_pushed_over_the_barline_comes_back() {
    for push in ["'", "''", ">'"] {
        for bars in ["PG // D // | C | C // r2 | Em", "G // D // | PC | C // r2 | Em", "G | C | C // r2 | PEm"] {
            let (chart, back, text) = round_trip(&format!("Song - Band\n#G 100bpm 4/4\n\nVS 4\n{}\n\nCH 1\n{push}C\n", bars.replace('P', push)));
            assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{push} {bars}\ncame back\n{text}");
        }
    }
}

/// Where each chord sounds, in quarter notes: a pushed one its note value
/// early, the others on their beats, in every meter.
#[test]
fn a_pushed_chord_sounds_its_note_value_early() {
    let starts = |meter: &str, line: &str| {
        let chart = parse(&format!("Song - Band\n#C 90bpm {meter}\n\nVS 2\n{line}\n"));
        let midi = write(&chart, &written_bars(&chart));
        let mut starts: Vec<f64> = midi.notes.values().map(|note| note.start as f64 / 960.0).collect();
        starts.sort_by(f64::total_cmp);
        starts.dedup();
        starts
    };
    assert_eq!(starts("4/4", "C // 'D // | F // G //"), [0.0, 1.5, 4.0, 6.0]);
    assert_eq!(starts("4/4", "C // D // | 'F // G //"), [0.0, 2.0, 3.5, 6.0]);
    assert_eq!(starts("4/4", "C // D // | ''F // ''G //"), [0.0, 2.0, 3.75, 5.75]);
    assert_eq!(starts("6/8", "C_4. 'D_4. | 'F_4. G_4."), [0.0, 1.0, 2.5, 4.5]);
    assert_eq!(starts("7/8", "C_2 D_4. | 'F_2 G_4."), [0.0, 2.0, 3.0, 5.5]);
}

/// A pulled chord sounds its note value late, the others on their beats, and
/// the chart comes back with its pulls.
#[test]
fn a_pulled_chord_sounds_its_note_value_late_and_comes_back() {
    for (line, wanted) in [
        ("C // D' // | F // G //", [0.0, 2.5, 4.0, 6.0]),
        ("C // D // | F' // G''  //", [0.0, 2.0, 4.5, 6.25]),
        ("C' // D // | F // G' //", [0.5, 2.0, 4.0, 6.5]),
        ("C_2 D_2' | F' // 'G //", [0.0, 2.5, 4.5, 5.5]),
    ] {
        let (chart, back, text) = round_trip(&format!("Song - Band\n#C 90bpm 4/4\n\nVS 2\n{line}\n"));
        assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{line}\ncame back\n{text}");
        let midi = write(&chart, &written_bars(&chart));
        let mut starts: Vec<f64> = midi.notes.values().map(|note| note.start as f64 / 960.0).collect();
        starts.sort_by(f64::total_cmp);
        starts.dedup();
        assert_eq!(starts, wanted, "{line}");
    }
}

#[test]
fn a_second_verse_comes_back_as_its_own_lane() {
    let lanes = "[lyrics 1]\n@1 First I went @2 down the @3 ri- ver\n@4 bank\n[lyrics 2]\n@1 Then I came @2:3 back with the @3 rain\n";
    let (chart, back, text) = round_trip(&format!("Song - Band\n#G 100bpm 4/4\n\nVS 4\nG\nC\nD\nG\n{lanes}\nCH 1\nC\n[lyrics lrc]\n@1 Hold on\n"));
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
    assert!(text.contains("[lyrics 2]\n@1 Then I came"), "{text}");
}
