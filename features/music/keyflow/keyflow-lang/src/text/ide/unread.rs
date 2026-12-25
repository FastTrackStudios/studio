//! The words of a chart that don't read: each is left off the page, so each
//! is said, where it stands in the text.

use super::Diagnostic;
use crate::text::chart::Unread;
use crate::text::chord::Chord;
use crate::text::parsing::{Lexer, TextSpan};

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
                    if run_together(word) {
                        format!("\u{201c}{word}\u{201d} is chords run together: only the first is on the page")
                    } else if let Some(rest) = letters_left(word) {
                        format!("\u{201c}{word}\u{201d}: \u{201c}{rest}\u{201d} is no part of a chord, and isn't on the page")
                    } else {
                        format!("\u{201c}{word}\u{201d} doesn't read: it isn't on the page")
                    },
                    range,
                ));
                at = range.start + len;
            }
        }
        from = end;
    }
}

/// Qualities written with capitals that also name roots.
const CAPITALS: [&str; 10] = ["MAJ", "MA", "ADD", "Add", "ALT", "Alt", "DIM", "Dim", "AUG", "Aug"];

/// Whether another root stands after a chord's own with no space between
/// (`DmEm`): the first is read and the rest is not. A bass (`C/E`) is the
/// chord's own, and `MAJ`, `ADD`, `DIM` and `AUG` are qualities.
pub(crate) fn run_together(word: &str) -> bool {
    let word = word.split('_').next().unwrap_or_default().trim_start_matches(['>', '.', '\'']);
    let mut plain = word.to_owned();
    for quality in CAPITALS {
        plain = plain.replace(quality, "");
    }
    plain.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '/'))
        && plain.starts_with(|c: char| matches!(c, 'A'..='G' | '1'..='7'))
        && plain
            .char_indices()
            .skip(1)
            .any(|(at, c)| matches!(c, 'A'..='G') && !plain[..at].ends_with('/'))
}

/// The letters after a chord that are no part of it (`Emz`: `z`): the chord
/// is read and they are not. Its marks and its length are its own.
pub(crate) fn letters_left(word: &str) -> Option<String> {
    let chord = word.trim_start_matches(['>', '.', '!', '\'']);
    let chord = chord.split(['_', '\'', '^', '/']).next().unwrap_or_default();
    let mut chord = chord.to_owned();
    for quality in CAPITALS {
        chord = chord.replace(quality, &quality.to_lowercase());
    }
    let tokens = Lexer::new(chord).tokenize();
    let left = Chord::parse(&tokens).ok()?.letters_left(&tokens);
    (!left.is_empty()).then_some(left)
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
    fn chords_run_together_are_said() {
        assert_eq!(unread("Dm / DmEm / G CDm7 | 1Dm"), ["DmEm", "CDm7", "1Dm"]);
        let text = "Song\n#C 120bpm 4/4\n\nVS\nDmEm G\n";
        assert!(analyze(text).diagnostics[0].message.contains("run together"));
    }

    #[test]
    fn letters_that_are_no_part_of_a_chord_are_said() {
        assert_eq!(unread("Emz G Cq7 | Gmaj7x_2 'Dmzz_2"), ["Emz", "Cq7", "Gmaj7x_2", "'Dmzz_2"]);
        let text = "Song\n#C 120bpm 4/4\n\nVS\nEmz G\n";
        assert!(
            analyze(text).diagnostics[0]
                .message
                .contains("\u{201c}z\u{201d} is no part of a chord")
        );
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
            "Csus Csus2 C7sus4 C6sus4 Cdim7 Caug C+ Co7 Cmmaj7 Cm(maj7) Cmin7 Cmi7 C-7 Cadd9 Cmadd11 C7alt C7b9 C7(b9,#11)",
            "Cno3 C5 C6/9 C69 Cm7b5 Gsus4_2 'C C' C't C_8t e iv vi7 V7 bVII viio7 IVmaj7 1sus 4maj7 5no3",
            "CMaj7 CM7 GMAJ7 F#Add9 C#m7/G# DmMaj7 BbDim7",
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
