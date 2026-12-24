//! What a bass and drums play along with a chart, in quarter notes.

use super::{parse, played_bars};
use crate::band::{BASS_CHANNEL, DRUM_CHANNEL, Players, band, drum};
use crate::{piano, write};

const BOTH: Players = Players { bass: true, drums: true };

/// A chart in `header` (its key, tempo and meter, and any settings), as played.
fn notes(header: &str, text: &str) -> Vec<midi_item::Note> {
    let chart = parse(&format!("Song - Band\n{header}\n{text}\n"));
    band(&chart, &played_bars(&chart), BOTH).notes.into_values().collect()
}

fn quarter(ticks: i64) -> f64 {
    (ticks as f64 / 960.0 * 1000.0).round() / 1000.0
}

/// The bass: where, how long, and which note.
fn bass_in(header: &str, text: &str) -> Vec<(f64, f64, u8)> {
    notes(header, text)
        .iter()
        .filter(|note| note.channel == BASS_CHANNEL)
        .map(|note| (quarter(note.start), quarter(note.length), note.pitch))
        .collect()
}

/// Where `pitch` is struck.
fn drum_in(header: &str, text: &str, pitch: u8) -> Vec<f64> {
    notes(header, text)
        .iter()
        .filter(|note| note.channel == DRUM_CHANNEL && note.pitch == pitch)
        .map(|note| quarter(note.start))
        .collect()
}

const FOUR: &str = "#C 90bpm 4/4";

fn bass(text: &str) -> Vec<(f64, f64, u8)> {
    bass_in(FOUR, text)
}

fn drums(text: &str, pitch: u8) -> Vec<f64> {
    drum_in(FOUR, text, pitch)
}

/// The bass's pitch classes, each once a run.
fn classes(played: &[(f64, f64, u8)]) -> Vec<u8> {
    let mut classes: Vec<u8> = played.iter().map(|note| note.2 % 12).collect();
    classes.dedup();
    classes
}

#[test]
fn the_bass_plays_each_chords_root_low_with_the_kick() {
    assert_eq!(
        bass("\nVS 2\nC\nF // G //\n"),
        [(0.0, 2.0, 36), (2.0, 2.0, 36), (4.0, 2.0, 29), (6.0, 0.5, 31), (6.5, 1.5, 31)]
    );
}

#[test]
fn a_slash_chords_bass_is_the_note_it_names() {
    assert_eq!(classes(&bass("\nVS 3\nC/E\nG/B\nD/F#\n")), [4, 11, 6]);
    assert_eq!(classes(&bass("\nVS 3\n1/3\n5\n4\n")), [4, 7, 5], "by number, in its key");
}

#[test]
fn a_chart_in_numbers_follows_its_key_change() {
    let played = bass("\nVS 1\n1\n\nCH 1 #D\n1\n");
    assert_eq!(classes(&played), [0, 2]);
}

#[test]
fn a_pushed_chord_takes_the_bass_and_the_kick_with_it() {
    let text = "\nVS 2\nC\n'F\n";
    let played = bass(text);
    assert_eq!(played[1], (2.0, 1.5, 36), "the C up to the push: {played:?}");
    assert_eq!((played[2].0, played[2].2), (3.5, 29), "{played:?}");
    let kicks = drums(text, drum::KICK);
    assert!(kicks.contains(&3.5) && !kicks.contains(&4.0), "{kicks:?}");
}

#[test]
fn a_rest_is_silent_and_what_comes_after_it_is_hit() {
    let text = "\nVS 3\nC\nr1\nF\n";
    let in_the_rest = |note: &midi_item::Note| (4.0..8.0).contains(&quarter(note.start));
    assert!(!notes(FOUR, text).iter().any(in_the_rest));
    assert!(bass(text).iter().all(|(at, long, _)| at + long <= 4.0 || *at >= 8.0));
    assert!(drums(text, drum::KICK).contains(&8.0));
}

#[test]
fn a_stop_is_one_hit_and_then_nothing() {
    let text = "\nVS 3\nC\nF !STOP\nG\n";
    let stopped: Vec<(f64, u8)> = notes(FOUR, text)
        .iter()
        .filter(|note| (4.0..8.0).contains(&quarter(note.start)))
        .map(|note| (quarter(note.start), note.pitch))
        .collect();
    assert!(!stopped.is_empty() && stopped.iter().all(|(at, _)| *at == 4.0), "{stopped:?}");
    assert!(stopped.iter().any(|(_, pitch)| *pitch == drum::KICK));
    assert!(bass(text).contains(&(4.0, 0.5, 29)), "{:?}", bass(text));
}

#[test]
fn a_fermata_is_held() {
    let text = "\nVS 2\nC\nF \\fermata\n";
    assert_eq!(bass(text).last(), Some(&(4.0, 4.0, 29)));
    assert!(drums(text, drum::HAT).iter().all(|at| *at < 5.0));
}

#[test]
fn a_tied_chord_is_one_and_the_groove_goes_on() {
    let text = "\nVS 2\nC_2 G_2 ~\nG_2 F_2\n";
    assert_eq!(classes(&bass(text)), [0, 7, 5]);
    assert_eq!(drums(text, drum::SNARE), [1.0, 3.0, 5.0, 7.0]);
}

