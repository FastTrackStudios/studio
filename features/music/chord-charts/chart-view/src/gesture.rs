//! What the chart view does, as pure functions: how its bars fall into
//! rows at a width, where it scrolls to follow the playhead, where a click
//! on a bar goes, and what typing on it makes.

use chart::{ChartAction, ChartPage, PageBar, SlotKind};

/// Every gesture the chart view has, and its binding: the page of clips
/// lists them, so one with no clip is a gap anyone can see.
pub const GESTURES: &[(&str, &str)] = &[
    ("go to a bar", "press a beat: it's picked, and the song goes to its bar"),
    ("type a chord", "a chord's letter with a beat picked (or the Chord tool), then Enter"),
    ("a rest on a beat", "r or Delete with a beat picked (or the Rest tool)"),
    ("a push", "' with a beat picked (or the Push tool)"),
    ("add a bar", "+ with a beat picked (or the + Bar tool)"),
    ("remove a bar", "- with a beat picked (or the − Bar tool)"),
    ("rename a section", "double-press its heading, type, Enter"),
    ("move a section", "drag its heading onto another's"),
    ("a key change", "the Key tool with a beat picked, type, Enter"),
    ("words", "double-press a bar's words (or the Words tool), type, Enter"),
];

/// Bars a row at `width` pixels: two on a phone, four on a tablet in
/// portrait and up, eight on a wide screen.
pub fn bars_a_row(width: f32) -> usize {
    if width >= 1400.0 {
        8
    } else if width >= 600.0 {
        4
    } else {
        2
    }
}

/// Pixels: a section's heading, a row of bars, its words under it.
pub const HEADING_H: f32 = 30.0;
pub const ROW_H: f32 = 58.0;
pub const WORDS_H: f32 = 20.0;
/// The page's own header (title, key, tempo) above the first section.
pub const HEADER_H: f32 = 52.0;

/// One row of the page: the section it's in (from 1) and its bars' numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub section: u32,
    pub bars: Vec<u32>,
    /// Whether any of its bars has words.
    pub words: bool,
    /// Down the page, pixels, from the top of the first section.
    pub top: f32,
}

/// The page's rows at `per_row` bars a row: each section starts a row.
pub fn rows(page: &ChartPage, per_row: usize) -> Vec<Row> {
    let mut out = Vec::new();
    let mut top = 0.0;
    for (s, section) in page.sections.iter().enumerate() {
        top += HEADING_H;
        for chunk in section.bars.chunks(per_row.max(1)) {
            let words = chunk.iter().any(|bar| bar.lyric.is_some());
            out.push(Row { section: s as u32 + 1, bars: chunk.iter().map(|bar| bar.number).collect(), words, top });
            top += ROW_H + if words { WORDS_H } else { 0.0 };
        }
    }
    out
}

/// Where the page scrolls to with bar `playing` playing: its row a third
/// of the way down a view `height` pixels tall (the next lines in sight),
/// never above the top. None when nothing plays.
pub fn follow(rows: &[Row], playing: Option<u32>, height: f32) -> Option<f32> {
    let playing = playing?;
    let row = rows.iter().find(|row| row.bars.contains(&playing))?;
    Some((HEADER_H + row.top - HEADING_H - height / 3.0).max(0.0).round())
}

/// Where a click on bar `bar` goes: its pass at or after the playhead
/// `now` (a repeat's bar played again is the one ahead), else its first.
pub fn seek(bar: &PageBar, now: f64) -> Option<f64> {
    bar.plays.iter().map(|(start, _)| *start).find(|start| *start >= now - 1e-6).or_else(|| bar.plays.first().map(|(start, _)| *start))
}

/// The beat a slot is written on (from 1), in its bar.
pub fn beat_of(bar: &PageBar, at: u32) -> u32 {
    at / bar.beat_ticks().max(1) + 1
}

/// What's being typed, and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typing {
    Chord { bar: u32, beat: u32 },
    Section { section: u32 },
    Key { bar: u32 },
    Words { bar: u32 },
}

/// What a key does to what's typed so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// Still typing: this much.
    Still(String),
    /// Enter: the edit it makes (none for nothing typed, except words,
    /// where nothing clears them).
    Done(Option<ChartAction>),
    /// Escape.
    Cancelled,
}

/// `key` (its name: `a`, `Enter`, `Backspace`) typed into `typed`.
pub fn typed(what: &Typing, typed: &str, key: &str) -> Typed {
    match key {
        "Escape" => Typed::Cancelled,
        "Enter" => {
            let text = typed.trim().to_owned();
            if text.is_empty() && !matches!(what, Typing::Words { .. }) {
                return Typed::Done(None);
            }
            Typed::Done(Some(match what.clone() {
                Typing::Chord { bar, beat } => ChartAction::SetChord { bar, beat, chord: text },
                Typing::Section { section } => ChartAction::NameSection { section, name: text },
                Typing::Key { bar } => ChartAction::SetKey { bar, key: text },
                Typing::Words { bar } => ChartAction::SetLyric { bar, words: text },
            }))
        }
        "Backspace" => {
            let mut text = typed.to_owned();
            text.pop();
            Typed::Still(text)
        }
        key if key.chars().count() == 1 => Typed::Still(format!("{typed}{key}")),
        // Arrows, Tab, Shift: what's typed stays.
        _ => Typed::Still(typed.to_owned()),
    }
}

/// What a key does with beat `beat` of bar `bar` picked (and nothing
/// being typed): a chord's first letter starts typing one, `r` rests
/// there, `'` pushes the chord there (or takes the push off), Delete
/// rests, `+` adds a bar after it, `-` takes the bar out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnBeat {
    Type(Typing, String),
    Do(ChartAction),
    Nothing,
}

pub fn on_beat(bar: &PageBar, beat: u32, key: &str) -> OnBeat {
    let number = bar.number;
    match key {
        "r" | "Delete" | "Backspace" => OnBeat::Do(ChartAction::SetRest { bar: number, beat }),
        "'" => {
            let at = (beat - 1) * bar.beat_ticks();
            let pushed = bar.slots.iter().any(|slot| slot.at == at && matches!(slot.kind, SlotKind::Chord { pushed: true, .. }));
            OnBeat::Do(ChartAction::SetPush { bar: number, beat, pushed: !pushed })
        }
        "+" => OnBeat::Do(ChartAction::AddBar { after: number }),
        "-" => OnBeat::Do(ChartAction::RemoveBar { bar: number }),
        key if key.len() == 1 && key.chars().all(|c| matches!(c, 'A'..='G' | 'a'..='g' | '1'..='7')) => {
            OnBeat::Type(Typing::Chord { bar: number, beat }, key.to_uppercase())
        }
        _ => OnBeat::Nothing,
    }
}

/// A section's heading dragged onto another's: the section moved there.
pub fn drop_section(from: u32, onto: u32) -> Option<ChartAction> {
    (from != onto).then_some(ChartAction::MoveSection { section: from, to: onto })
}

#[cfg(test)]
mod tests;
