//! The chart as typed data (the owner, 2026-12-18): what a Master Rhythm
//! Chart says, each fact a field of its own, so two people editing one
//! chord (one its push, the other its accent) both land.
//!
//! - **Sections are the song's regions.** A [`Section`] names its region by
//!   id ([`Section::region`]); its name and where it plays are the region's,
//!   never copied here, so the two can't drift apart. Its bars follow the
//!   song's tempo map and meters.
//! - **Ids are stable.** Every section, bar and chord has an id of its own
//!   that an edit names it by; a bar added before it doesn't change it.
//! - **Nothing is lost.** What isn't typed yet (a cue, a dynamic, a melody,
//!   a lyric lane) is kept as the Keyflow text it was written as, on its
//!   bar or section ([`Bar::before`], [`Event::Raw`], [`Section::after`]).
//! - `.kf` text is an entry method, read into this and written from it by
//!   `chart-document-text`; in a `.session` this is its `chart` section.
//!
//! [`ChartDocument::apply`] is the rule for every [`ChartDocumentAction`].
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use marker::MarkId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// A section's id, the chart's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct SectionId(pub u64);

/// A bar's id: stable while bars are added and taken out around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct BarId(pub u64);

/// A chord's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ChordId(pub u64);

/// The chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChartDocument {
    pub header: Header,
    /// In the order the song plays them.
    #[serde(default)]
    pub sections: Vec<Section>,
}

/// What the chart says before its first section.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Header {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// Who transcribed it (`Transcribed By …`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcriber: Option<String>,
    /// The opening key as written (`G`, `Bb`, `F#m`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Beats a minute at the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f64>,
    /// The opening meter.
    #[serde(default = "common_time")]
    pub meter: (u8, u8),
    /// Bars counted in before bar 1.
    #[serde(default)]
    pub count_in: u32,
    /// The chart-wide settings, as written (`repeat_chord_symbols` =
    /// `clusters`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<(String, String)>,
}

fn common_time() -> (u8, u8) {
    (4, 4)
}

/// A section: a region of the song, and the bars the chart writes in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub id: SectionId,
    /// The song's region it is: its name and its span are the region's.
    pub region: MarkId,
    /// A note under its name (`keys only`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A key change at its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default)]
    pub bars: Vec<Bar>,
    /// Keyflow text after its bars that isn't typed yet (a lyric lane).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

/// A bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bar {
    pub id: BarId,
    /// What it writes, in order.
    #[serde(default)]
    pub events: Vec<Event>,
    /// A meter for this bar alone (`!T3/4`) or from here on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meter: Option<Meter>,
    /// Lines written before it that aren't typed yet: a dynamic, a cue, a
    /// hairpin (`dyn mf`, `@keys "Pad"`), as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
}

/// A meter change on a bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Meter {
    pub numerator: u8,
    pub denominator: u8,
    /// This bar only (`!T`), else from here on (`T`).
    #[serde(default)]
    pub once: bool,
}

/// One thing a bar writes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Chord(Chord),
    /// The band stops (`r2`).
    Rest {
        length: Length,
    },
    /// Keyflow text not typed yet (a melody `<< … >>`, `%`), as written.
    Raw {
        text: String,
    },
}

/// How long something lasts, as written: nothing (the rest of the bar), a
/// note value (`_2`, `_4.`, `_8t`), or beat slashes (`//`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Length(pub String);

/// A chord, each fact its own field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Chord {
    pub id: ChordId,
    /// As written (`F#m7`, `D/F#`, `4`, `IV`).
    pub symbol: String,
    #[serde(default)]
    pub length: Length,
    /// Played early (a push) or late (a pull).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Push>,
    #[serde(default, skip_serializing_if = "Marks::is_none")]
    pub marks: Marks,
    /// A text cue written with it (`"Band in"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
}

/// A push (early) or a pull (late), and by how much as written: `'` an
/// eighth, `''` a sixteenth, `t` a triplet eighth, `_4` a quarter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Push {
    pub early: bool,
    pub amount: String,
}

impl Push {
    /// An eighth early: the push a palette's Push makes.
    #[must_use]
    pub fn eighth() -> Push {
        Push {
            early: true,
            amount: String::from("'"),
        }
    }
}

/// How a chord is played.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Marks {
    #[serde(default)]
    pub accent: bool,
    #[serde(default)]
    pub staccato: bool,
    #[serde(default)]
    pub marcato: bool,
    #[serde(default)]
    pub fermata: bool,
}

impl Marks {
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Marks::default()
    }
}

