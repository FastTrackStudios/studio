//! A multi-measure rest (`R1*4`) edited: written out as bars of their own
//! for an edit inside it, and rests side by side made one.

use chord_chart::Chart;
use chord_chart::chart::types::Measure;

use super::commit::lead;
use crate::text::chart::parse_chart;
use crate::text::rests::{bar_rest, parse_rest_run, rest_run};

/// `text` with the rest that bar `bar` (from 0) is in written out, a bar a
/// line, and the bars it was; None when it's in none.
///
/// # Errors
/// The rest is on a line played again (`x2`), which can't be broken.
pub fn written_out(text: &str, chart: &Chart, bar: usize) -> Result<Option<(String, std::ops::Range<usize>)>, String> {
    let bars = measures(chart);
    let Some(measure) = bars.get(bar) else { return Ok(None) };
    let (Some(run), Some(span)) = (measure.rest_run, measure.source_span) else {
        return Ok(None);
    };
    let own = &text[span.start..span.start + span.len];
    let rest = bar_rest(measure.time_signature);
    let marks = lead(own);
    let first = if marks.is_empty() {
        rest.clone()
    } else {
        format!("{marks} {rest}")
    };
    let mut lines = vec![first];
    lines.resize(run.bars, rest);
    let out = format!("{}{}{}", &text[..span.start], lines.join("\n"), &text[span.start + span.len..]);
    if measures(&parse_chart(&out)?).len() != bars.len() {
        return Err("its line is played again (`x2`): write the line out first".to_owned());
    }
    let start = bar - run.index;
    Ok(Some((out, start..start + run.bars)))
}

/// `text` with the whole-bar rests side by side among bars `among` (from 0)
/// made one: `r1 | r1 | r1` is `R1*3`. A mark, a repeat sign or a new
/// section between two keeps them apart.
///
/// # Errors
/// The text doesn't read.
pub fn joined(text: &str, among: std::ops::Range<usize>) -> Result<String, String> {
    let chart = parse_chart(text)?;
    let bars = measures(&chart);
    // Each rest found: its first bar, how many, where its text is.
    let mut found: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut open = false;
    for at in among.start..among.end.min(bars.len()) {
        let bar = bars[at];
        let rest = bar_rest(bar.time_signature);
        let Some(span) = bar.source_span.filter(|_| bar.rest_run.is_none()) else {
            open = false;
            continue;
        };
        let (start, end) = (span.start, span.start + span.len);
        let own = &text[start..end];
        if open
            && own == rest
            && let Some(last) = found.last_mut()
            && bars[last.0].time_signature == bar.time_signature
            && text.get(last.3..start).is_some_and(plain_barline)
        {
            last.1 += 1;
            last.3 = end;
            continue;
        }
        open = opens(own, &rest);
        if open {
            found.push((at, 1, end - rest.len(), end));
        }
    }
    let mut out = text.to_owned();
    for (first, count, start, end) in found.into_iter().rev().filter(|rest| rest.1 > 1) {
        out.replace_range(start..end, &rest_run(count, bars[first].time_signature));
    }
    if measures(&parse_chart(&out)?).len() == bars.len() {
        Ok(out)
    } else {
        Ok(text.to_owned())
    }
}

/// `cells` (bars as typed) with each `R1*4` written out in `meter`, and
/// where each was: its first cell and its bars.
pub(super) fn cells_written_out(cells: &[&str], meter: (u8, u8)) -> (Vec<String>, Vec<std::ops::Range<usize>>) {
    let mut out: Vec<String> = Vec::with_capacity(cells.len());
    let mut runs = Vec::new();
    for cell in cells {
        let marks = lead(cell);
        let run = cell.trim_start().strip_prefix(marks).and_then(|rest| parse_rest_run(rest.trim()));
        let Some(bars) = run else {
            out.push((*cell).to_owned());
            continue;
        };
        let rest = bar_rest(meter);
        runs.push(out.len()..out.len() + bars);
        out.push(if marks.is_empty() {
            rest.clone()
        } else {
            format!("{marks} {rest}")
        });
        out.resize(out.len() + bars - 1, rest);
    }
    (out, runs)
}

