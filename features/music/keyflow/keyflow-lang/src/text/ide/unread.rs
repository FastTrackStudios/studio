//! The words of a chart that don't read: each is left off the page, so each
//! is said, where it stands in the text.

use super::Diagnostic;
use crate::text::chart::Unread;
use crate::text::parsing::TextSpan;

/// A warning for every word of `unread`, at its place in `text`.
pub(super) fn warn(text: &str, unread: &[Unread], diagnostics: &mut Vec<Diagnostic>) {
    // Lines are read in order, so each is looked for after the one before;
    // one read again (a section that replays another) is already said.
    let mut from = 0;
    for Unread { line, words } in unread {
        let Some(start) = text[from..].find(line.trim()).map(|at| from + at) else {
            continue;
        };
        let end = start + line.trim().len();
        let mut at = start;
        for word in words {
            if let Some((found, len)) = place(&text[at..end], word) {
                let range = TextSpan::new(at + found, len);
                let word = &text[range.start..range.start + len];
                diagnostics.push(Diagnostic::warning(
                    "kf002-unread-word",
                    format!("\u{201c}{word}\u{201d} doesn't read: it isn't on the page"),
                    range,
                ));
                at = range.start + len;
            }
        }
        from = end;
    }
}

/// Where `word` stands on its own in `line`, and how long it is there: a
/// word the reader gave a length (`Hm7_4`) was written without one.
fn place(line: &str, word: &str) -> Option<(usize, usize)> {
    let whole = |word: &str| {
        line.match_indices(word)
            .find(|(at, _)| {
                let apart = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || c == '|');
                apart(line[..*at].chars().next_back()) && apart(line[at + word.len()..].chars().next())
            })
            .map(|(at, _)| (at, word.len()))
    };
    let bare = word.rsplit_once('_').map(|(bare, _)| bare).filter(|bare| !bare.is_empty());
    whole(word).or_else(|| bare.and_then(whole))
}

#[cfg(test)]
mod tests {
    use crate::text::ide::analyze;

    /// The words of `body` said not to read.
    fn unread(body: &str) -> Vec<String> {
        let text = format!("Song\n#C 120bpm 4/4\n\nVS\n{body}\n");
        analyze(&text)
            .diagnostics
            .iter()
            .map(|found| text[found.range.start..found.range.start + found.range.len].to_owned())
            .collect()
    }

    #[test]
    fn a_word_that_is_no_chord_is_said() {
        assert_eq!(unread("G Hm7 D Xyz"), ["Hm7", "Xyz"]);
        assert_eq!(unread("| G Hm7 | D |\nC Hm7"), ["Hm7", "Hm7"]);
        assert_eq!(unread("Hm7_2 G_2"), ["Hm7_2"]);
    }

    #[test]
    fn what_reads_is_not_said() {
        for body in [
            "G D/F# Em7 Cadd9",
            "| G . C/E . | Bb7#9_2 Ebmaj7_2 |",
            "|: G C :|x2",
            "G / / D",
            "r1 % C r4 G_4 s2",
            "\"Drums\" G ^\"stop\" D",
            "G \\fermata D >C 'G",
            "m{ c4 d e f }",
            "1 4 5sus 6m7",
        ] {
            assert_eq!(unread(body), Vec::<String>::new(), "{body}");
        }
    }

    #[test]
    fn every_word_of_the_charts_we_ship_reads() {
        for (name, text) in [
            ("harbor-lights", include_str!("../../../fixtures/charts/harbor-lights.kf")),
            ("paper-boats", include_str!("../../../fixtures/charts/paper-boats.kf")),
            ("steady-ground", include_str!("../../../fixtures/charts/steady-ground.kf")),
            ("two-roads", include_str!("../../../fixtures/charts/two-roads.kf")),
        ] {
            let said: Vec<_> = analyze(text).diagnostics.into_iter().map(|found| found.message).collect();
            assert!(said.is_empty(), "{name}: {said:?}");
        }
    }
}
