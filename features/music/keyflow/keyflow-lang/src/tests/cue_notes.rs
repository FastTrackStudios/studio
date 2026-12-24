//! Cue notes, `m{ cue … }`: the word stays with the line wherever the line
//! goes, or another player's notes print full size as if they were yours.

use crate::edit::music::Bar;
use crate::text::chart::parse_chart;
use chord_chart::chart::Chart;

const CHART: &str = "Cues\n120bpm 4/4 #C\n\nVS 2\n<< r1 ; m{ cue E:48 F:48 G:44 A:44 B:44 } >> << C ; m{ G:42 E:42 } >>\n";

fn cues(chart: &Chart) -> Vec<bool> {
    let measures = chart.sections.iter().flat_map(|s| s.measures());
    measures.flat_map(|m| m.melodies.iter().map(|line| line.cue)).collect()
}

#[test]
fn a_cue_line_is_read_and_a_played_line_is_not_one() {
    assert_eq!(cues(&parse_chart(CHART).unwrap()), [true, false]);
}

#[test]
fn a_cue_line_longer_than_a_bar_is_a_cue_in_each() {
    let text = "Cues\n120bpm 4/4 #C\n\nVS 2\n<< r1 | r1 ; m{ cue E:44 F:44 G:44 A:44 B:44 C:54 D:54 E:54 } >>\n";
    assert_eq!(cues(&parse_chart(text).unwrap()), [true, true]);
}

#[test]
fn entering_a_note_in_a_cue_line_keeps_it_one() {
    let chart = parse_chart(CHART).unwrap();
    let measure = &chart.sections[0].measures()[0];
    let text = Bar::from_measure(measure).to_melody();
    assert!(text.starts_with("m{ cue E:48"), "{text}");
}

#[test]
fn a_cue_and_a_line_of_its_own_in_one_bar_are_never_written_as_one() {
    let mut measure = parse_chart(CHART).unwrap().sections[0].measures()[0].clone();
    assert!(Bar::from_measure(&measure).locked.is_none());
    let mut own = measure.melodies[0].clone();
    own.cue = false;
    // Together no longer than the bar.
    own.notes.truncate(1);
    measure.melodies[0].notes.truncate(2);
    measure.melodies.push(own);
    assert!(Bar::from_measure(&measure).locked.is_some_and(|why| why.contains("cue")));
}
