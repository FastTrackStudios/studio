//! How far an ending written without its length (`[1]`) goes: up to the
//! repeat it closes, as its bracket is drawn on paper. `[1] C | D :|` is a
//! first ending of two bars, as `[1:2]` says outright; the last ending,
//! with no `:|` after it, is the bar it's written on.

use chord_chart::chart::RepeatMark;
use chord_chart::chart::types::Measure;

/// Each one-bar ending of `bars` (a section's) taken up to the `:|` it leads
/// to, when no other ending and no new repeat starts before; and over the
/// whole of a long rest it opens.
pub fn reach_their_repeats(bars: &mut [Measure]) {
    for at in 0..bars.len() {
        let one_bar = bars[at].volta_start.as_ref().is_some_and(|volta| volta.length_measures <= 1);
        if !one_bar {
            continue;
        }
        let closes = |bar: &Measure| bar.end_repeat == RepeatMark::Backward;
        let within = 1 + bars[at + 1..]
            .iter()
            .take_while(|bar| bar.volta_start.is_none() && bar.start_repeat != RepeatMark::Forward)
            .count();
        let to_repeat = bars[at..at + within].iter().position(closes).map(|last| last + 1);
        let rest = bars[at].rest_run.map_or(1, |run| run.bars);
        let length = to_repeat.unwrap_or(rest);
        if let Some(volta) = &mut bars[at].volta_start {
            volta.length_measures = length.try_into().unwrap_or(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::text::bar_times::{BarClock, bar_times};
    use crate::text::chart::parse_chart;

    /// Each ending's length, and the bars as they're played (from 1).
    fn read(line: &str) -> (Vec<u16>, Vec<usize>) {
        let chart = parse_chart(&format!("T - A\n120bpm 4/4 #C\n\nVS\n{line}\n")).expect(line);
        let lengths = chart.sections[0]
            .measures()
            .iter()
            .filter_map(|bar| Some(bar.volta_start.as_ref()?.length_measures))
            .collect();
        (
            lengths,
            bar_times(&chart, BarClock::at(0.0)).iter().map(|bar| bar.index + 1).collect(),
        )
    }

    #[test]
    fn a_first_ending_is_up_to_its_repeat() {
        for (line, lengths, played) in [
            ("|: C | [1] G | F :| [2] D | E", vec![2, 1], vec![1, 2, 3, 1, 4, 5]),
            ("|: C | [1:2] G | F :| [2:2] D | E", vec![2, 2], vec![1, 2, 3, 1, 4, 5]),
            ("|: C | [1] G :| [2] D | E", vec![1, 1], vec![1, 2, 1, 3, 4]),
            ("|: C | [1] R1*3 :| [2] R1*2 | E", vec![3, 2], vec![1, 2, 3, 4, 1, 5, 6, 7]),
            ("[1] C |: G | F :|", vec![1], vec![1, 2, 3, 2, 3]),
        ] {
            assert_eq!(read(line), (lengths, played), "{line}");
        }
    }
}
