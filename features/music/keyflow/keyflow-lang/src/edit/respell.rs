//! A chord symbol written by its other name: `C#7` as `Db7`, `F#/A#` as
//! `Gb/Bb`, and back, as J does a note.

use super::chords::{Slot, parts, pull_of};
use super::input::{InputState, Outcome, Pos, Score};

/// Each sharp's other name. A white key's (`E#`) goes one way: `F` stays.
const SHARPS: [(&str, &str); 7] = [
    ("C#", "Db"),
    ("D#", "Eb"),
    ("F#", "Gb"),
    ("G#", "Ab"),
    ("A#", "Bb"),
    ("E#", "F"),
    ("B#", "C"),
];

/// Each flat's.
const FLATS: [(&str, &str); 7] = [
    ("Db", "C#"),
    ("Eb", "D#"),
    ("Gb", "F#"),
    ("Ab", "G#"),
    ("Bb", "A#"),
    ("Cb", "B"),
    ("Fb", "E"),
];

/// `token` by its other name, its marks and quality kept: the root and the
/// bass both from sharps to flats, or both back (the root says which). None
/// when neither has another (`Am7`, a degree).
#[must_use]
pub fn other_name(token: &str) -> Option<String> {
    let (token, pull) = token.split_at(token.len() - pull_of(token));
    let (marks, root, quality, under) = parts(token)?;
    // `6/9/A#`: the bass is after the last slash.
    let (more, bass) = under.rsplit_once('/').map_or((under, None), |(more, bass)| (more, Some(bass)));
    let from_sharps = root.contains('#') || (!root.contains('b') && bass.is_some_and(|bass| bass.contains('#')));
    let names = if from_sharps { SHARPS } else { FLATS };
    let other = |name: &str| names.iter().find(|(had, _)| *had == name).map(|(_, to)| *to);
    let (new_root, new_bass) = (other(root), bass.and_then(other));
    if new_root.is_none() && new_bass.is_none() {
        return None;
    }
    let bass = new_bass.or(bass).map_or(String::new(), |bass| format!("/{bass}"));
    Some(format!("{marks}{}{quality}{more}{bass}{pull}", new_root.unwrap_or(root)))
}

/// The chord symbol sounding at `at` written by its other name.
pub fn respell(score: &mut Score, at: Pos) -> Outcome {
    let event = score.chords.get_mut(at.bar).and_then(|line| {
        let i = line.index_at(at.tick)?;
        line.events.get_mut(i)
    });
    let Some(Slot::Chord(token)) = event.map(|event| &mut event.slot) else {
        return Outcome::refuse("No chord there");
    };
    let Some(other) = other_name(token) else {
        return Outcome::refuse(format!("{token} has no other name: J is for a sharp or a flat"));
    };
    *token = other;
    Outcome::bars(vec![at.bar])
}

impl InputState {
    /// J while chord symbols are entered: the selected one respelled.
    pub(super) fn respell_symbol(&self, score: &mut Score) -> Outcome {
        self.selected
            .map_or_else(|| Outcome::refuse("Nothing selected to respell"), |at| respell(score, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chord_goes_to_its_other_name_and_back() {
        let pairs = [
            ("C#7", "Db7"),
            ("F#/A#", "Gb/Bb"),
            ("'G#m7", "'Abm7"),
            ("D/F#", "D/Gb"),
            ("A#6/9", "Bb6/9"),
            ("C#'", "Db'"),
        ];
        for (sharp, flat) in pairs {
            assert_eq!(other_name(sharp).as_deref(), Some(flat));
            assert_eq!(other_name(flat).as_deref(), Some(sharp));
        }
    }

    #[test]
    fn the_quality_is_not_a_name_and_a_white_key_or_degree_has_no_other() {
        assert_eq!(other_name("C#7b9").as_deref(), Some("Db7b9"));
        assert_eq!(other_name("C#/E#").as_deref(), Some("Db/F"));
        for one in ["Am7", "C/E", "E7#9", "#4", "6m"] {
            assert_eq!(other_name(one), None, "{one}");
        }
    }
}
