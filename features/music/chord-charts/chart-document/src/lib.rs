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

/// A shared content's id: the bars linked sections are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ContentId(pub u64);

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
    /// The bars linked sections share, like a pooled item's source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contents: Vec<Content>,
}

/// Bars several sections are (a chorus and its repeats): editing them
/// edits every one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Content {
    pub id: ContentId,
    pub bars: Vec<Bar>,
}

/// A section linked to a content, and where this occurrence differs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    pub content: ContentId,
    /// Bars of its own over the content's (a different bar, an extra hit,
    /// a push only this time, its own words).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<Override>,
}

/// This occurrence's own bar in place of the content's bar `bar` (from 0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Override {
    pub bar: usize,
    pub with: Bar,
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
    /// The content it's linked to, and its overrides. None: its bars are
    /// its own (and `bars` holds them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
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
    /// The section moved to before `before` (none: to the end): the song's
    /// order, as its regions are reordered.
    MoveSection {
        section: SectionId,
        before: Option<SectionId>,
    },
    /// `section` linked to `to`'s bars: one content from now on (`content`
    /// names it when `to` isn't linked yet). `section`'s own bars go.
    LinkSection {
        section: SectionId,
        to: SectionId,
        content: ContentId,
    },
    /// A linked section made a copy of its own: the content's bars with its
    /// overrides, ids numbered from `first_id`.
    Unlink {
        section: SectionId,
        first_id: u64,
    },
    /// A linked section's own bar `bar` (from 0) in place of the content's;
    /// none: the content's again. Not the content's first section: that
    /// one *is* the content.
    SetOverride {
        section: SectionId,
        bar: usize,
        with: Option<Bar>,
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
    #[error("section {section:?} isn't linked")]
    NotLinked { section: SectionId },
    #[error("a section can't be linked to itself")]
    LinkedToItself { section: SectionId },
    #[error("content {content:?} is there already")]
    ContentExists { content: ContentId },
    #[error("section {section:?} is its content: edit its bars instead")]
    TheContent { section: SectionId },
    #[error("the content has no bar {bar}")]
    NoSuchContentBar { bar: usize },
}

impl ChartDocument {
    /// The section `id`.
    #[must_use]
    pub fn section(&self, id: SectionId) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    /// The content `id`.
    #[must_use]
    pub fn content(&self, id: ContentId) -> Option<&Content> {
        self.contents.iter().find(|content| content.id == id)
    }

    /// The first section linked to `content`: the one that *is* it.
    #[must_use]
    pub fn home_of(&self, content: ContentId) -> Option<SectionId> {
        self.sections
            .iter()
            .find(|s| s.link.as_ref().is_some_and(|link| link.content == content))
            .map(|s| s.id)
    }

    /// The bars `section` plays: its own, or its content's with its
    /// overrides in place.
    #[must_use]
    pub fn bars_of(&self, section: &Section) -> Vec<Bar> {
        match &section.link {
            None => section.bars.clone(),
            Some(link) => {
                let mut bars = self.content(link.content).map(|content| content.bars.clone()).unwrap_or_default();
                for over in &link.overrides {
                    if let Some(slot) = bars.get_mut(over.bar) {
                        *slot = over.with.clone();
                    }
                }
                bars
            }
        }
    }

    /// Every bar the chart holds (sections' own, contents', overrides'),
    /// each once, with the section it shows in (a content's: its first).
    pub fn bars(&self) -> impl Iterator<Item = (&Section, &Bar)> {
        let own = self
            .sections
            .iter()
            .flat_map(|section| section.bars.iter().map(move |bar| (section, bar)));
        let shared = self.contents.iter().filter_map(move |content| {
            let home = self.home_of(content.id).and_then(|id| self.section(id))?;
            Some(content.bars.iter().map(move |bar| (home, bar)))
        });
        let overridden = self.sections.iter().flat_map(|section| {
            section
                .link
                .iter()
                .flat_map(move |link| link.overrides.iter().map(move |over| (section, &over.with)))
        });
        own.chain(shared.flatten()).chain(overridden)
    }

