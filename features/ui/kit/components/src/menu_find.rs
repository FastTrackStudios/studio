//! Finding a row in a menu by typing: what's typed as its keys come in
//! ([`typed`]), and the rows that say it ([`found`]).

use crate::MenuRow;

/// The most rows drawn under one heading of what's found: past that, typing
/// more is quicker than reading on, and two headings of them still fit a
/// mixer 300 px tall.
pub const MOST: usize = 4;

/// The rows of what's offered that say every word typed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub rows: Vec<MenuRow>,
    /// Where each of `rows` is among what was offered.
    pub at: Vec<usize>,
}

/// The rows of `offered` (headings, each over its items) whose label has
/// every word of `typed` in it, big or small letters: in their own order,
/// those that can be picked first, no more than `most` under a heading. The
/// heading says how many more there are, and one over nothing isn't there.
#[must_use]
pub fn found(offered: &[MenuRow], typed: &str, most: usize) -> Found {
    let words: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    let says = |label: &str| {
        let label = label.to_lowercase();
        words.iter().all(|word| label.contains(word.as_str()))
    };
    let mut out = Found::default();
    let mut rest = offered.iter().enumerate().peekable();
    while rest.peek().is_some() {
        let heading = rest.next_if(|(_, row)| matches!(row, MenuRow::Heading(_)));
        let (mut hits, mut dim) = (Vec::new(), Vec::new());
        while let Some((at, row)) = rest.next_if(|(_, row)| !matches!(row, MenuRow::Heading(_))) {
            match row {
                MenuRow::Item { label, enabled: true, .. } | MenuRow::Dotted { label, .. } if says(label) => hits.push((at, row)),
                MenuRow::Item { label, .. } if says(label) => dim.push((at, row)),
                _ => {}
            }
        }
        hits.append(&mut dim);
        if hits.is_empty() {
            continue;
        }
        if let Some((at, MenuRow::Heading(label))) = heading {
            let label = if hits.len() > most {
                format!("{label} ({most} of {})", hits.len())
            } else {
                label.clone()
            };
            out.rows.push(MenuRow::Heading(label));
            out.at.push(at);
        }
        for (at, row) in hits.into_iter().take(most) {
            out.rows.push(row.clone());
            out.at.push(at);
        }
    }
    out
}

/// Whether a menu keeps `key` from the window under it, which would
/// take it for a shortcut: Backspace on an empty field, or with none, deletes the clips
/// picked in the arrangement, Ctrl+A picks them all. Every key but the space
/// bar before anything is typed, which plays the song still.
#[must_use]
pub fn keeps(now: &str, key: &str, whole: bool) -> bool {
    whole || key != " " || !now.is_empty()
}

/// What's typed after `key` (as the platform names it) is pressed, or none
/// when the key types nothing. Backspace takes the last letter, or with
/// `whole` all of it.
#[must_use]
pub fn typed(now: &str, key: &str, whole: bool) -> Option<String> {
    if key == "Backspace" {
        let mut left = now.to_owned();
        left.pop();
        return (!now.is_empty()).then(|| if whole { String::new() } else { left });
    }
    let mut letters = key.chars();
    let letter = letters.next().filter(|letter| !letter.is_control())?;
    // A name (`ArrowDown`, `F2`) is no letter, nor is a space before one.
    if whole || letters.next().is_some() || letter == ' ' && now.is_empty() {
        return None;
    }
    Some(format!("{now}{letter}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered() -> Vec<MenuRow> {
        vec![
            MenuRow::Heading("Send to".into()),
            MenuRow::Item {
                label: "Verb Kick  would feed back".into(),
                checked: false,
                enabled: false,
            },
            MenuRow::item("VOX Verb", true),
            MenuRow::item("GTR Verb", false),
            MenuRow::item("Kick", false),
            MenuRow::Heading("Goes to".into()),
            MenuRow::item("Master", true),
            MenuRow::item("VOX BUS", false),
        ]
    }

    #[test]
    fn typing_leaves_the_rows_that_say_every_word() {
        let verbs = found(&offered(), "verb", MOST);
        assert_eq!(verbs.at, [0, 2, 3, 1], "the one that can't be picked last, no heading over nothing");
        assert_eq!(verbs.rows[1], MenuRow::item("VOX Verb", true), "ticked as it was");
        assert_eq!(found(&offered(), "VERB vo", MOST).at, [0, 2]);
        assert_eq!(found(&offered(), "vox", MOST).at, [0, 2, 5, 7]);
        assert_eq!(found(&offered(), "snare", MOST), Found::default());
    }

    #[test]
    fn a_long_answer_says_how_much_more_there_is() {
        let two = found(&offered(), "verb", 2);
        assert_eq!(two.at, [0, 2, 3]);
        assert_eq!(two.rows[0], MenuRow::Heading("Send to (2 of 3)".into()));
    }

    #[test]
    fn keys_spell_and_take_back() {
        assert_eq!(typed("ver", "b", false).as_deref(), Some("verb"));
        assert_eq!(typed("vox", " ", false).as_deref(), Some("vox "));
        assert_eq!(typed("", " ", false), None);
        assert_eq!(typed("verb", "Backspace", false).as_deref(), Some("ver"));
        assert_eq!(typed("verb", "Backspace", true).as_deref(), Some(""));
        assert_eq!(typed("", "Backspace", false), None);
        assert_eq!(typed("", "ArrowDown", false), None);
        assert_eq!(typed("a", "z", true), None, "a shortcut is no letter");
    }

    #[test]
    fn no_key_but_the_space_bar_gets_past_the_field() {
        for now in ["", "verb"] {
            for key in ["Backspace", "Delete", "s", "Tab", "F2", "Home"] {
                assert!(keeps(now, key, false), "{key} with {now:?} typed");
            }
            for key in ["a", "x", "z", " ", "Backspace"] {
                assert!(keeps(now, key, true), "Ctrl+{key} with {now:?} typed");
            }
        }
        assert!(!keeps("", " ", false), "the space bar plays the song still");
        assert!(keeps("vox", " ", false));
    }
}
