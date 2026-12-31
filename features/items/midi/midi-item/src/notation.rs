//! Notation a MIDI item carries beyond its sound, as REAPER's notation
//! editor keeps it (its `NOTE` and `TRAC` notation events): on a note (an
//! articulation, an ornament, a dynamic, a text, a fingering, or a tool's
//! own data), or at a place in the item, not on a note ([`super::Body::
//! Notation`]). How a note is *spelt* (C# or Db) is the note's own
//! [`super::Note::spelling`].
//!
//! Stored readably: a note's notation is the field `notation:<note id>`,
//! each event `kind name values…` with ` | ` between events, every word
//! percent-escaped (`%20` a space, `%7C` a bar, `%25` a percent, a lone
//! `%` an empty word).

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a notation event is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotationKind {
    /// `name` is which: `staccato`, `accent`, `marcato`, `tenuto`, `fermata`…
    Articulation,
    /// `name` is which: `trill`, `mordent`, `turn`…
    Ornament,
    /// `name` is the level: `pp`, `mf`, `sfz`…
    Dynamic,
    /// `name` is the text shown.
    Text,
    /// `name` is the finger: `1` to `5`, `p i m a`…
    Fingering,
    /// A tool's own data: `name` says whose and what (`keyflow.push`),
    /// `values` hold it. The contract doesn't read it.
    Custom,
}

impl NotationKind {
    const ALL: [(NotationKind, &'static str); 6] = [
        (NotationKind::Articulation, "articulation"),
        (NotationKind::Ornament, "ornament"),
        (NotationKind::Dynamic, "dynamic"),
        (NotationKind::Text, "text"),
        (NotationKind::Fingering, "fingering"),
        (NotationKind::Custom, "custom"),
    ];

    /// The word that stores it.
    pub fn word(self) -> &'static str {
        NotationKind::ALL
            .iter()
            .find(|(kind, _)| *kind == self)
            .expect("every kind is listed")
            .1
    }

    pub fn from_word(word: &str) -> Option<NotationKind> {
        NotationKind::ALL.iter().find(|(_, w)| *w == word).map(|(kind, _)| *kind)
    }
}

/// One notation event: what it is, its name, and any values after it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Notation {
    pub kind: NotationKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// The custom event of a note moved to the grid as it was recorded: how
/// many ticks after where it's written its start and end were played.
const PLAYED: &str = "session.played";

impl Notation {
    /// The event of a note played `start` ticks after it's written to start
    /// and `end` after it's written to end (less than 0: before).
    pub fn played(start: i64, end: i64) -> Notation {
        Notation::custom(PLAYED, [start.to_string(), end.to_string()])
    }

    fn is_played(&self) -> bool {
        self.kind == NotationKind::Custom && self.name == PLAYED
    }

    pub fn new(kind: NotationKind, name: impl Into<String>) -> Notation {
        Notation {
            kind,
            name: name.into(),
            values: Vec::new(),
        }
    }

    /// A tool's own event: `name` and its `values`.
    pub fn custom(name: impl Into<String>, values: impl IntoIterator<Item = impl Into<String>>) -> Notation {
        Notation {
            kind: NotationKind::Custom,
            name: name.into(),
            values: values.into_iter().map(Into::into).collect(),
        }
    }

    pub fn with_values(mut self, values: impl IntoIterator<Item = impl Into<String>>) -> Notation {
        self.values = values.into_iter().map(Into::into).collect();
        self
    }

    /// As stored: `kind name values…`, each word escaped.
    pub fn encode(&self) -> String {
        let mut words = Vec::with_capacity(self.values.len() + 2);
        words.push(self.kind.word().to_string());
        words.push(escape(&self.name));
        words.extend(self.values.iter().map(|v| escape(v)));
        words.join(" ")
    }

    /// Read back; `None` if it isn't one.
    pub fn decode(text: &str) -> Option<Notation> {
        let mut words = text.split(' ');
        let kind = NotationKind::from_word(words.next()?)?;
        let name = unescape(words.next()?)?;
        let values = words.map(unescape).collect::<Option<Vec<String>>>()?;
        Some(Notation { kind, name, values })
    }

    /// Whether the rule allows it: a name that isn't empty.
    pub fn is_valid(&self) -> bool {
        !self.name.is_empty()
    }
}

/// A note's notation events, as their field holds them.
pub fn encode_list(list: &[Notation]) -> String {
    list.iter().map(Notation::encode).collect::<Vec<_>>().join(" | ")
}

/// A note's notation events, read back; `None` if one isn't.
pub fn decode_list(text: &str) -> Option<Vec<Notation>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    text.split(" | ").map(Notation::decode).collect()
}

fn escape(word: &str) -> String {
    if word.is_empty() {
        return "%".into();
    }
    let mut out = String::with_capacity(word.len());
    for c in word.chars() {
        match c {
            '%' | ' ' | '|' | '\n' | '\r' | '\t' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn unescape(word: &str) -> Option<String> {
    if word == "%" {
        return Some(String::new());
    }
    if word.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            let hex: String = [chars.next()?, chars.next()?].iter().collect();
            out.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
        } else {
            out.push(c);
        }
    }
    Some(out)
}

impl super::MidiItem {
    /// How far from where it's written a note was played: its start and its
    /// end, in ticks, positive when played later. None unless it was moved
    /// to the grid as it was recorded.
    pub fn played(&self, note: super::NoteId) -> Option<(i64, i64)> {
        let mark = self.notation.get(&note)?.iter().find(|event| event.is_played())?;
        match &mark.values[..] {
            [start, end] => Some((start.parse().ok()?, end.parse().ok()?)),
            _ => None,
        }
    }

    /// Say when `note` was played, as [`played`](Self::played) reads it;
    /// with none, that it's where it was.
    pub fn mark_played(&mut self, note: super::NoteId, by: Option<(i64, i64)>) {
        let mut list = self.notation.remove(&note).unwrap_or_default();
        list.retain(|event| !event.is_played());
        // By nothing too: played on the grid is still played there after
        // a coarser one has moved it.
        list.extend(by.map(|(start, end)| Notation::played(start, end)));
        if !list.is_empty() {
            self.notation.insert(note, list);
        }
    }
}