/// A bar of each meter: where the kick and the snare are.
#[test]
fn every_meter_has_its_groove() {
    for (meter, chord, kick, snare, hats) in [
        ("4/4", "C", vec![0.0, 2.0], vec![1.0, 3.0], 8),
        ("3/4", "C", vec![0.0], vec![1.0, 2.0], 6),
        ("2/4", "C", vec![0.0], vec![1.0], 4),
        ("6/8", "C", vec![0.0], vec![1.5], 6),
        ("12/8", "C", vec![0.0, 3.0], vec![1.5, 4.5], 12),
        ("9/8", "C", vec![0.0], vec![1.5, 3.0], 9),
        ("5/4", "C", vec![0.0, 2.0], vec![1.0, 3.0, 4.0], 10),
        ("7/8", "C", vec![0.0, 2.0], vec![1.0, 3.0], 7),
        ("5/8", "C", vec![0.0], vec![1.0], 5),
        ("3/8", "C", vec![0.0], vec![], 3),
    ] {
        let header = format!("#C 90bpm {meter}");
        let text = format!("\nVS 1\n{chord}\n");
        assert_eq!(drum_in(&header, &text, drum::KICK), kick, "{meter}: kick");
        assert_eq!(drum_in(&header, &text, drum::SNARE), snare, "{meter}: snare");
        assert_eq!(drum_in(&header, &text, drum::HAT).len(), hats, "{meter}: hi-hat");
    }
}

#[test]
fn off_beats_are_late_where_the_chart_swings() {
    let swung = drum_in(&format!("{FOUR}\n\\swing = 0.66"), "\nVS 1\nC\n", drum::HAT);
    assert!((swung[1] - 0.66).abs() < 0.01 && swung[2] == 1.0, "{swung:?}");
    assert_eq!(drums("\nVS 1\nC\n", drum::HAT)[..3], [0.0, 0.5, 1.0]);
}

#[test]
fn a_new_section_has_a_crash_and_a_fill_before_it() {
    let text = "\nVS 2\nC\nF\n\nCH 2\nG\nC\n";
    assert_eq!(drums(text, drum::CRASH), [8.0], "not at the song's start");
    assert_eq!(drums(text, drum::LOW_TOM), [7.75]);
    assert_eq!(drums(text, drum::RIDE).first(), Some(&8.0), "a chorus rides");
    assert!(drums(text, drum::HAT).iter().all(|at| *at < 7.0));
}

#[test]
fn a_crash_goes_with_a_chord_pushed_into_the_section() {
    let text = "\nVS 2\nC\nF\n\nCH 1\n'G\n";
    assert_eq!(drums(text, drum::CRASH), [7.5]);
    assert!(
        notes(FOUR, text).iter().all(|note| note.pitch != drum::LOW_TOM),
        "the fill ends where the push is"
    );
}

#[test]
fn quiet_is_quieter_with_a_stick_and_no_crash() {
    let loudest = |text: &str| notes(FOUR, text).iter().map(|note| note.velocity).max().expect("notes");
    let quiet = "\nVS 1\ndyn p\nC\n\nCH 1\nF\n";
    let loud = "\nVS 1\ndyn ff\nC\n\nCH 1\nF\n";
    assert!(loudest(quiet) < loudest("\nVS 1\nC\n\nCH 1\nF\n") && loudest("\nVS 1\nC\n") < loudest(loud));
    assert!(drums(quiet, drum::CRASH).is_empty() && drums(quiet, drum::SNARE).is_empty());
    assert_eq!(drums(quiet, drum::STICK), [1.0, 3.0, 5.0, 7.0]);
}

#[test]
fn a_repeat_is_played_again_with_the_piano() {
    let chart = parse(&format!("Song - Band\n{FOUR}\n\nVS 3\n|: C | 'F :|\nG\n"));
    let bars = played_bars(&chart);
    let played = band(&chart, &bars, BOTH);
    let starts = |notes: &midi_item::MidiItem, pitch: &dyn Fn(u8) -> bool| -> Vec<i64> {
        let mut starts: Vec<i64> = notes
            .notes
            .values()
            .filter(|note| note.channel == 0 && pitch(note.pitch))
            .map(|note| note.start)
            .collect();
        starts.sort_unstable();
        starts.dedup();
        starts
    };
    // Wherever the piano has a chord, the bass is with it.
    let (piano, bass) = (starts(&piano::piano(&write(&chart, &bars)), &|_| true), starts(&played, &|_| true));
    assert_eq!(piano.len(), 5);
    assert!(piano.iter().all(|at| bass.contains(at)), "{piano:?} {bass:?}");
    assert_eq!(played.length, 5 * 3840);
    assert_eq!(played, band(&chart, &bars, BOTH), "the same every time");
}

#[test]
fn each_plays_alone_and_the_count_in_is_the_clicks() {
    let chart = parse(&format!("Song - Band\n{FOUR}\n\nVS 1\nC\n"));
    let bars = played_bars(&chart);
    let channels = |players: Players| -> std::collections::BTreeSet<u8> {
        band(&chart, &bars, players).notes.values().map(|note| note.channel).collect()
    };
    assert_eq!(channels(Players { bass: true, drums: false }), [BASS_CHANNEL].into());
    assert_eq!(channels(Players { bass: false, drums: true }), [DRUM_CHANNEL].into());
    assert!(channels(Players::default()).is_empty());
    let counted = parse(&format!("Song - Band\n{FOUR}\n\nCount 1\n\nVS 1\nC\n"));
    let bars = crate::written_bars(&counted);
    assert!(band(&counted, &bars, BOTH).notes.values().all(|note| note.start >= 3840));
}
