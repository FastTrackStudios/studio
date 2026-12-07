//! What a surface can read: Studio's state at this moment, each value by
//! its path. The host fills a [`Readings`] each frame (the window from its
//! engine, a phone from what the session sends it); every path a surface
//! may name is in [`PATHS`], with its type, so a surface naming one that
//! isn't is told so when it's read ([`unknown_paths`]).

use std::collections::BTreeMap;

use crate::{
    document::{Kind, Surface},
    template::{Condition, Template},
};

/// One value.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    Bool(bool),
    Number(f64),
    Text(String),
    /// CSS (`#ff8800`).
    Colour(String),
    /// Records: the set's songs, the rig's groups, the desk's columns.
    /// Shared, so readings are cheap to copy each frame.
    List(Shared),
}

/// One record of a list: its fields by name.
pub type Record = BTreeMap<String, Reading>;

/// A list's records, shared: copied by a count, and equal at a glance
/// when it's the same list (a host that keeps a list unchanged between
/// frames hands the same one).
#[derive(Debug, Clone)]
pub struct Shared(pub std::sync::Arc<[Record]>);

impl PartialEq for Shared {
    fn eq(&self, other: &Shared) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl std::ops::Deref for Shared {
    type Target = [Record];
    fn deref(&self) -> &[Record] {
        &self.0
    }
}

impl From<Vec<Record>> for Shared {
    fn from(records: Vec<Record>) -> Shared {
        Shared(records.into())
    }
}

impl Reading {
    /// A list of `records`.
    pub fn list(records: Vec<Record>) -> Reading {
        Reading::List(Shared::from(records))
    }

    /// As text.
    pub fn text(&self) -> String {
        match self {
            Reading::Bool(on) => if *on { "on" } else { "off" }.to_owned(),
            Reading::Number(n) => crate::template::Format::Plain.write(&Reading::Number(*n)),
            Reading::Text(text) | Reading::Colour(text) => text.clone(),
            Reading::List(records) => records.len().to_string(),
        }
    }

    /// As a number, when it is one (a bool is 0 or 1).
    pub fn number(&self) -> Option<f64> {
        match self {
            Reading::Number(n) => Some(*n),
            Reading::Bool(on) => Some(f64::from(u8::from(*on))),
            Reading::Text(text) => text.trim().parse().ok(),
            Reading::Colour(_) | Reading::List(_) => None,
        }
    }

    /// Whether it counts as true: on, not zero, not empty.
    pub fn truthy(&self) -> bool {
        match self {
            Reading::Bool(on) => *on,
            Reading::Number(n) => *n != 0.0,
            Reading::Text(text) | Reading::Colour(text) => !text.is_empty(),
            Reading::List(records) => !records.is_empty(),
        }
    }
}

/// Every value read now, by path.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Readings(BTreeMap<String, Reading>);

impl Readings {
    pub fn get(&self, path: &str) -> Option<&Reading> {
        self.0.get(path)
    }

    pub fn set(&mut self, path: impl Into<String>, reading: Reading) {
        self.0.insert(path.into(), reading);
    }

    pub fn number(&self, path: &str) -> Option<f64> {
        self.get(path).and_then(Reading::number)
    }

    pub fn list(&self, path: &str) -> &[Record] {
        match self.get(path) {
            Some(Reading::List(records)) => records,
            _ => &[],
        }
    }

    /// The list at `path`, shared (empty when there's none).
    pub fn shared_list(&self, path: &str) -> Shared {
        match self.get(path) {
            Some(Reading::List(records)) => records.clone(),
            _ => Shared::from(Vec::new()),
        }
    }

    /// These readings with `others` over them (a pane's variables over Studio's).
    #[must_use]
    pub fn with(&self, others: &Readings) -> Readings {
        let mut all = self.clone();
        all.0.extend(others.0.iter().map(|(path, reading)| (path.clone(), reading.clone())));
        all
    }
}

/// A reading's type, as [`PATHS`] lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Bool,
    Number,
    Text,
    Colour,
    List,
}