/// Everything anyone can do to the chart, each naming what it changes by
/// id. As JSON `{"action": "set_push", "chord": 7, "push": {"early": true, "amount": "'"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChartDocumentAction {
    SetHeader {
        header: Header,
    },
    /// A section added after `after` (none: first).
    AddSection {
        after: Option<SectionId>,
        section: Section,
    },
    RemoveSection {
        section: SectionId,
    },
    SetSectionNote {
        section: SectionId,
        note: Option<String>,
    },
    SetSectionKey {
        section: SectionId,
        key: Option<String>,
    },
    /// A bar added in `section` after `after` (none: its first).
    AddBar {
        section: SectionId,
        after: Option<BarId>,
        bar: Bar,
    },
    RemoveBar {
        bar: BarId,
    },
    SetBarMeter {
        bar: BarId,
        meter: Option<Meter>,
    },
    SetBarBefore {
        bar: BarId,
        before: Vec<String>,
    },
    /// The bar's events, all of them (what a bar typed as text becomes).
    SetBarEvents {
        bar: BarId,
        events: Vec<Event>,
    },
    /// A chord added in `bar` after `after` (none: its first).
    AddChord {
        bar: BarId,
        after: Option<ChordId>,
        chord: Chord,
    },
    RemoveChord {
        chord: ChordId,
    },
    SetChordSymbol {
        chord: ChordId,
        symbol: String,
    },
    SetChordLength {
        chord: ChordId,
        length: Length,
    },
    SetPush {
        chord: ChordId,
        push: Option<Push>,
    },
    SetMarks {
        chord: ChordId,
        marks: Marks,
    },
    SetCue {
        chord: ChordId,
        cue: Option<String>,
    },
}

/// Why an action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ChartDocumentError {
    #[error("there is no section {section:?}")]
    NoSuchSection { section: SectionId },
    #[error("there is no bar {bar:?}")]
    NoSuchBar { bar: BarId },
    #[error("there is no chord {chord:?}")]
    NoSuchChord { chord: ChordId },
    #[error("section {section:?} is there already")]
    SectionExists { section: SectionId },
    #[error("bar {bar:?} is there already")]
    BarExists { bar: BarId },
    #[error("chord {chord:?} is there already")]
    ChordExists { chord: ChordId },
    #[error("a chord needs a symbol")]
    NoSymbol,
    #[error("a section needs at least one bar: take the section out instead")]
    LastBar { bar: BarId },
}

impl ChartDocument {
    /// The section `id`.
    #[must_use]
    pub fn section(&self, id: SectionId) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    /// Every bar, in order, with its section.
    pub fn bars(&self) -> impl Iterator<Item = (&Section, &Bar)> {
        self.sections
            .iter()
            .flat_map(|section| section.bars.iter().map(move |bar| (section, bar)))
    }

    /// Every chord, in order, with its bar.
    pub fn chords(&self) -> impl Iterator<Item = (&Bar, &Chord)> {
        self.bars().flat_map(|(_, bar)| {
            bar.events.iter().filter_map(move |event| match event {
                Event::Chord(chord) => Some((bar, chord)),
                Event::Rest { .. } | Event::Raw { .. } => None,
            })
        })
    }

    /// The largest id anything in the chart has: new ones are made past it.
    #[must_use]
    pub fn largest_id(&self) -> u64 {
        let sections = self.sections.iter().map(|section| section.id.0);
        let bars = self.bars().map(|(_, bar)| bar.id.0);
        let chords = self.chords().map(|(_, chord)| chord.id.0);
        sections.chain(bars).chain(chords).max().unwrap_or(0)
    }

    fn bar_mut(&mut self, id: BarId) -> Result<&mut Bar, ChartDocumentError> {
        self.sections
            .iter_mut()
            .flat_map(|section| section.bars.iter_mut())
            .find(|bar| bar.id == id)
            .ok_or(ChartDocumentError::NoSuchBar { bar: id })
    }

    fn section_mut(&mut self, id: SectionId) -> Result<&mut Section, ChartDocumentError> {
        self.sections
            .iter_mut()
            .find(|section| section.id == id)
            .ok_or(ChartDocumentError::NoSuchSection { section: id })
    }

    fn chord_mut(&mut self, id: ChordId) -> Result<&mut Chord, ChartDocumentError> {
        self.sections
            .iter_mut()
            .flat_map(|section| section.bars.iter_mut())
            .flat_map(|bar| bar.events.iter_mut())
            .find_map(|event| match event {
                Event::Chord(chord) if chord.id == id => Some(chord),
                Event::Chord(_) | Event::Rest { .. } | Event::Raw { .. } => None,
            })
            .ok_or(ChartDocumentError::NoSuchChord { chord: id })
    }

    fn has_bar(&self, id: BarId) -> bool {
        self.bars().any(|(_, bar)| bar.id == id)
    }

    fn has_chord(&self, id: ChordId) -> bool {
        self.chords().any(|(_, chord)| chord.id == id)
    }