/// Whether `bar` is `rest`, after nothing or the marks that lead into it.
pub(super) fn opens(bar: &str, rest: &str) -> bool {
    bar.trim_start().strip_prefix(lead(bar)).is_some_and(|music| music.trim() == rest) && bar.ends_with(rest)
}

/// Whether what's between two bars is a barline and nothing more: `|`, or
/// a line's end.
fn plain_barline(between: &str) -> bool {
    between.split('\n').all(|part| matches!(part.trim(), "" | "|"))
}

fn measures(chart: &Chart) -> Vec<&Measure> {
    chart.sections.iter().flat_map(|section| section.measures()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::commit::splice_syntax;

    const HEAD: &str = "T - A\n#C 4/4\n\n";

    fn body(text: &str) -> &str {
        text.strip_prefix(HEAD).expect("the head as it was")
    }

    #[test]
    fn rests_side_by_side_are_one_up_to_a_mark() {
        for (was, want) in [
            ("VS\nr1 | r1 | r1 | C\n", "VS\nR1*3 | C\n"),
            ("VS\nr1\nr1\nC\nr1\n", "VS\nR1*2\nC\nr1\n"),
            ("VS\n| C | r1 |\n| r1 | r1 |\n", "VS\n| C | R1*3 |\n"),
            ("VS\n\"Drums\" r1 | r1 | \"In\" r1 | r1\n", "VS\n\"Drums\" R1*2 | \"In\" R1*2\n"),
            ("VS\nr1 |: r1 | r1 :| r1\n", "VS\nr1 |: R1*2 :| r1\n"),
            ("VS\nr1\nr1\n\nCH\nr1\nr1\n", "VS\nR1*2\n\nCH\nR1*2\n"),
        ] {
            assert_eq!(body(&joined(&format!("{HEAD}{was}"), 0..99).expect("reads")), want, "{was}");
        }
    }

    #[test]
    fn a_long_rest_is_written_out_and_made_one_again() {
        for was in ["VS\nC\n\"Drums\" R1*3\nG\n", "VS\nR1*4\n", "VS\n^\"D.S.\" [1] R1*2\nC\n"] {
            let text = format!("{HEAD}{was}");
            let chart = parse_chart(&text).expect("reads");
            let first = usize::from(was.starts_with("VS\nC"));
            assert_eq!(
                written_out(&text, &chart, first + 2).map(|out| out.is_some()),
                Ok(!was.contains("[1]"))
            );
            let (out, bars) = written_out(&text, &chart, first + 1).expect("can be").expect("in the rest");
            assert_eq!(bars.start, first);
            assert!(!out.contains("R1*"), "{out}");
            assert_eq!(joined(&out, bars).as_deref(), Ok(text.as_str()));
        }
    }

    #[test]
    fn one_typed_or_pasted_is_as_many_bars_as_it_says() {
        for (was, at, typed, want) in [
            ("VS\n| C | G | Am | F |\n", 1, "R1*2", "VS\n| C | R1*2 | F |\n"),
            ("VS\nC\nG\nAm\nF\n", 0, "\"Drums\" R1*3 | D", "VS\n\"Drums\" R1*3\nD\n"),
            ("VS\nC\nG\n", 1, "R1*4", "VS\nC\nR1*4\n"),
            // Rests typed over rests are the rest there was.
            ("VS\nR1*4\n", 1, "R1*2", "VS\nR1*4\n"),
        ] {
            let text = format!("{HEAD}{was}");
            let chart = parse_chart(&text).expect("reads");
            let (out, _) = splice_syntax(&text, &chart, at, typed).unwrap_or_else(|why| panic!("{typed} in {was}: {why}"));
            assert_eq!(
                body(&out).replace(" |\n", "\n").replace("\n| ", "\n"),
                want.replace(" |\n", "\n").replace("\n| ", "\n"),
                "{typed} in {was}"
            );
        }
    }

    #[test]
    fn a_rest_over_two_sections_is_refused() {
        let text = format!("{HEAD}VS\nC\nG\n\nCH\nAm\nF\n");
        let chart = parse_chart(&text).expect("reads");
        assert!(splice_syntax(&text, &chart, 1, "R1*2").is_err());
    }
}
