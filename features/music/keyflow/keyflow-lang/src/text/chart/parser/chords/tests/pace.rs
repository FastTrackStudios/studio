//! `rit`, `rall`, `accel` and `a tempo`: read before a bar and in one, and
//! how long the bars under them last.

use chord_chart::chart::{Chart, Pace};

use crate::text::bar_times::{BarClock, bar_times};
use crate::text::chart::parse_chart;

fn chart(bars: &str) -> Chart {
    parse_chart(&format!("Slow - Test\n#C 120bpm 4/4\n\nVS\n{bars}")).expect("the chart parses")
}

fn paces(chart: &Chart) -> Vec<Vec<String>> {
    chart.sections[0]
        .measures()
        .iter()
        .map(|bar| bar.pace.iter().map(Pace::written).collect())
        .collect()
}

/// How long each bar lasts, in seconds.
fn lengths(chart: &Chart) -> Vec<f64> {
    bar_times(chart, BarClock::default())
        .iter()
        .map(|bar| ((bar.end - bar.start) * 1e4).round() / 1e4)
        .collect()
}

#[test]
fn a_rit_is_read_before_its_bar_and_in_it() {
    let above = chart("C\nrit 1..+1:2 ->70bpm\nF\nG\na tempo\nC\n");
    assert_eq!(
        paces(&above),
        [vec![], vec!["rit 1..+1:2 ->70bpm".to_owned()], vec![], vec!["a tempo".to_owned()]]
    );
    let inline = chart("| C | rit 1..+1:2 ->70bpm F // G // | G | a tempo C |\n");
    assert_eq!(paces(&inline), paces(&above), "in the bar, and no bar more for it");
    assert_eq!(inline.sections[0].measures()[1].chords.len(), 2);
    assert!(inline.tempo_changes.is_empty(), "its target is no step");
}

#[test]
fn bars_under_a_rit_last_longer_and_a_tempo_ends_it() {
    // 120 to 60 over two bars, evenly in time: eight quarters at 90 on the way.
    let slowing = lengths(&chart("C\nrit 1..+1 ->60bpm\nF\nG\nC\na tempo\nC\n"));
    assert_eq!((slowing[0], slowing[3], slowing[4]), (2.0, 4.0, 2.0), "60 holds until a tempo");
    assert!((slowing[1] + slowing[2] - 8.0 * 60.0 / 90.0).abs() < 1e-3, "{slowing:?}");
    assert!(slowing[1] < slowing[2]);
    // With no target: to three quarters, and to four thirds.
    assert_eq!(lengths(&chart("rit 1..4\nC\nC\n"))[1], 2.6667);
    assert_eq!(lengths(&chart("accel 1..4\nC\nC\n"))[1], 1.5);
    // A tempo mark inside it ends it.
    assert_eq!(lengths(&chart("rit 1..+3 ->60bpm\nC\n->100bpm C\nC\nC\n"))[1..], [2.4, 2.4, 2.4]);
}

#[test]
fn a_step_inside_a_bar_and_a_rit_are_each_timed_where_they_are() {
    // A beat and a half at 120, two and a half at 60; then 60 to 30 over a
    // bar, four quarters at 45; what is written past a bar's end is the next's.
    assert_eq!(
        lengths(&chart("C_4. ->60bpm G_8 F_2\nrit 1..4 ->30bpm\nC\nC //// ->120bpm\nC\n")),
        [3.25, 5.3333, 8.0, 2.0]
    );
    // A step inside the bars a rit is written over ends it there.
    let stopped = lengths(&chart("rit 1..+1 ->60bpm\nC\nC // ->60bpm G //\nC\n"));
    assert_eq!(stopped[2], 4.0, "{stopped:?}");
    assert!(stopped[1] < 4.0, "{stopped:?}");
}
