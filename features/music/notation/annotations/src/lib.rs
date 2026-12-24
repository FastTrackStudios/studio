//! One person's own marks over a chart: ink, a highlighter, a few words.
//! They are nobody else's and never part of the chart: a chart edit doesn't
//! touch them, and they don't touch the chart.
//!
//! A mark is held to its music, not to the page: it is anchored to a bar of
//! a named section ([`Anchor`]), and its points are measured in that bar's
//! box ([`Point`]). So it stays on its bar when the page is another width,
//! when the chart is engraved again, and when bars are written before its
//! section.
//!
//! The same person's marks from two devices come together with
//! [`Annotations::merge`]: every mark either drew, less every mark either
//! rubbed out. A mark's id is its own for good, so one rubbed out and
//! brought back ([`Applied::undo`]) comes back under another.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most points a stroke keeps: a line drawn for a minute.
pub const MOST_POINTS: usize = 4_096;
/// The most letters a mark's words have.
pub const MOST_LETTERS: usize = 280;

/// The file `who`'s marks on the chart called `stem` are kept in, beside it:
/// `Harbor Lights.Ann.annotations.json`.
#[must_use]
pub fn file_name(stem: &str, who: &str) -> String {
    let safe = |letter: char| {
        if letter.is_alphanumeric() || matches!(letter, '-' | '_' | '@' | ' ') {
            letter
        } else {
            '-'
        }
    };
    let who: String = who.trim().chars().map(safe).collect();
    let who = if who.is_empty() { "me" } else { &who };
    alloc::format!("{stem}.{who}.annotations.json")
}

/// The bar a mark is on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Anchor {
    /// Its section as the chart names it, numbered (`Verse 2`).
    pub section: String,
    /// Its place in that section, from 1.
    pub bar: u32,
}

/// A place by a bar's box: `across` 0 at its left bar line and 1 at its
/// right, `down` 0 at the staff's top line and 1 at its bottom. Outside 0 to
/// 1 it's beside the bar: over the staff, or in the next bar of the line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub across: f32,
    pub down: f32,
}

/// What a mark is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Colour {
    #[default]
    Red,
    Blue,
    Green,
    Orange,
    Black,
}

impl Colour {
    pub const ALL: [Colour; 5] = [Colour::Red, Colour::Blue, Colour::Green, Colour::Orange, Colour::Black];
}

/// What a mark is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A pen's line.
    Ink { points: Vec<Point> },
    /// A highlighter's, wide and see-through.
    Highlight { points: Vec<Point> },
    /// Words written at a place.
    Words { at: Point, words: String },
}

/// One mark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Mark {
    /// Its own for good: one a device made at random.
    pub id: u64,
    pub on: Anchor,
    pub colour: Colour,
    pub kind: Kind,
}

/// One person's marks on one chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Annotations {
    /// In the order they were drawn: a later one is over an earlier.
    #[serde(default)]
    marks: Vec<Mark>,
    /// The marks rubbed out, so another device's copy doesn't bring them back.
    #[serde(default)]
    erased: BTreeSet<u64>,
}

/// What a person does with their marks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AnnotationAction {
    Draw {
        mark: Mark,
    },
    /// Rub one out.
    Erase {
        id: u64,
    },
    /// Rub all of them out.
    Clear,
}

/// Why an action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AnnotationError {
    #[error("nothing was drawn")]
    Empty,
    #[error("a stroke has at most {MOST_POINTS} points, and words {MOST_LETTERS} letters")]
    TooLong,
    #[error("a mark's place isn't a number")]
    NotAPlace,
    #[error("there is a mark with this id")]
    Taken,
    #[error("there's no such mark")]
    NoSuchMark,
    #[error("there are no marks to clear")]
    NothingToClear,
}

/// An action done: the marks after it, and what takes it back.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub annotations: Annotations,
    pub undo: Vec<AnnotationAction>,
}

impl Annotations {
    #[must_use]
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// The marks after `action`, and what takes it back.
    ///
    /// # Errors
    ///
    /// Nothing drawn, or too much; no such mark; nothing to clear.
    pub fn apply(&self, action: &AnnotationAction) -> Result<Applied, AnnotationError> {
        let mut after = self.clone();
        let undo = match action {
            AnnotationAction::Draw { mark } => {
                mark.kind.check()?;
                if self.erased.contains(&mark.id) || self.marks.iter().any(|had| had.id == mark.id) {
                    return Err(AnnotationError::Taken);
                }
                after.marks.push(mark.clone());
                alloc::vec![AnnotationAction::Erase { id: mark.id }]
            }
            AnnotationAction::Erase { id } => {
                let at = self
                    .marks
                    .iter()
                    .position(|mark| mark.id == *id)
                    .ok_or(AnnotationError::NoSuchMark)?;
                let mark = after.marks.remove(at);
                after.erased.insert(*id);
                alloc::vec![after.drawn_again(mark)]
            }
            AnnotationAction::Clear => {
                if self.marks.is_empty() {
                    return Err(AnnotationError::NothingToClear);
                }
                let marks = core::mem::take(&mut after.marks);
                after.erased.extend(marks.iter().map(|mark| mark.id));
                marks.into_iter().map(|mark| after.drawn_again(mark)).collect()
            }
        };
        Ok(Applied { annotations: after, undo })
    }

    /// These and another device's: every mark either drew, less every mark
    /// either rubbed out.
    #[must_use]
    pub fn merge(&self, other: &Annotations) -> Annotations {
        let erased: BTreeSet<u64> = self.erased.union(&other.erased).copied().collect();
        let mut marks: Vec<Mark> = Vec::with_capacity(self.marks.len());
        for mark in self.marks.iter().chain(&other.marks) {
            if !erased.contains(&mark.id) && !marks.iter().any(|had| had.id == mark.id) {
                marks.push(mark.clone());
            }
        }
        Annotations { marks, erased }
    }

    /// `mark` drawn again, under the next id nothing here has had.
    fn drawn_again(&self, mark: Mark) -> AnnotationAction {
        let mut id = mark.id;
        while self.erased.contains(&id) || self.marks.iter().any(|had| had.id == id) {
            // Far from it, so two marks beside each other never meet.
            id = id.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
        }
        AnnotationAction::Draw { mark: Mark { id, ..mark } }
    }
}

impl Kind {
    /// The mark's points: a stroke's, or where its words are.
    #[must_use]
    pub fn points(&self) -> &[Point] {
        match self {
            Kind::Ink { points } | Kind::Highlight { points } => points,
            Kind::Words { at, .. } => core::slice::from_ref(at),
        }
    }

    fn check(&self) -> Result<(), AnnotationError> {
        let (empty, long) = match self {
            Kind::Ink { points } | Kind::Highlight { points } => (points.is_empty(), points.len() > MOST_POINTS),
            Kind::Words { words, .. } => (words.trim().is_empty(), words.chars().count() > MOST_LETTERS),
        };
        if empty {
            return Err(AnnotationError::Empty);
        }
        if long {
            return Err(AnnotationError::TooLong);
        }
        let placed = self.points().iter().all(|point| point.across.is_finite() && point.down.is_finite());
        if placed { Ok(()) } else { Err(AnnotationError::NotAPlace) }
    }
}

#[cfg(test)]
mod tests;
