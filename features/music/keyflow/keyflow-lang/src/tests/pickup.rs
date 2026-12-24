//! A pickup (`!T1/4 pickup G_4`): as long as its own meter, and not counted.

use crate::text::bar_times::{BarClock, bar_times};
use crate::text::chart::types::Measure;
use crate::text::chart::{Chart, parse_chart};

fn chart(body: &str) -> Chart {
    parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\n{body}\n")).unwrap()
}

fn all(chart: &Chart) -> Vec<&Measure> {
    chart.sections.iter().flat_map(|section| section.measures()).collect()
}

/// Each bar's length in beats, and the meter it is drawn in when it's a pickup.
fn lengths(chart: &Chart) -> Vec<((u8, u8), Option<(u8, u8)>)> {
    all(chart).iter().map(|bar| (bar.time_signature, bar.pickup)).collect()
}

const PICKUP: ((u8, u8), Option<(u8, u8)>) = ((1, 4), Some((4, 4)));
const BAR: ((u8, u8), Option<(u8, u8)>) = ((4, 4), None);

#[test]
fn it_is_short_and_the_bars_after_it_are_whole() {
    for body in [
        "VS 2\n!T1/4 pickup G_4\nC\nF",
        "VS 2\n!T1/4 pickup G | C | F",
        "VS 2\n!T1/4 pickup r4\nC\nF",
        "VS 2\n<< !T1/4 pickup G ; m{ G:44 } >>\nC\nF",
        "!T1/4 pickup G_4 | C | F",
    ] {
        assert_eq!(lengths(&chart(body)), [PICKUP, BAR, BAR], "{body}");
    }
}

#[test]
fn a_section_s_count_leaves_it_out() {
    // Four bars asked for, and the pickup before them.
    assert_eq!(all(&chart("VS 4\n!T1/4 pickup G_4\nC\nF")).len(), 5);
    // The verse again is its bars, not what led into the first one.
    let twice = chart("VS 2\n!T1/4 pickup G_4\nC\nF\n\nCH 1\nG\n\nVS");
    assert_eq!(lengths(&twice), [PICKUP, BAR, BAR, BAR, BAR, BAR]);
}

#[test]
fn it_plays_its_own_length_only() {
    let chart = chart("VS 2\n!T1/4 pickup G_4\nC\nF");
    let starts: Vec<f64> = bar_times(&chart, BarClock::default()).iter().map(|bar| bar.start).collect();
    assert_eq!(starts, [0.0, 0.5, 2.5]);
}
