//! The written part's map set by hand: which note number is which class
//! (old `engine-edit/src/drum_map_set.rs` at `6985ad98f`, with its tests).
//!
//! The map is learned from the recording, and learning can go wrong: on
//! Unbreakable it took the kick as 23 and 46 and left 24 (the kick) and 26
//! (the snare) unmapped, so every target the MIDI gave went to the wrong
//! line. The hand sets it — `{"Kick": 24, "Snare": 26, "Tom 1": 48}` — and
//! every read of the map ([`over`]) puts the hand's over the learned one:
//! a set class is on its notes only, every other pitch the learning gave
//! it unmapped. The document keeps the hand's map as
//! [`editing::EditGroup::note_map`] ([`as_note_map`], [`from_note_map`]).

use std::collections::{BTreeMap, HashMap};

use editing::ClassLabel;

/// One note number's place, as the learning (and the hand) says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mapped {
    pub pitch: u8,
    /// How many notes of it the written part has.
    pub notes: u32,
    /// The class its notes land on; none: unmapped.
    pub class: Option<String>,
    /// The share of its notes on that class's events (0..1).
    pub agreement: f64,
}

/// The hand's map: each class and its note numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HandMap {
    pub classes: Vec<ClassNotes>,
}

/// One class and its notes.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassNotes {
    pub class: String,
    pub pitches: Vec<u8>,
}

/// `set` (`{class: pitch}`) made the hand's map over `old`: each class
/// given is on that note alone; a pitch of 0 or below takes the class out
/// of the hand's map. `clear` starts from none.
#[must_use]
pub fn merged(old: &HandMap, set: &HashMap<String, i64>, clear: bool) -> HandMap {
    let mut classes: Vec<ClassNotes> = if clear { Vec::new() } else { old.classes.clone() };
    let mut given: Vec<(&String, &i64)> = set.iter().collect();
    given.sort();
    for (class, pitch) in given {
        classes.retain(|p| !p.class.eq_ignore_ascii_case(class));
        if let Ok(pitch) = u8::try_from(*pitch)
            && pitch > 0
            && pitch < 128
        {
            // A pitch is one class's: set to another, it leaves the first.
            for p in &mut classes {
                p.pitches.retain(|n| *n != pitch);
            }
            classes.push(ClassNotes {
                class: class.trim().to_owned(),
                pitches: vec![pitch],
            });
        }
    }
    classes.retain(|p| !p.pitches.is_empty());
    classes.sort_by(|a, b| a.class.cmp(&b.class));
    HandMap { classes }
}

/// `learned` with the hand's map over it: a pitch the hand gives a class
/// is that class's (agreement 1); any other pitch the learning gave a
/// class the hand sets is unmapped; a set pitch with no notes is listed
/// with none.
#[must_use]
pub fn over(learned: Vec<Mapped>, hand: &HandMap) -> Vec<Mapped> {
    if hand.classes.is_empty() {
        return learned;
    }
    let owner = |pitch: u8| hand.classes.iter().find(|p| p.pitches.contains(&pitch)).map(|p| p.class.clone());
    let set = |class: &str| hand.classes.iter().any(|p| p.class.eq_ignore_ascii_case(class));
    let mut out: Vec<Mapped> = learned
        .into_iter()
        .map(|mut m| {
            if let Some(class) = owner(m.pitch) {
                m.class = Some(class);
                m.agreement = 1.0;
            } else if m.class.as_deref().is_some_and(set) {
                m.class = None;
            }
            m
        })
        .collect();
    for p in &hand.classes {
        for pitch in &p.pitches {
            if !out.iter().any(|m| m.pitch == *pitch) {
                out.push(Mapped {
                    pitch: *pitch,
                    notes: 0,
                    class: Some(p.class.clone()),
                    agreement: 1.0,
                });
            }
        }
    }
    out.sort_by_key(|m| m.pitch);
    out
}

/// The hand's map as the document keeps it: a class to its note.
#[must_use]
pub fn as_note_map(hand: &HandMap) -> BTreeMap<ClassLabel, u8> {
    hand.classes
        .iter()
        .filter_map(|c| Some((ClassLabel::new(c.class.clone()), *c.pitches.first()?)))
        .collect()
}

/// The document's map as the hand's.
#[must_use]
pub fn from_note_map(map: &BTreeMap<ClassLabel, u8>) -> HandMap {
    HandMap {
        classes: map
            .iter()
            .map(|(class, pitch)| ClassNotes {
                class: class.0.clone(),
                pitches: vec![*pitch],
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learned() -> Vec<Mapped> {
        vec![
            Mapped {
                pitch: 23,
                notes: 40,
                class: Some("Kick".into()),
                agreement: 0.26,
            },
            Mapped {
                pitch: 24,
                notes: 300,
                class: None,
                agreement: 0.04,
            },
            Mapped {
                pitch: 38,
                notes: 120,
                class: Some("Snare".into()),
                agreement: 0.7,
            },
        ]
    }

    #[test]
    fn a_hand_set_map_wins_over_the_learned_one() {
        let set = HashMap::from([("Kick".to_owned(), 24_i64), ("Snare".to_owned(), 26)]);
        let hand = merged(&HandMap::default(), &set, false);
        let map = over(learned(), &hand);
        let class = |pitch: u8| map.iter().find(|m| m.pitch == pitch).and_then(|m| m.class.clone());
        assert_eq!(class(24).as_deref(), Some("Kick"));
        assert_eq!(class(23), None, "the learned kick pitch is let go");
        assert_eq!(class(26).as_deref(), Some("Snare"), "a set pitch with no notes is listed");
        assert_eq!(class(38), None);
    }

    #[test]
    fn a_pitch_set_to_another_piece_leaves_the_first_and_zero_unsets() {
        let first = merged(&HandMap::default(), &HashMap::from([("Tom 1".to_owned(), 48_i64)]), false);
        let moved = merged(&first, &HashMap::from([("Tom 2".to_owned(), 48_i64)]), false);
        assert_eq!(moved.classes.len(), 1);
        assert_eq!(moved.classes[0].class, "Tom 2");
        let gone = merged(&moved, &HashMap::from([("Tom 2".to_owned(), 0_i64)]), false);
        assert!(gone.classes.is_empty());
        assert_eq!(over(learned(), &gone), learned());
    }

    /// Two click classes, no drum word: the hand's map over the learned
    /// one, and through the document's map and back.
    #[test]
    fn click_classes_take_the_hands_notes_the_same_way() {
        let learned = vec![Mapped {
            pitch: 60,
            notes: 8,
            class: Some("Click High".into()),
            agreement: 0.9,
        }];
        let hand = merged(&HandMap::default(), &HashMap::from([("Click Low".to_owned(), 60_i64)]), false);
        let map = over(learned, &hand);
        assert_eq!(map.len(), 1);
        assert_eq!(map[0].class.as_deref(), Some("Click Low"));
        assert_eq!(map[0].agreement, 1.0);
        let kept = as_note_map(&hand);
        assert_eq!(kept.get(&ClassLabel::new("Click Low")), Some(&60));
        assert_eq!(from_note_map(&kept), hand);
    }
}
