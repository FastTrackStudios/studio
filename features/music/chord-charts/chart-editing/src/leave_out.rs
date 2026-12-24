//! A chart with its words or its cues left out, for a player who doesn't
//! need them. Bar for bar the chart: only what is drawn over and under them
//! goes.

use std::ops::Range;

use keyflow_lang::text::chart::read_document;

/// `text` without its `words` (the lyric lanes) or its `cues` (what is said
/// to the band or one player), as asked. Text that doesn't read, as it is.
#[must_use]
pub fn leaving_out(text: &str, words: bool, cues: bool) -> String {
    if !words && !cues {
        return text.to_owned();
    }
    let Ok(chart) = read_document(text) else { return text.to_owned() };
    let headers = crate::transpose::headers(text, &chart);
    let Some(first) = headers.first().copied() else {
        return text.to_owned();
    };
    let blocks = crate::transpose::blocks(text);
    let end = blocks
        .iter()
        .find(|(name, ..)| name == "keyflow")
        .map_or(text.len(), |(_, _, to)| *to);
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..first]);
    let mut at = first;
    let mut in_lane = false;
    for line in text[first..end].split_inclusive('\n') {
        let header = headers.contains(&at);
        at += line.len();
        let bare = line.trim_start();
        // A lane runs to an empty line or the next section; a line of
        // stamps after an empty one is still its own.
        let opens = bare.starts_with("[lyrics") && !line.contains('{');
        let stamped = bare
            .strip_prefix('@')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        in_lane = !header && (opens || stamped || (in_lane && !bare.is_empty() && !bare.starts_with('[')));
        if in_lane && words {
            continue;
        }
        if !cues || header || in_lane || bare.starts_with(['\\', '[', ';']) {
            out.push_str(line);
            continue;
        }
        let kept = without(line, &said(line));
        if !kept.trim().is_empty() || bare.is_empty() {
            out.push_str(&kept);
        }
    }
    // The words may be a part of their own (`--- lyrics ---`).
    let mut from = end;
    for (name, _, to) in blocks.iter().filter(|(_, at, _)| *at >= end) {
        if !(words && name == "lyrics") {
            out.push_str(&text[from..*to]);
        }
        from = *to;
    }
    out
}

/// Where `line` says something: `"Build"`, `^"Build"`, `@guitar "Riff"`.
fn said(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = line[from..].find('"').map(|at| from + at) {
        let Some(close) = line[open + 1..].find('"').map(|at| open + 1 + at) else {
            break;
        };
        let before = &line[from..open];
        let start = match before.trim_end().rfind('@') {
            // Who it's for, right before it.
            Some(at) if !before[at..].trim_end().contains(char::is_whitespace) => from + at,
            _ => open - usize::from(before.ends_with('^')),
        };
        let end = line[close + 1..].find(|c: char| c != ' ').map_or(line.len(), |at| close + 1 + at);
        out.push(start..end);
        from = close + 1;
    }
    out
}

fn without(line: &str, ranges: &[Range<usize>]) -> String {
    let mut out = line.to_owned();
    for range in ranges.iter().rev() {
        out.replace_range(range.clone(), "");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::leaving_out;

    const CHART: &str = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\n@guitar \"Riff\"\n\"Easy\" G // ^\"Lift\" C //\ndyn mf\nEm\nD\nC\n[lyrics lrc]\n\
                         @1 One @1:3 two\n@3 three\n\nCH 2 \"Big\"\nG\nD\n\nVS\n[lyrics lrc]\n@1 Four\n";

    fn page(text: &str) -> chart::ChartPage {
        crate::page_of(text, &tempo_map::TempoMap::default(), "Steady").unwrap_or_else(|why| panic!("{why}\n{text}"))
    }

    /// Each bar's number and chord line.
    fn bars(page: &chart::ChartPage) -> Vec<(u32, Vec<chart::Slot>)> {
        page.bars().map(|bar| (bar.number, bar.slots.clone())).collect()
    }

    #[test]
    fn the_words_go_and_every_bar_stays() {
        let left = leaving_out(CHART, true, false);
        assert!(
            !left.contains("lyrics") && !left.contains("One") && !left.contains("Four"),
            "{left}"
        );
        assert!(left.contains("@guitar \"Riff\"") && left.contains("dyn mf"), "{left}");
        assert_eq!(bars(&page(&left)), bars(&page(CHART)));
    }

    #[test]
    fn the_cues_go_and_the_words_dynamics_and_sections_stay() {
        let left = leaving_out(CHART, false, true);
        assert!(
            !left.contains("Riff") && !left.contains("Easy") && !left.contains("Lift") && !left.contains('^'),
            "{left}"
        );
        assert!(
            left.contains("CH 2 \"Big\"") && left.contains("@1 One @1:3 two") && left.contains("dyn mf"),
            "{left}"
        );
        assert_eq!(bars(&page(&left)), bars(&page(CHART)));
    }

    #[test]
    fn nothing_left_out_is_the_chart_and_so_is_text_that_doesnt_read() {
        assert_eq!(leaving_out(CHART, false, false), CHART);
        assert_eq!(leaving_out("", true, true), "");
    }
}