    /// Every chord the chart holds, with its bar.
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
        let sections = self
            .sections
            .iter()
            .map(|section| section.id.0)
            .chain(self.contents.iter().map(|content| content.id.0));
        let bars = self.bars().map(|(_, bar)| bar.id.0);
        let chords = self.chords().map(|(_, chord)| chord.id.0);
        sections.chain(bars).chain(chords).max().unwrap_or(0)
    }

    /// Every bar the chart holds, to change one.
    fn all_bars_mut(&mut self) -> impl Iterator<Item = &mut Bar> {
        let own = self.sections.iter_mut().flat_map(|section| {
            let overrides = section
                .link
                .iter_mut()
                .flat_map(|link| link.overrides.iter_mut().map(|over| &mut over.with));
            section.bars.iter_mut().chain(overrides)
        });
        own.chain(self.contents.iter_mut().flat_map(|content| content.bars.iter_mut()))
    }

    fn bar_mut(&mut self, id: BarId) -> Result<&mut Bar, ChartDocumentError> {
        self.all_bars_mut()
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
        self.all_bars_mut()
            .flat_map(|bar| bar.events.iter_mut())
            .find_map(|event| match event {
                Event::Chord(chord) if chord.id == id => Some(chord),
                Event::Chord(_) | Event::Rest { .. } | Event::Raw { .. } => None,
            })
            .ok_or(ChartDocumentError::NoSuchChord { chord: id })
    }

    /// The bars a section's bar edits change: its own, or its content's.
    fn section_bars_mut(&mut self, id: SectionId) -> Result<&mut Vec<Bar>, ChartDocumentError> {
        let link = self
            .section(id)
            .ok_or(ChartDocumentError::NoSuchSection { section: id })?
            .link
            .clone();
        match link {
            None => Ok(&mut self.section_mut(id)?.bars),
            Some(link) => self
                .contents
                .iter_mut()
                .find(|content| content.id == link.content)
                .map(|content| &mut content.bars)
                .ok_or(ChartDocumentError::NoSuchSection { section: id }),
        }
    }

    /// Every override of a section linked to `content` renumbered by `to`
    /// (None: dropped).
    fn shift_overrides(&mut self, content: ContentId, to: impl Fn(usize) -> Option<usize>) {
        for link in self
            .sections
            .iter_mut()
            .filter_map(|s| s.link.as_mut())
            .filter(|link| link.content == content)
        {
            link.overrides = core::mem::take(&mut link.overrides)
                .into_iter()
                .filter_map(|mut over| {
                    over.bar = to(over.bar)?;
                    Some(over)
                })
                .collect();
        }
    }

    /// A content no section links to any more is gone.
    fn drop_unlinked(&mut self) {
        let linked: Vec<ContentId> = self
            .sections
            .iter()
            .filter_map(|s| s.link.as_ref().map(|link| link.content))
            .collect();
        self.contents.retain(|content| linked.contains(&content.id));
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
                out.drop_unlinked();
            }
            ChartDocumentAction::SetSectionNote { section, note } => out.section_mut(*section)?.note = note.clone(),
            ChartDocumentAction::SetSectionKey { section, key } => out.section_mut(*section)?.key = key.clone(),
            ChartDocumentAction::AddBar { section, after, bar } => {
                if self.has_bar(bar.id) {
                    return Err(ChartDocumentError::BarExists { bar: bar.id });
                }
                let target = out.section_bars_mut(*section)?;
                let at = match after {
                    None => 0,
                    Some(after) => {
                        target
                            .iter()
                            .position(|b| b.id == *after)
                            .ok_or(ChartDocumentError::NoSuchBar { bar: *after })?
                            + 1
                    }
                };
                target.insert(at, bar.clone());
                // Each linked section's own bars keep to the bars they replace.
                if let Some(content) = out.section(*section).and_then(|s| s.link.as_ref()).map(|link| link.content) {
                    out.shift_overrides(content, |over| Some(if over >= at { over + 1 } else { over }));
                }
            }
            ChartDocumentAction::RemoveBar { bar } => {
                // A content's bar: where it was, so the overrides keep to theirs.
                let in_content = out
                    .contents
                    .iter()
                    .find_map(|c| c.bars.iter().position(|b| b.id == *bar).map(|at| (c.id, at)));
                let holder = out
                    .sections
                    .iter_mut()
                    .map(|s| &mut s.bars)
                    .chain(out.contents.iter_mut().map(|c| &mut c.bars))
                    .find(|bars| bars.iter().any(|b| b.id == *bar))
                    .ok_or(ChartDocumentError::NoSuchBar { bar: *bar })?;
                if holder.len() == 1 {
                    return Err(ChartDocumentError::LastBar { bar: *bar });
                }
                holder.retain(|b| b.id != *bar);
                // Its overrides go with it; the later ones keep to their bars.
                if let Some((content, at)) = in_content {
                    out.shift_overrides(content, |over| match over.cmp(&at) {
                        core::cmp::Ordering::Less => Some(over),
                        core::cmp::Ordering::Equal => None,
                        core::cmp::Ordering::Greater => Some(over - 1),
                    });
                }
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
            ChartDocumentAction::MoveSection { section, before } => {
                if *before == Some(*section) {
                    return Err(ChartDocumentError::LinkedToItself { section: *section });
                }
                let at = self
                    .sections
                    .iter()
                    .position(|s| s.id == *section)
                    .ok_or(ChartDocumentError::NoSuchSection { section: *section })?;
                if let Some(before) = before {
                    self.section(*before)
                        .ok_or(ChartDocumentError::NoSuchSection { section: *before })?;
                }
                let moved = out.sections.remove(at);
                let to = before
                    .and_then(|before| out.sections.iter().position(|s| s.id == before))
                    .unwrap_or(out.sections.len());
                out.sections.insert(to, moved);
            }
            ChartDocumentAction::LinkSection { section, to, content } => {
                if section == to {
                    return Err(ChartDocumentError::LinkedToItself { section: *section });
                }
                self.section(*section)
                    .ok_or(ChartDocumentError::NoSuchSection { section: *section })?;
                let target = self.section(*to).ok_or(ChartDocumentError::NoSuchSection { section: *to })?;
                let shared = match &target.link {
                    Some(link) => link.content,
                    None => {
                        if self.content(*content).is_some() {
                            return Err(ChartDocumentError::ContentExists { content: *content });
                        }
                        out.contents.push(Content {
                            id: *content,
                            bars: target.bars.clone(),
                        });
                        let home = out.section_mut(*to)?;
                        home.bars.clear();
                        home.link = Some(Link {
                            content: *content,
                            overrides: Vec::new(),
                        });
                        *content
                    }
                };
                let linked = out.section_mut(*section)?;
                linked.bars.clear();
                linked.link = Some(Link {
                    content: shared,
                    overrides: Vec::new(),
                });
                out.drop_unlinked();
            }
            ChartDocumentAction::Unlink { section, first_id } => {
                let found = self
                    .section(*section)
                    .ok_or(ChartDocumentError::NoSuchSection { section: *section })?;
                if found.link.is_none() {
                    return Err(ChartDocumentError::NotLinked { section: *section });
                }
                let mut next = *first_id;
                let mut fresh = || {
                    next += 1;
                    next - 1
                };
                let bars: Vec<Bar> = self
                    .bars_of(found)
                    .into_iter()
                    .map(|bar| {
                        let id = BarId(fresh());
                        let events = bar
                            .events
                            .into_iter()
                            .map(|event| match event {
                                Event::Chord(chord) => Event::Chord(Chord {
                                    id: ChordId(fresh()),
                                    ..chord
                                }),
                                other => other,
                            })
                            .collect();
                        Bar { id, events, ..bar }
                    })
                    .collect();
                let own = out.section_mut(*section)?;
                own.bars = bars;
                own.link = None;
                out.drop_unlinked();
            }
            ChartDocumentAction::SetOverride { section, bar, with } => {
                let found = self
                    .section(*section)
                    .ok_or(ChartDocumentError::NoSuchSection { section: *section })?;
                let link = found.link.clone().ok_or(ChartDocumentError::NotLinked { section: *section })?;
                if self.home_of(link.content) == Some(*section) {
                    return Err(ChartDocumentError::TheContent { section: *section });
                }
                if *bar >= self.content(link.content).map_or(0, |content| content.bars.len()) {
                    return Err(ChartDocumentError::NoSuchContentBar { bar: *bar });
                }
                let overrides = &mut out.section_mut(*section)?.link.as_mut().expect("linked: read above").overrides;
                overrides.retain(|over| over.bar != *bar);
                if let Some(with) = with {
                    overrides.push(Override {
                        bar: *bar,
                        with: with.clone(),
                    });
                    overrides.sort_by_key(|over| over.bar);
                }
            }
        }
        Ok(out)
    }
}