    /// The chart after `action`, or why it's refused (the chart unchanged).
    ///
    /// # Errors
    ///
    /// [`ChartDocumentError`]: what it names isn't there, what it adds is
    /// there already, or it would leave a chord with no symbol or a section
    /// with no bar.
    pub fn apply(&self, action: &ChartDocumentAction) -> Result<ChartDocument, ChartDocumentError> {
        let mut out = self.clone();
        match action {
            ChartDocumentAction::SetHeader { header } => out.header = header.clone(),
            ChartDocumentAction::AddSection { after, section } => {
                if self.section(section.id).is_some() {
                    return Err(ChartDocumentError::SectionExists { section: section.id });
                }
                let at = match after {
                    None => 0,
                    Some(after) => {
                        self.sections
                            .iter()
                            .position(|s| s.id == *after)
                            .ok_or(ChartDocumentError::NoSuchSection { section: *after })?
                            + 1
                    }
                };
                out.sections.insert(at, section.clone());
            }
            ChartDocumentAction::RemoveSection { section } => {
                let at = self
                    .sections
                    .iter()
                    .position(|s| s.id == *section)
                    .ok_or(ChartDocumentError::NoSuchSection { section: *section })?;
                out.sections.remove(at);
            }
            ChartDocumentAction::SetSectionNote { section, note } => out.section_mut(*section)?.note = note.clone(),
            ChartDocumentAction::SetSectionKey { section, key } => out.section_mut(*section)?.key = key.clone(),
            ChartDocumentAction::AddBar { section, after, bar } => {
                if self.has_bar(bar.id) {
                    return Err(ChartDocumentError::BarExists { bar: bar.id });
                }
                let target = out.section_mut(*section)?;
                let at = match after {
                    None => 0,
                    Some(after) => {
                        target
                            .bars
                            .iter()
                            .position(|b| b.id == *after)
                            .ok_or(ChartDocumentError::NoSuchBar { bar: *after })?
                            + 1
                    }
                };
                target.bars.insert(at, bar.clone());
            }
            ChartDocumentAction::RemoveBar { bar } => {
                let section = out
                    .sections
                    .iter_mut()
                    .find(|s| s.bars.iter().any(|b| b.id == *bar))
                    .ok_or(ChartDocumentError::NoSuchBar { bar: *bar })?;
                if section.bars.len() == 1 {
                    return Err(ChartDocumentError::LastBar { bar: *bar });
                }
                section.bars.retain(|b| b.id != *bar);
            }
            ChartDocumentAction::SetBarMeter { bar, meter } => out.bar_mut(*bar)?.meter = *meter,
            ChartDocumentAction::SetBarBefore { bar, before } => out.bar_mut(*bar)?.before = before.clone(),
            ChartDocumentAction::SetBarEvents { bar, events } => {
                for event in events {
                    if let Event::Chord(chord) = event {
                        if chord.symbol.trim().is_empty() {
                            return Err(ChartDocumentError::NoSymbol);
                        }
                        let elsewhere = self.chords().any(|(owner, had)| had.id == chord.id && owner.id != *bar);
                        if elsewhere {
                            return Err(ChartDocumentError::ChordExists { chord: chord.id });
                        }
                    }
                }
                out.bar_mut(*bar)?.events = events.clone();
            }
            ChartDocumentAction::AddChord { bar, after, chord } => {
                if chord.symbol.trim().is_empty() {
                    return Err(ChartDocumentError::NoSymbol);
                }
                if self.has_chord(chord.id) {
                    return Err(ChartDocumentError::ChordExists { chord: chord.id });
                }
                let target = out.bar_mut(*bar)?;
                let at = match after {
                    None => 0,
                    Some(after) => {
                        target
                            .events
                            .iter()
                            .position(|event| matches!(event, Event::Chord(c) if c.id == *after))
                            .ok_or(ChartDocumentError::NoSuchChord { chord: *after })?
                            + 1
                    }
                };
                target.events.insert(at, Event::Chord(chord.clone()));
            }
            ChartDocumentAction::RemoveChord { chord } => {
                if !self.has_chord(*chord) {
                    return Err(ChartDocumentError::NoSuchChord { chord: *chord });
                }
                for bar in out.sections.iter_mut().flat_map(|s| s.bars.iter_mut()) {
                    bar.events.retain(|event| !matches!(event, Event::Chord(c) if c.id == *chord));
                }
            }
            ChartDocumentAction::SetChordSymbol { chord, symbol } => {
                if symbol.trim().is_empty() {
                    return Err(ChartDocumentError::NoSymbol);
                }
                out.chord_mut(*chord)?.symbol = symbol.clone();
            }
            ChartDocumentAction::SetChordLength { chord, length } => out.chord_mut(*chord)?.length = length.clone(),
            ChartDocumentAction::SetPush { chord, push } => out.chord_mut(*chord)?.push = push.clone(),
            ChartDocumentAction::SetMarks { chord, marks } => out.chord_mut(*chord)?.marks = *marks,
            ChartDocumentAction::SetCue { chord, cue } => out.chord_mut(*chord)?.cue = cue.clone(),
        }
        Ok(out)
    }
}
