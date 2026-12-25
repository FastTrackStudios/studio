//! Multi-measure rests: `R1*4`, four bars of rest drawn as one.
//!
//! LilyPond's spelling. The `1` is the bar, whatever its meter: `R1*4` in
//! 3/4 is four bars of 3/4. Each bar is in the chart as a rest that fills
//! it (`r1`, `r2.` in 3/4), so written out one by one they read the same.

use chord_chart::chart::RestRun;
use chord_chart::chart::types::Measure;

/// The most bars one rest can be: what a repeat may write out, too.
pub(crate) const MOST_BARS: usize = 256;

/// What is printed over a rest where the band plays no chord.
pub(crate) const NO_CHORD: &str = "N.C.";

/// The rest a "no chord" is, as it's written on a chord line: `N.C.` (or
/// `NC`) is `r`, and with a length, `N.C._2`, `r2`. None for any other token.
#[must_use]
pub(crate) fn no_chord(token: &str) -> Option<String> {
    let (word, length) = token.split_once('_').unwrap_or((token, ""));
    ["N.C.", "N.C", "NC"]
        .iter()
        .any(|spelling| word.eq_ignore_ascii_case(spelling))
        .then(|| format!("r{length}"))
}

/// The bars `token` rests for: `R1*4`, or `r1*4`. None for any other token,
/// a rest of no bars and one past the most a chart holds.
#[must_use]
pub fn parse_rest_run(token: &str) -> Option<usize> {
    let bars = token.strip_prefix("R1*").or_else(|| token.strip_prefix("r1*"))?;
    bars.parse().ok().filter(|bars| (1..=MOST_BARS).contains(bars))
}

/// `bars` bars of rest in `meter` as they're written: `R1*4`, and one alone
/// as the rest that fills it.
#[must_use]
pub fn rest_run(bars: usize, meter: (u8, u8)) -> String {
    if bars > 1 { format!("R1*{bars}") } else { bar_rest(meter) }
}

/// The rest that fills a bar of `meter`: `r1`, `r2.` in 3/4, `r1 r4` in 5/4.
#[must_use]
pub fn bar_rest(meter: (u8, u8)) -> String {
    // In 64ths of a whole note, the longest values first.
    const VALUES: [(u32, &str); 11] = [
        (96, "r1."),
        (64, "r1"),
        (48, "r2."),
        (32, "r2"),
        (24, "r4."),
        (16, "r4"),
        (12, "r8."),
        (8, "r8"),
        (6, "r16."),
        (4, "r16"),
        (2, "r32"),
    ];
    let mut left = u32::from(meter.0) * 64 / u32::from(meter.1.max(1));
    let mut rests = Vec::new();
    for (length, rest) in VALUES {
        while left >= length {
            rests.push(rest);
            left -= length;
        }
    }
    rests.join(" ")
}

/// The long rests of `bars` counted again: one cut short, or with a bar
/// of it written over, is the rests that are left.
pub fn renumber(bars: &mut [Measure]) {
    let mut at = 0;
    while at < bars.len() {
        let Some(run) = bars[at].rest_run else {
            at += 1;
            continue;
        };
        let left = bars[at..]
            .iter()
            .enumerate()
            .take_while(|(k, bar)| {
                bar.rest_run
                    .is_some_and(|other| other.bars == run.bars && other.index == run.index + k)
            })
            .count();
        for (index, bar) in bars[at..at + left].iter_mut().enumerate() {
            bar.rest_run = (left > 1).then_some(RestRun { index, bars: left });
        }
        at += left;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::chart::parse_chart;

    #[test]
    fn a_run_s_token_says_how_many_bars() {
        assert_eq!(parse_rest_run("R1*4"), Some(4));
        assert_eq!(parse_rest_run("r1*12"), Some(12));
        for other in ["R1", "R1*", "R1*0", "R1*257", "R2*4", "r1", "R1*4.", "Rm7", "R1*x"] {
            assert_eq!(parse_rest_run(other), None, "{other}");
        }
    }

    #[test]
    fn a_bar_s_rest_fills_its_meter() {
        for (meter, rest) in [
            ((4, 4), "r1"),
            ((3, 4), "r2."),
            ((6, 8), "r2."),
            ((2, 4), "r2"),
            ((12, 8), "r1."),
            ((5, 4), "r1 r4"),
            ((7, 8), "r2. r8"),
        ] {
            assert_eq!(bar_rest(meter), rest, "{meter:?}");
        }
    }

    /// Each bar's place in its rest, `(index, bars)`.
    fn runs(src: &str) -> Vec<Option<(usize, usize)>> {
        let chart = parse_chart(src).expect("parses");
        chart
            .sections
            .iter()
            .flat_map(|section| section.measures())
            .map(|bar| bar.rest_run.map(|run| (run.index, run.bars)))
            .collect()
    }

    #[test]
    fn its_bars_are_all_in_the_chart_each_a_full_rest() {
        let run = [Some((0, 3)), Some((1, 3)), Some((2, 3))];
        for (line, want) in [
            ("R1*3 | C", [run.as_slice(), &[None]].concat()),
            ("| C | R1*3 |", [&[None], run.as_slice()].concat()),
            ("C R1*3", [&[None], run.as_slice()].concat()),
            ("^\"Drums\" R1*3 | C", [run.as_slice(), &[None]].concat()),
            ("|: R1*3 | C :|", [run.as_slice(), &[None]].concat()),
        ] {
            for head in ["4/4", "3/4", "5/4", "6/8"] {
                let src = format!("Song - Artist\n120bpm {head} #C\n\nVS 4\n{line}\n");
                assert_eq!(runs(&src), want, "{head}: {line}");
            }
        }
        let chart = parse_chart("Song - Artist\n120bpm 3/4 #C\n\nVS 4\n^\"Drums\" R1*3 | C\n").expect("parses");
        let bars = chart.sections[0].measures();
        assert_eq!(bars[0].staff_text.len(), 1, "the text is the first bar's");
        assert!(bars[1].staff_text.is_empty());
        let alone = parse_chart("Song - Artist\n120bpm 3/4 #C\n\nVS 4\n^\"Drums\" r2. | r2. | r2. | C\n").expect("parses");
        for (bar, alone) in bars.iter().zip(alone.sections[0].measures()) {
            assert!(crate::edit::commit::same_music(bar, alone), "written out it is the same bar");
        }
    }

    #[test]
    fn a_repeat_s_signs_are_on_its_first_and_last_bars() {
        let chart = parse_chart("Song - Artist\n120bpm 4/4 #C\n\nVS 4\n|: R1*4 :|\n").expect("parses");
        let bars = chart.sections[0].measures();
        use chord_chart::chart::RepeatMark;
        assert_eq!(
            (bars[0].start_repeat, bars[3].end_repeat),
            (RepeatMark::Forward, RepeatMark::Backward)
        );
        assert_eq!((bars[1].start_repeat, bars[2].end_repeat), (RepeatMark::None, RepeatMark::None));
    }

    #[test]
    fn a_recalled_section_s_own_bar_breaks_the_rest() {
        let src = "Song - Artist\n120bpm 4/4 #C\n\nVS 4\nR1*4\n\nCH 2\nC | G\n\nVS 4 = VS\nbar 2: G\n";
        let whole = [Some((0, 4)), Some((1, 4)), Some((2, 4)), Some((3, 4))];
        assert_eq!(
            runs(src),
            [whole.as_slice(), &[None, None], &[None, None, Some((0, 2)), Some((1, 2))]].concat()
        );
    }
}
