//! Layout breaks: `\\break` and `\\pageBreak` in front of a bar, which starts
//! a line or a page with it whatever would fit before it. LilyPond's words.

use chord_chart::chart::LayoutBreak;

/// The break `token` is, if it's one.
#[must_use]
pub fn parse_break(token: &str) -> Option<LayoutBreak> {
    match token {
        "\\break" => Some(LayoutBreak::Line),
        "\\pageBreak" => Some(LayoutBreak::Page),
        _ => None,
    }
}

/// `starts` as it's written.
#[must_use]
pub const fn written(starts: LayoutBreak) -> &'static str {
    match starts {
        LayoutBreak::Line => "\\break",
        LayoutBreak::Page => "\\pageBreak",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::chart::{exporter::keyflow_export::chart_to_keyflow, parse_chart};

    fn breaks(text: &str) -> Vec<Option<LayoutBreak>> {
        let chart = parse_chart(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
        chart
            .sections
            .iter()
            .flat_map(|section| section.measures())
            .map(|bar| bar.starts)
            .collect()
    }

    #[test]
    fn a_break_is_on_the_bar_it_is_written_before() {
        let (line, page) = (Some(LayoutBreak::Line), Some(LayoutBreak::Page));
        for (bars, want) in [
            ("G | C | \\break D | G", vec![None, None, line, None]),
            ("G C \\break D G", vec![None, None, line, None]),
            ("\\pageBreak G C D G", vec![page, None, None, None]),
            ("G\nC\n\\break D\nG", vec![None, None, line, None]),
            ("G | C | \\break [1] ^\"Coda\" D / / / | G", vec![None, None, line, None]),
            ("|: G | \\break C :| \\pageBreak D | G", vec![None, line, page, None]),
            ("G | \\break R1*2 | G", vec![None, line, None, None]),
            ("G | \\break % | D | G", vec![None, line, None, None]),
            ("G\\fermata | C | \\break D\\fermata | G", vec![None, None, line, None]),
        ] {
            let text = format!("Song - Band\n#G 100bpm 4/4\n\nVS 4\n{bars}\n");
            assert_eq!(breaks(&text), want, "{bars}");
            let written = chart_to_keyflow(&parse_chart(&text).unwrap());
            assert_eq!(breaks(&written), want, "written back:\n{written}");
        }
    }

    #[test]
    fn what_is_written_before_a_repeated_bar_is_that_bars() {
        let chart = parse_chart("Song - Band\n#G 100bpm 4/4\n\nVS 6\nG | C |: % | [1] % :| [2] \\break % | D\n").unwrap();
        let bars = chart.sections[0].measures();
        let of =
            |mark: &dyn Fn(&chord_chart::chart::types::Measure) -> bool| (0..bars.len()).filter(|&at| mark(&bars[at])).collect::<Vec<_>>();
        assert_eq!(of(&|bar| bar.start_repeat == chord_chart::chart::RepeatMark::Forward), [2]);
        assert_eq!(of(&|bar| bar.volta_start.is_some()), [3, 4]);
        assert_eq!(of(&|bar| bar.end_repeat == chord_chart::chart::RepeatMark::Backward), [3]);
        assert_eq!(of(&|bar| bar.starts.is_some()), [4]);
        assert_eq!(of(&|bar| bar.simile), [2, 3, 4]);
    }
}
