//! Barlines: `\\doubleBar`, `\\finalBar` and `\\dashedBar` in front of a bar,
//! which is closed with that line. A long rest is closed after its last bar.

use chord_chart::chart::BarlineStyle;

/// The barline `token` is, if it's one.
#[must_use]
pub fn parse_barline(token: &str) -> Option<BarlineStyle> {
    match token {
        "\\doubleBar" => Some(BarlineStyle::LightLight),
        "\\finalBar" => Some(BarlineStyle::LightHeavy),
        "\\dashedBar" => Some(BarlineStyle::Dashed),
        _ => None,
    }
}

/// `line` as it's written; a plain line and those only other programs
/// write have no word.
#[must_use]
pub const fn written(line: BarlineStyle) -> Option<&'static str> {
    match line {
        BarlineStyle::LightLight => Some("\\doubleBar"),
        BarlineStyle::LightHeavy | BarlineStyle::HeavyHeavy => Some("\\finalBar"),
        BarlineStyle::Dashed => Some("\\dashedBar"),
        BarlineStyle::Normal | BarlineStyle::HeavyLight | BarlineStyle::None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::chart::{exporter::keyflow_export::chart_to_keyflow, parse_chart};

    fn lines(text: &str) -> Vec<BarlineStyle> {
        let chart = parse_chart(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
        chart
            .sections
            .iter()
            .flat_map(|section| section.measures())
            .map(|bar| bar.end_barline)
            .collect()
    }

    #[test]
    fn a_barline_closes_the_bar_it_is_written_before() {
        use BarlineStyle::{Dashed, LightHeavy as Final, LightLight as Double, Normal as Plain};
        for (bars, want) in [
            ("G | \\doubleBar C | D | G", vec![Plain, Double, Plain, Plain]),
            ("G \\finalBar C D G", vec![Plain, Final, Plain, Plain]),
            ("G\n\\doubleBar C // D //\nD\n\\dashedBar G", vec![Plain, Double, Plain, Dashed]),
            ("G | \\break \\doubleBar [1] D / / / | G", vec![Plain, Double, Plain]),
            ("G | \\doubleBar % | % | G", vec![Plain, Double, Plain, Plain]),
            ("G | \\doubleBar R1*3 | G", vec![Plain, Plain, Plain, Double, Plain]),
            ("G\n<< \\doubleBar C ; m{ C:52 r2 } >>\nG", vec![Plain, Double, Plain]),
            ("G\n\\doubleBar << C ; m{ C:52 r2 } >>\nG", vec![Plain, Double, Plain]),
        ] {
            let text = format!("Song - Band\n#G 100bpm 4/4\n\nVS {}\n{bars}\n", want.len());
            assert_eq!(lines(&text), want, "{bars}");
            let written = chart_to_keyflow(&parse_chart(&text).unwrap());
            assert_eq!(lines(&written), want, "written back:\n{written}");
        }
    }

    #[test]
    fn a_barline_leaves_the_music_as_long_as_it_was() {
        use crate::text::bar_times::{BarClock, bar_times};
        let times = |bars: &str| {
            let chart = parse_chart(&format!("Song - Band\n#G 120bpm 4/4\n\nVS 4\n{bars}\n")).unwrap();
            let times: Vec<f64> = bar_times(&chart, BarClock::at(0.0)).iter().map(|bar| bar.start).collect();
            times
        };
        // A final line in the middle doesn't end the song, nor open a repeat.
        let lined = times("\\doubleBar G | \\finalBar C :| \\dashedBar D | G");
        assert_eq!(lined, times("G | C :| D | G"));
        assert_eq!(lined, [0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    }
}
