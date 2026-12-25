use midi_item::MidiItemAction;

use super::*;

const CHART: &str =
    "Song - Band\nTranscribed By Someone\n#Db 90bpm 4/4\n\nCount 2\n\nVS 4\nDb // Bbm7 //\nGb_2 'Ab_2\nr4 >Db_4 C#m7/G# //\nF7(b9)\n";

/// Every feature the owner's charts use, in one made-up chart.
const EVERYTHING: &str = "Made Up - Nobody\nTranscribed By Someone\n#A 120bpm 4/4\n\\repeat_chord_symbols = clusters\n\nCount 2\n\nIN 2\n\"Keys only\" A\n%\n\nVS 4 (soft)\ndyn mp\n@drums \"Brushes\"\nA // 'E //\nF#m_2 ~ F#m_4 r4\nhairpin < 1..4\nD // E \\fermata //\n->110 A\n[lyrics lrc]\n@1 Ama- @1:3 zing @2 grace\n\nCH 6 #Bb\nBb Gm x2\n!T3/4 Eb_2.\nF_2 r4\n\n[Tag] 1\n<< Bb ; m{ D:58 F:58 Bb:44 } >>\n";

fn parse(text: &str) -> Chart {
    keyflow_lang::text::chart::parse_document(text)
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .0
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
    for feature in [
        Feature::Cue,
        Feature::StaffText,
        Feature::Dynamic,
        Feature::Hairpin,
        Feature::KeyChange,
        Feature::TempoChange,
        Feature::Lyrics,
        Feature::Melody,
        Feature::Push,
        Feature::Articulation,
        Feature::Rest,
        Feature::Repeat,
        Feature::Simile,
        Feature::Meter,
    ] {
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
    let moved = midi
        .apply(&MidiItemAction::TransposeNotes {
            id: item::ItemId(1),
            notes: chord.clone().into(),
            semitones: 1,
        })
        .unwrap();
    let text = read(&moved).unwrap();
    assert!(text.contains("Dm7_2 G_2"), "{text}");
    // Spelt by its root note when that says: a person chose Ebb.
    let root = *chord.iter().min_by_key(|id| midi.notes[id].pitch).unwrap();
    let chosen = moved
        .apply(&MidiItemAction::SetNoteSpelling {
            id: item::ItemId(1),
            note: root,
            spelling: Spelling::parse("Ebb").unwrap(),
        })
        .unwrap();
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
    let melody: Vec<(u8, String)> = midi
        .notes
        .values()
        .filter(|n| n.channel == MELODY_CHANNEL)
        .map(|n| (n.pitch, n.spelling.unwrap().to_string()))
        .collect();
    assert_eq!(
        melody,
        [(61, "C#".to_string()), (61, "Db".to_string()), (64, "E".to_string())],
        "one pitch, two spellings, kept"
    );
    // A melody note moved in the MIDI is written where it is now.
    let id = *midi
        .notes
        .iter()
        .find(|(_, n)| n.channel == MELODY_CHANNEL && n.pitch == 64)
        .unwrap()
        .0;
    let moved = midi
        .apply(&MidiItemAction::TransposeNotes {
            id: item::ItemId(1),
            notes: vec![id].into(),
            semitones: 1,
        })
        .unwrap();
    assert!(read(&moved).unwrap().contains("F:42"), "{}", read(&moved).unwrap());
}

#[test]
fn an_item_without_bars_isnt_a_chart() {
    assert_eq!(read(&MidiItem::new()), Err(NotAChart::NoBars));
}

#[test]
fn written_symbols_drop_marks_pushes_and_lengths() {
    for (token, symbol) in [
        (">'Cb6add9_4", "Cb6add9"),
        ("'_4G", "G"),
        ("''tC#m", "C#m"),
        ("G'", "G"),
        (">.C/E_8.", "C/E"),
        ("':5Ab7", "Ab7"),
    ] {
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
    let chords: Vec<Vec<u8>> = chords
        .into_values()
        .map(|mut pitches| {
            pitches.sort_unstable();
            pitches
        })
        .collect();
    assert_eq!(chords.len(), 3, "{chords:?}");
    for chord in &chords {
        assert!((38..=49).contains(&chord[0]), "the bass low: {chords:?}");
        assert!(
            chord[1..].iter().all(|pitch| (52..=76).contains(pitch)),
            "the voicing in the middle: {chords:?}"
        );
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
    let moved: u32 = chords[0][1..]
        .iter()
        .zip(&chords[1][1..])
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum();
    assert!(moved <= 4, "the voices lead: {:?} to {:?}", &chords[0][1..], &chords[1][1..]);
}

#[test]
fn a_long_rest_comes_back_as_one() {
    for meter in ["4/4", "3/4", "6/8", "5/4"] {
        for line in [
            "R1*4\nC",
            "C\n\"Drums\" R1*3\nG",
            "|: R1*2 | C :|",
            "C\nG\n\\break R1*2\n\\pageBreak G",
            "^\"D.S. al Coda\" R1*8",
            "R1*2\nr1\nC",
            "\\doubleBar C\n\\dashedBar R1*3\n\\finalBar G",
            "->90 R1*2\nT2/4 R1*3\nC",
        ] {
            let text = format!(
                "Song - Band\n#Db 90bpm {meter}\n\nCount 1\n\nVS\n{}\n",
                if meter == "4/4" {
                    line.to_owned()
                } else {
                    line.replace("\nr1", "")
                }
            );
            let (chart, back, written) = round_trip(&text);
            assert_eq!(
                shape::shape(&chart).differences(&shape::shape(&back)),
                [],
                "{text}\ncame back\n{written}"
            );
            assert!(shape::shape(&back).features().contains(&Feature::LongRest), "{written}");
        }
    }
}

#[test]
fn a_downbeat_pushed_over_the_barline_comes_back() {
    for push in ["'", "''", ">'"] {
        for bars in [
            "PG // D // | C | C // r2 | Em",
            "G // D // | PC | C // r2 | Em",
            "G | C | C // r2 | PEm",
        ] {
            let (chart, back, text) = round_trip(&format!(
                "Song - Band\n#G 100bpm 4/4\n\nVS 4\n{}\n\nCH 1\n{push}C\n",
                bars.replace('P', push)
            ));
            assert_eq!(
                shape::shape(&chart).differences(&shape::shape(&back)),
                [],
                "{push} {bars}\ncame back\n{text}"
            );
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
        assert_eq!(
            shape::shape(&chart).differences(&shape::shape(&back)),
            [],
            "{line}\ncame back\n{text}"
        );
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
    let (chart, back, text) = round_trip(&format!(
        "Song - Band\n#G 100bpm 4/4\n\nVS 4\nG\nC\nD\nG\n{lanes}\nCH 1\nC\n[lyrics lrc]\n@1 Hold on\n"
    ));
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
    assert!(text.contains("[lyrics 2]\n@1 Then I came"), "{text}");
}

/// The chart's bars as they're played, repeats and all.
fn played_bars(chart: &Chart) -> Vec<PlacedBar> {
    use keyflow_lang::text::bar_times::{BarClock, bar_times};
    let mut at = 0.0;
    bar_times(chart, BarClock::at(0.0))
        .into_iter()
        .map(|bar| {
            let placed = PlacedBar {
                section: bar.section,
                index: bar.index,
                pass: bar.pass,
                at,
            };
            at += quarters(chart.sections[bar.section].measures()[bar.index].time_signature);
            placed
        })
        .collect()
}

/// A chart's piano part: where each stroke is and how long, in quarter notes,
/// and how hard its bass is struck.
fn strokes(text: &str) -> Vec<(f64, f64, u8)> {
    let chart = parse(&format!("Song - Band\n#C 90bpm 4/4\n{text}\n"));
    let bars = played_bars(&chart);
    let heard = piano::piano(&write(&chart, &bars));
    let mut strokes: std::collections::BTreeMap<i64, &midi_item::Note> = std::collections::BTreeMap::new();
    for note in heard.notes.values().filter(|note| note.channel == 0) {
        let bass = strokes.entry(note.start).or_insert(note);
        if note.pitch < bass.pitch {
            *bass = note;
        }
    }
    strokes
        .values()
        .map(|note| (note.start as f64 / 960.0, note.length as f64 / 960.0, note.velocity))
        .collect()
}

fn hard(text: &str) -> Vec<u8> {
    strokes(text).into_iter().map(|(_, _, velocity)| velocity).collect()
}

#[test]
fn a_dynamic_holds_until_the_next() {
    let plain = hard("\nVS 2\nC\nF\n");
    assert_eq!(plain[0], plain[1]);
    let marked = hard("\nVS 5\nC\ndyn p\nF\nG\ndyn mf\nC\ndyn ff\nF\n");
    assert_eq!((marked[0], marked[3]), (plain[0], plain[0]), "unmarked is mf: {marked:?}");
    assert!(marked[1] == marked[2] && marked[1] < plain[0] && marked[4] > plain[0], "{marked:?}");
}

#[test]
fn a_hairpin_grows_over_its_beats() {
    let grows = hard("\nVS 2\ndyn p\nhairpin < 1..4\nC_4 F_4 G_4 C_4\ndyn f\nF\n");
    assert!(grows.windows(2).all(|pair| pair[0] < pair[1]), "{grows:?}");
}

#[test]
fn a_sforzando_is_one_stroke() {
    let struck = hard("\nVS 2\ndyn sfz\nC_4 F_4 G_4 C_4\nF\n");
    let plain = hard("\nVS 1\nC\n")[0];
    assert!(
        struck[0] > plain && struck[1..].iter().all(|velocity| *velocity == plain),
        "{struck:?}"
    );
}

#[test]
fn an_accent_is_louder_and_a_staccato_short() {
    let played = strokes("\nVS 1\nC_4 >F_4 .G_4 C_4\n");
    assert!(played[1].2 > played[0].2 && played[2].2 == played[0].2, "{played:?}");
    assert_eq!((played[1].1, played[2].1), (1.0, 0.25), "{played:?}");
}

#[test]
fn a_tied_chord_is_struck_once() {
    assert_eq!(
        strokes("\nVS 2\nC_2 G_2 ~\nG_2 F_2\n")
            .iter()
            .map(|stroke| (stroke.0, stroke.1))
            .collect::<Vec<_>>(),
        [(0.0, 2.0), (2.0, 4.0), (6.0, 2.0)]
    );
}

#[test]
fn a_swung_chart_plays_its_off_beats_late() {
    let starts = |setting: &str| {
        strokes(&format!("{setting}\nVS 1\nC_8 F_8 G_4 C_2\n"))
            .iter()
            .map(|stroke| stroke.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(starts(""), [0.0, 0.5, 1.0, 2.0]);
    let swung = starts("\\swing = 0.66\n");
    assert!((swung[1] - 0.66).abs() < 0.01 && swung[2] == 1.0, "{swung:?}");
}

/// A repeat plays its melody and its dynamics again, and the chart still
/// reads back from its first pass.
#[test]
fn a_repeat_is_played_as_it_is_written() {
    let text = "Song - Band\n#C 90bpm 4/4\n\nVS 2\n|: dyn p\n<< C ; m{ C:54-> E:54 ~E:54 G:54-. } >>\nF :|\n";
    let chart = parse(text);
    let bars = played_bars(&chart);
    let item = write(&chart, &bars);
    let heard = piano::piano(&item);
    let tune = |from: i64| -> Vec<(i64, i64, u8, u8)> {
        heard
            .notes
            .values()
            .filter(|note| note.channel >= MELODY_CHANNEL && (from..from + 7680).contains(&note.start))
            .map(|note| (note.start - from, note.length, note.pitch, note.velocity))
            .collect()
    };
    let first = tune(0);
    assert_eq!(
        first.iter().map(|note| (note.0, note.1)).collect::<Vec<_>>(),
        [(0, 960), (960, 1920), (2880, 480)],
        "a tie is one note, a staccato short"
    );
    assert!(first[0].3 > first[1].3, "the accent: {first:?}");
    assert_eq!(first, tune(7680), "the second time the same");
    assert_eq!(read(&item).unwrap(), read(&write(&chart, &written_bars(&chart))).unwrap());
}

#[test]
fn a_gradual_tempo_comes_back_from_the_midi() {
    let (chart, back, text) = round_trip(
        "Song - Band\n#C 90bpm 4/4\n\nVS 6\nrit 3..+1:2 ->70bpm\nC // F //\nG\na tempo\nC\naccel 1..+0\nF\nG | a tempo@3 C // F //\n",
    );
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
    assert!(shape::shape(&chart).features().contains(&Feature::Pace));
    assert!(text.contains("\nrit 3..+1:2 ->70bpm\n") && text.contains("\na tempo@3\n"), "{text}");
}

/// A slash chord in numbers has the bass its number is in the key it's in, on
/// a repeat's second time too, and the chart comes back as it was.
#[test]
fn a_slash_chord_in_numbers_sounds_its_own_bass() {
    let text = "Song - Band\n#A 90bpm 4/4\n\nVS 2\n|: 5/7\n1/3 :|\n";
    let chart = parse(text);
    let heard = piano::piano(&write(&chart, &played_bars(&chart)));
    let mut lows: BTreeMap<i64, u8> = BTreeMap::new();
    for note in heard.notes.values() {
        let low = lows.entry(note.start).or_insert(note.pitch);
        *low = note.pitch.min(*low);
    }
    let basses: Vec<u8> = lows.into_values().map(|low| low % 12).collect();
    assert_eq!(basses, [8, 1, 8, 1], "G#, C#, and again");
    let (_, _, back) = round_trip(text);
    assert!(back.contains("5/7") && back.contains("1/3"), "{back}");
}

/// One chord asked for by its place is what the piano plays of it there: led
/// to from the chords before it, its slash in the bass, a pushed one found
/// where it is written.
#[test]
fn a_chord_by_its_place_is_voiced_as_playback_voices_it() {
    let chart = parse("Placed - Test\n#C 120bpm 4/4\n\nCount 1\n\nVS 3\nC // Am7 //\nF_2 'G/B_2\nDm7\n\nCH 1\nBb\n");
    let bars = written_bars(&chart);
    let heard = piano::piano(&write(&chart, &bars));
    let mut strokes: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
    for note in heard.notes.values() {
        strokes.entry(note.start).or_default().push(note.pitch);
    }
    let places = [(1, 0, 0.0), (1, 0, 2.0), (1, 1, 0.0), (1, 1, 2.0), (1, 2, 0.0), (2, 0, 0.0)];
    let asked: Vec<Vec<u8>> = places
        .into_iter()
        .map(|(section, bar, quarters)| chord_heard(&chart, section, bar, quarters))
        .collect();
    assert_eq!(asked, strokes.into_values().collect::<Vec<_>>());
    assert!(chord_heard(&chart, 1, 0, 1.0).is_empty(), "no chord is written there");
    assert!(chord_heard(&chart, 9, 0, 0.0).is_empty(), "nor in a section that isn't there");
}

/// One sign for the two or the four bars before it stays one.
#[test]
fn a_sign_for_several_bars_comes_back_as_one() {
    for (line, sign) in [("C\nG\n%%\nF", "%%"), ("C\nG\nF\nC\n%%%%", "%%%%")] {
        let (chart, back, written) = round_trip(&format!("Song - Band\n#C 90bpm 4/4\n\nCount 1\n\nVS\n{line}\n"));
        assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{written}");
        assert!(written.lines().any(|line| line.trim() == sign), "{written}");
    }
}

/// A flat or sharp degree sounds where its number says, and a five of five
/// a fifth above the five: as the same chords in letters do.
#[test]
fn an_altered_degree_sounds_on_its_own_note() {
    let sounded = |bars: &str| {
        let chart = parse(&format!("Placed - Test\n#C 120bpm 4/4\n\nVS\n{bars}\n"));
        let places = 0..chart.sections.last().unwrap().measures().len();
        let section = chart.sections.len() - 1;
        places.map(|bar| chord_heard(&chart, section, bar, 0.0)).collect::<Vec<_>>()
    };
    let numbers = sounded("1\nb7\nb3\n4");
    assert!(numbers.iter().all(|chord| !chord.is_empty()), "{numbers:?}");
    assert_eq!(numbers, sounded("C\nBb\nEb\nF"));
    assert_eq!(sounded("I\nV/V\nbVII"), sounded("C\nD\nBb"));
}

/// Swing from a bar on, and straight again; a repeat goes back to its own.
#[test]
fn a_feel_lasts_from_its_bar_until_the_next() {
    let offbeats = |text: &str| -> Vec<f64> {
        strokes(text)
            .iter()
            .map(|stroke| stroke.0)
            .filter(|at| at.fract() > 0.01)
            .map(|at| (at.fract() * 100.0).round() / 100.0)
            .collect()
    };
    let bar = "C_8 F_8 G_4 C_2";
    assert_eq!(
        offbeats(&format!("\nVS 4\n{bar}\n^\"Swing\" {bar}\n{bar}\n^\"Straight\" {bar}\n")),
        [0.5, 0.67, 0.67, 0.5]
    );
    assert_eq!(
        offbeats(&format!("\\swing 0.6\n\nVS 3\n{bar}\n^\"Straight\" {bar}\n^\"Swing\" {bar}\n")),
        [0.6, 0.5, 0.6],
        "back to the chart's own share"
    );
    assert_eq!(
        offbeats(&format!("\nVS 2\n|: {bar}\n^\"Swing\" {bar} :|\n")),
        [0.5, 0.67, 0.5, 0.67],
        "the second time starts straight again"
    );
    // The bar's words are its text: what is played adds nothing to it.
    let chart = parse(&format!("Song - Band\n#C 90bpm 4/4\n\nVS 2\n{bar}\n^\"Swing\" {bar}\n"));
    let back = parse(&read(&write(&chart, &played_bars(&chart))).expect("it reads back"));
    assert_eq!(back.swung(), chart.swung());
}

/// Every note of a chart's melodies as the piano plays them: where, how
/// long, in quarters, and its pitch.
fn tune(text: &str) -> Vec<(f64, f64, u8)> {
    let chart = parse(&format!("Song - Band\n#C 90bpm 4/4\n{text}\n"));
    let heard = piano::piano(&write(&chart, &played_bars(&chart)));
    let quarters = |ticks: i64| ticks as f64 / 960.0;
    let mut notes: Vec<_> = heard
        .notes
        .values()
        .filter(|note| note.channel >= MELODY_CHANNEL)
        .map(|note| (quarters(note.start), quarters(note.length), note.pitch))
        .collect();
    notes.sort_by(|a, b| a.partial_cmp(b).unwrap());
    notes
}

#[test]
fn a_melody_s_chords_and_degrees_are_heard_and_come_back() {
    assert_eq!(
        tune("VS\n<< C ; m{ <C:4 E:4>2 G:42 } >>"),
        [(0.0, 2.0, 60), (0.0, 2.0, 64), (2.0, 2.0, 67)]
    );
    assert_eq!(
        tune("VS\n<< C ; m{ <C:4 E:4>2~ ~<C:4 G:4>2 } >>"),
        [(0.0, 2.0, 64), (0.0, 4.0, 60), (2.0, 2.0, 67)]
    );
    assert_eq!(
        tune("VS #G\n<< G ; m{ 3:4_2 1:4_2 } >>")
            .iter()
            .map(|(_, _, pitch)| pitch % 12)
            .collect::<Vec<_>>(),
        [11, 7]
    );
    let (chart, back, text) =
        round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 2\n<< C ; m{ <C:4 E:4>2 G:42 } >>\n<< C ; m{ r4 3:4_4 <E:4 G:4>4 /4 } >>\n");
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
}

#[test]
fn a_note_is_in_the_octave_its_letter_is() {
    let pitches = |text: &str| tune(text).iter().map(|(_, _, pitch)| *pitch).collect::<Vec<_>>();
    assert_eq!(pitches("VS\n<< C ; m{ Cb:42 B#:32 } >>"), [59, 60]);
}

#[test]
fn a_tempo_inside_a_bar_of_eighths_comes_back_in_it() {
    let (chart, back, text) = round_trip("Song - Band\n#C 90bpm 6/8\n\nVS 2\nC_4. ->120bpm G_4.\nF\n");
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
}

#[test]
fn what_a_chart_says_comes_back_as_said() {
    for (text, said) in [
        ("Song - Band\n#C 100bpm 4/4\n\nVS 2\nC//// G////\n", "VS 2\nC ////\nG ////\n"),
        ("Song - Band\n#C 100bpm 6/8\n\nVS 2\nC //////\nr8 r8*5\n", "VS 2\n"),
        ("Song - Band\n#C 100bpm 5/4\n\nVS 2\nC\nr\n", "VS 2\n"),
        ("Song - Band\n#C 100bpm 4/4\n\nVS 2 #G\n1\n5\n", "VS 2 #G\n"),
        (
            "Song - Band\n#C 100bpm 4/4\n\nVS 2\n!T1/4 pickup G_4\nC\nF\n",
            "VS 2\n!T1/4 pickup G",
        ),
        (
            "Song - Band\n#C 100bpm 4/4\n\nVS 2\nC\nF\n[lyrics]\nAmazing grace\n",
            "\nAmazing grace\n",
        ),
        (
            "Song - Band\n#C 100bpm 4/4\n\nVS 2\n<< !T1/4 pickup G ; m{ G:44 } >>\nC\nF\n",
            "<< !T1/4 pickup G",
        ),
        (
            "Song - Band\n#C 100bpm 4/4\n\nVS 2\nC\n<< !T3/4 G ; m{ G:42. } >>\n\nCH 1\nC\n",
            "<< !T3/4 G",
        ),
        ("Song - Band\n#C 100bpm 4/4\n\nVS 1\nC // /. G_8\n", "VS 1\n"),
        ("X\n#G 90bpm 3/4\n\\title \"Intro\"\n\nVS 1\nG\n", "\\title \"Intro\"\n"),
    ] {
        let (chart, back, out) = round_trip(text);
        assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{out}");
        assert!(out.contains(said), "{out}");
        assert_eq!(chart.metadata.title, back.metadata.title, "{out}");
        assert_eq!(chart.initial_key, back.initial_key, "{out}");
        let changes = |chart: &Chart| chart.key_changes.iter().map(|change| change.to_key.clone()).collect::<Vec<_>>();
        assert_eq!(changes(&chart), changes(&back), "{out}");
        let heard = |chart: &Chart| {
            let bars = written_bars(chart);
            (0..bars.len())
                .flat_map(|k| sounds(chart, &bars, k).into_iter().map(move |sound| (k, sound.start, sound.end)))
                .collect::<Vec<_>>()
        };
        assert_eq!(heard(&chart), heard(&back), "{out}");
    }
}

#[test]
fn melodies_one_after_another_run_on_and_a_tie_is_one_note() {
    let four = [(0.0, 1.0, 60), (1.0, 1.0, 62), (2.0, 1.0, 64), (3.0, 1.0, 65)];
    assert_eq!(tune("VS 1\nC_2 m{ C:44 D:44 } G_2 m{ E:44 F:44 }"), four);
    // A tie written on its first note alone, on both, or on the second.
    for tied in ["C:42~ C:42", "C:42~ ~C:42", "C:42 ~C:42"] {
        assert_eq!(tune(&format!("VS 1\n<< C ; m{{ {tied} }} >>")), [(0.0, 4.0, 60)], "{tied}");
    }
    // Cue notes are another player's: not heard, and still cue notes after.
    assert!(tune("VS 1\n<< r1 ; m{ cue E:51 } >>").is_empty());
    let (_, back, text) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 1\n<< r1 ; m{ cue E:51 } >>\n");
    assert!(back.sections[0].measures()[0].melodies[0].cue, "{text}");
    // They come in where they did.
    let (_, back, text) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 1\nC_2 m{ C:44 D:44 } G_2 m{ cue E:44 F:44 }\n");
    let bar = &back.sections[0].measures()[0];
    let cues = bar.melodies.iter().find(|melody| melody.cue).expect("cue notes");
    let waits: f64 = cues
        .notes
        .iter()
        .take_while(|note| note.octave.is_none())
        .map(|note| 4.0 / f64::from(note.duration))
        .sum();
    assert_eq!(waits, 2.0, "{text}");
    let (_, back, text) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 1\nC_1 m{ C:42 C:44. } m{ cue E:48 }\n");
    assert!(back.sections[0].measures()[0].melodies.iter().any(|melody| melody.cue), "{text}");
}

#[test]
fn marks_come_back_with_their_bars() {
    for body in [
        "VS 4\nC | dyn f D x2",
        "VS 4\nC @drums \"Fill\" F x2",
        "VS 2\n<Build>\nC\nF",
        "VS 4\nC | << F ; m{ F:51 } >> x2",
        "VS 1\n\"say \\\"hi C\\\" now\" F",
        "VS 6\n@drums \"In\"\nC | <Hit> F | G x2",
    ] {
        let (chart, back, text) = round_trip(&format!("Song - Band\n#C 90bpm 4/4\n\n{body}\n"));
        assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{text}");
        let marks = |chart: &Chart| -> Vec<(usize, usize, usize, usize)> {
            let bars = chart.sections[0].measures().iter();
            bars.map(|bar| {
                (
                    bar.chords.len(),
                    bar.classical_dynamics.len(),
                    bar.dynamics.len(),
                    bar.staff_text.len(),
                )
            })
            .collect()
        };
        assert_eq!(marks(&chart), marks(&back), "{text}");
    }
}

#[test]
fn a_chord_struck_alone_has_its_own_bass() {
    // The key is said at the same tick as the first chord.
    for body in ["VS 1\nC/E", "VS 1\n1/3"] {
        let chart = parse(&format!("Song - Band\n#C 90bpm 4/4\n\n{body}\n"));
        let midi = write(&chart, &played_bars(&chart));
        assert_eq!(piano::chord_at(&midi, 0).first().map(|pitch| pitch % 12), Some(4), "{body}");
    }
}

#[test]
fn a_melody_that_comes_back_after_a_gap_waits_for_it() {
    let (_, back, text) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 1\nC_1 m{ C:44 } m{ cue G:44 } m{ E:42 }\n");
    let midi = write(&back, &written_bars(&back));
    let tune = midi.notes.values().filter(|note| note.channel >= MELODY_CHANNEL);
    let mut notes: Vec<_> = tune.map(|note| (note.start, note.pitch)).collect();
    notes.sort_unstable();
    assert_eq!(notes, [(0, 60), (960, 67), (1920, 64)], "{text}");
}

#[test]
fn a_key_change_inside_a_bar_starts_where_it_is_written() {
    let (chart, back, out) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS 2\n1 // #G 1 //\n1\n");
    assert_eq!(shape::shape(&chart).differences(&shape::shape(&back)), [], "{out}");
    for chart in [chart, back] {
        let midi = write(&chart, &written_bars(&chart));
        let root = |at| piano::chord_at(&midi, at).first().map(|pitch| pitch % 12);
        assert_eq!([root(0), root(1920), root(3840)], [Some(0), Some(7), Some(7)], "{out}");
    }
}

#[test]
fn a_tune_in_numbers_changes_key_where_its_chords_do() {
    let (chart, back, out) = round_trip("Song - Band\n#C 90bpm 4/4\n\nVS\n<< 1 // #G 1 // ; m{ 1:4_2 1:4_2 } >>\n");
    for chart in [chart, back] {
        let midi = write(&chart, &written_bars(&chart));
        let mut tune: Vec<_> = midi
            .notes
            .values()
            .filter(|note| note.channel >= MELODY_CHANNEL)
            .map(|note| (note.start, note.pitch % 12))
            .collect();
        tune.sort_unstable();
        assert_eq!(tune, [(0, 0), (1920, 7)], "{out}");
    }
}