/// Every path a surface may read, its type, and what it is. A list's
/// records' fields are listed after it (`setlist.songs` then its `title`…).
pub const PATHS: &[(&str, Type, &str)] = &[
    ("transport.playing", Type::Bool, "playing"),
    ("transport.recording", Type::Bool, "recording"),
    ("transport.looping", Type::Bool, "the loop is on"),
    ("transport.position", Type::Number, "where the playhead is, seconds"),
    ("transport.bar", Type::Number, "the bar, from 1"),
    ("transport.beat", Type::Number, "the beat in the bar, from 1"),
    ("transport.beat_fraction", Type::Number, "how far through the beat, 0 to 1"),
    ("transport.beats_in_bar", Type::Number, "the meter's beats in a bar"),
    ("transport.signature", Type::Text, "the meter, as 4/4"),
    ("transport.tempo", Type::Number, "the tempo, beats a minute"),
    ("clock.time", Type::Text, "the time of day, as 21:40"),
    ("song.title", Type::Text, "the song playing"),
    ("song.next_title", Type::Text, "the song after it in the set"),
    ("song.progress", Type::Number, "how far through the song, 0 to 1"),
    ("song.remaining", Type::Number, "seconds left in the song"),
    ("song.length", Type::Number, "the song's length, seconds"),
    ("song.start", Type::Number, "where the song starts on the timeline, seconds"),
    ("song.number", Type::Number, "the song's place in the set, from 1"),
    ("section.name", Type::Text, "the section playing"),
    ("section.next_name", Type::Text, "the section after it"),
    ("section.progress", Type::Number, "how far through the section, 0 to 1"),
    ("section.remaining", Type::Number, "seconds left in the section"),
    ("setlist.count", Type::Number, "songs in the set"),
    (
        "setlist.remaining",
        Type::Number,
        "seconds left in the set, this song's rest and those after",
    ),
    ("setlist.songs", Type::List, "the set's songs: title, colour, current, entry"),
    ("level.master", Type::Number, "the master's output level, 0 to 1"),
    ("lighting.cue", Type::Text, "the cue played by hand, else what the desk has live"),
    ("lighting.hand", Type::Bool, "something is held by hand"),
    ("lighting.level", Type::Number, "the rig's level now, 0 to 1"),
    ("lighting.colour", Type::Colour, "the rig's colour now, its brightest fixtures'"),
    ("lighting.groups", Type::List, "the rig's groups: name, colour, level"),
    (
        "lighting.columns",
        Type::List,
        "the desk's columns: column, name, family, live, whose",
    ),
    (
        "lighting.entries",
        Type::List,
        "every desk entry: column, entry, name, plays, family, live, held, flash",
    ),
];

/// Whether `path` is one [`PATHS`] lists, or a variable (`var.<name>`)
/// the surface keeps, or a record's field (`each.<field>`).
pub fn known(path: &str, surface: &Surface) -> bool {
    if let Some(name) = path.strip_prefix("var.") {
        return surface.variables.iter().any(|variable| variable.name == name);
    }
    path.starts_with("each.") || path == "value" || PATHS.iter().any(|(known, ..)| *known == path)
}

/// Every path `surface` reads that isn't known, with the element reading it.
pub fn unknown_paths(surface: &Surface) -> Vec<(String, String)> {
    let mut unknown = Vec::new();
    for element in &surface.elements {
        let mut texts: Vec<&str> = Vec::new();
        let mut conditions: Vec<&str> = element.visible.iter().map(String::as_str).collect();
        match &element.kind {
            Kind::Button {
                label,
                press,
                release,
                lit,
            } => {
                texts.push(label);
                texts.extend(press.iter().chain(release).map(String::as_str));
                conditions.extend(lit.iter().map(String::as_str));
            }
            Kind::Label { text } => texts.push(text),
            Kind::Fader {
                label, value, moves, each, ..
            } => {
                texts.extend([label.as_str(), moves.as_str()]);
                conditions.extend([value.as_str()].into_iter().chain(each.as_deref()));
            }
            Kind::Meter { label, value } => {
                texts.push(label);
                conditions.push(value);
            }
            _ => {}
        }
        let style = &element.style;
        texts.extend(
            [&style.background, &style.ink, &style.accent]
                .into_iter()
                .flatten()
                .map(String::as_str),
        );
        let paths = texts
            .iter()
            .filter_map(|text| Template::parse(text).ok())
            .flat_map(|template| template.paths().map(str::to_owned).collect::<Vec<_>>())
            .chain(
                conditions
                    .iter()
                    .filter_map(|text| Condition::parse(text).ok())
                    .map(|condition| condition.path().to_owned()),
            );
        for path in paths {
            if !known(&path, surface) {
                unknown.push((element.id.clone(), path));
            }
        }
    }
    unknown
}
