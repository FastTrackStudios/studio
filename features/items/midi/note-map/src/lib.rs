//! What notes are called: a [`NoteMap`] gives a pitch a name, a group, a
//! colour, a shape and what a drawn note starts as, in the order its rows
//! are shown. A kit, an instrument's key switches, a trigger layout and a
//! sampler's zones are all one: nothing here knows what a row is for.
//!
//! - [`NoteMaps`] and [`NoteMapAction`]: the maps a project holds, a
//!   track's or an item's, and every change to one. [`NoteMaps::resolve`]
//!   says whose is shown: the item's, else its track's, else the one the
//!   instrument offers.
//! - [`ProgramName`]: what a track's programs are called, so a patch change
//!   asked for by name reaches a plug-in or hardware that knows numbers.
//! - [`convert`]: notes written for one map, rewritten for another by what
//!   each row plays ([`Row::part`]).
//! - [`names`]: the plain text files other editors keep note names in.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod convert;
pub mod names;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// How a row's notes are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// As long as they sound.
    #[default]
    Bar,
    /// A mark where it starts: how long it's held says nothing.
    Hit,
}

/// A row only while a controller is in a range: one pitch that is several
/// rows (a pedal's openness).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct While {
    pub controller: u8,
    pub low: u8,
    pub high: u8,
    /// The row it is too before the controller is first sent.
    #[serde(default)]
    pub unsent: bool,
}

/// One named row.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Row {
    pub pitch: u8,
    /// The channel it's on; none: any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    #[serde(default, rename = "while", skip_serializing_if = "Option::is_none")]
    pub held: Option<While>,
    pub name: String,
    /// The name where there's little room.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short: String,
    /// Red, green, blue; none: the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
    /// The group it's under, folded with the others in it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    #[serde(default, skip_serializing_if = "is_bar")]
    pub shape: Shape,
    /// How long a note drawn on it is, ticks; none: the grid's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<i64>,
    /// How loud a note drawn on it is; none: the tool's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<u8>,
    /// The pitch the instrument is sent instead; none: the row's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plays: Option<u8>,
    /// What it plays, in words two maps share, so notes can go from one to
    /// the other.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub part: String,
}

fn is_bar(shape: &Shape) -> bool {
    *shape == Shape::Bar
}

/// Which row of a map: rows are told apart by what makes a note theirs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct RowKey {
    pub pitch: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// The low end of the row's controller range, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u8>,
}

impl RowKey {
    #[must_use]
    pub const fn of_pitch(pitch: u8) -> RowKey {
        RowKey {
            pitch,
            channel: None,
            from: None,
        }
    }
}

impl Row {
    /// A row that is only a name.
    #[must_use]
    pub fn named(pitch: u8, name: impl Into<String>) -> Row {
        Row {
            pitch,
            name: name.into(),
            ..Row::default()
        }
    }

    #[must_use]
    pub fn key(&self) -> RowKey {
        RowKey {
            pitch: self.pitch,
            channel: self.channel,
            from: self.held.map(|held| held.low),
        }
    }

    /// The name for a narrow place.
    #[must_use]
    pub fn label(&self) -> &str {
        if self.short.is_empty() { &self.name } else { &self.short }
    }

    /// Whether a note could be this row's and `other`'s at once.
    fn clashes(&self, other: &Row) -> bool {
        let channels = self.channel.zip(other.channel).is_none_or(|(a, b)| a == b);
        let ranges = self
            .held
            .zip(other.held)
            .is_none_or(|(a, b)| a.controller != b.controller || (a.low <= b.high && b.low <= a.high));
        // A row on one channel over one on any is the closer one's.
        self.pitch == other.pitch && channels && ranges && self.channel.is_some() == other.channel.is_some()
    }

    fn checked(&self) -> Result<(), NoteMapError> {
        let key = self.key();
        let bad = |why| Err(NoteMapError::BadRow { row: key, why });
        if self.name.trim().is_empty() {
            return bad(Wrong::NoName);
        }
        if self.pitch > 127 || self.plays.is_some_and(|pitch| pitch > 127) {
            return bad(Wrong::Pitch);
        }
        if self.channel.is_some_and(|channel| channel > 15) {
            return bad(Wrong::Channel);
        }
        if self.velocity.is_some_and(|velocity| !(1..=127).contains(&velocity)) {
            return bad(Wrong::Velocity);
        }
        if self.length.is_some_and(|length| length < 1) {
            return bad(Wrong::Length);
        }
        if self
            .held
            .is_some_and(|held| held.controller > 127 || held.high > 127 || held.low > held.high)
        {
            return bad(Wrong::Range);
        }
        Ok(())
    }
}

/// A name for a program: the sound an instrument plays after that program
/// change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProgramName {
    pub name: String,
    /// 0 to 127.
    pub program: u8,
    /// The bank chosen first, 0 to 16383 (controller 0 the high seven bits,
    /// 32 the low); none: the instrument's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<u16>,
    /// 0 to 15; none: the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u8>,
    /// Red, green, blue; none: the theme's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

impl ProgramName {
    fn checked(&self) -> Result<(), NoteMapError> {
        let bad = |why| {
            Err(NoteMapError::BadProgram {
                program: self.program,
                why,
            })
        };
        if self.name.trim().is_empty() {
            return bad(Wrong::NoName);
        }
        if self.program > 127 {
            return bad(Wrong::Program);
        }
        if self.bank.is_some_and(|bank| bank > 0x3fff) {
            return bad(Wrong::Bank);
        }
        if self.channel.is_some_and(|channel| channel > 15) {
            return bad(Wrong::Channel);
        }
        Ok(())
    }
}

/// Named rows, top to bottom, and named programs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteMap {
    pub name: String,
    #[serde(default)]
    pub rows: Vec<Row>,
    /// What its programs are called, each name once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<ProgramName>,
}

impl NoteMap {
    #[must_use]
    pub fn row(&self, key: RowKey) -> Option<&Row> {
        self.rows.iter().find(|row| row.key() == key)
    }

    /// The row a note at `pitch` on `channel` is on, `sent` the value a
    /// controller has then (none: not sent yet): the first that's its; one
    /// on its channel before one on any.
    pub fn row_of(&self, pitch: u8, channel: u8, sent: impl Fn(u8) -> Option<u8>) -> Option<usize> {
        let held = |row: &Row| {
            row.held.is_none_or(|held| match sent(held.controller) {
                Some(value) => (held.low..=held.high).contains(&value),
                None => held.unsent,
            })
        };
        let find = |on: Option<u8>| {
            self.rows
                .iter()
                .position(|row| row.pitch == pitch && row.channel == on && held(row))
        };
        find(Some(channel)).or_else(|| find(None))
    }

    /// Each group, in the order it's first met, rows in none under "".
    pub fn groups(&self) -> Vec<&str> {
        let mut groups: Vec<&str> = Vec::new();
        for row in &self.rows {
            if !groups.contains(&row.group.as_str()) {
                groups.push(&row.group);
            }
        }
        groups
    }

    /// Why this can't be a map: a row that isn't one, or two a note would
    /// be on at once.
    pub fn checked(&self) -> Result<(), NoteMapError> {
        for (n, row) in self.rows.iter().enumerate() {
            row.checked()?;
            if self.rows[..n].iter().any(|before| before.clashes(row)) {
                return Err(NoteMapError::DuplicateRow { row: row.key() });
            }
        }
        for (n, program) in self.programs.iter().enumerate() {
            program.checked()?;
            if self.programs[..n].iter().any(|before| before.name == program.name) {
                return Err(NoteMapError::DuplicateProgram { program: program.program });
            }
        }
        Ok(())
    }

    fn at(&self, key: RowKey) -> Result<usize, NoteMapError> {
        self.rows
            .iter()
            .position(|row| row.key() == key)
            .ok_or(NoteMapError::NoSuchRow { row: key })
    }
}

/// Whose map it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MapOwner {
    Track(TrackId),
    Item(ItemId),
}

impl MapOwner {
    /// Its name where maps are kept by one, `track-3` or `item-7`.
    #[must_use]
    pub fn key(self) -> String {
        match self {
            MapOwner::Track(track) => alloc::format!("track-{}", track.0),
            MapOwner::Item(item) => alloc::format!("item-{}", item.0),
        }
    }

    /// The owner [`MapOwner::key`] names.
    #[must_use]
    pub fn keyed(key: &str) -> Option<MapOwner> {
        let (kind, id) = key.split_once('-')?;
        let id = id.parse().ok()?;
        match kind {
            "track" => Some(MapOwner::Track(TrackId(id))),
            "item" => Some(MapOwner::Item(ItemId(id))),
            _ => None,
        }
    }
}

/// The maps a project holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteMaps {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tracks: BTreeMap<TrackId, NoteMap>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    items: BTreeMap<ItemId, NoteMap>,
}

impl NoteMaps {
    /// The maps there are whose rows are rows: a map that can't be one is
    /// left out.
    #[must_use]
    pub fn from_maps(maps: impl IntoIterator<Item = (MapOwner, NoteMap)>) -> NoteMaps {
        let mut out = NoteMaps::default();
        for (owner, map) in maps.into_iter().filter(|(_, map)| map.checked().is_ok()) {
            out.put(owner, map);
        }
        out
    }

    fn put(&mut self, owner: MapOwner, map: NoteMap) {
        match owner {
            MapOwner::Track(track) => self.tracks.insert(track, map),
            MapOwner::Item(item) => self.items.insert(item, map),
        };
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.items.is_empty()
    }

    #[must_use]
    pub fn get(&self, owner: MapOwner) -> Option<&NoteMap> {
        match owner {
            MapOwner::Track(track) => self.tracks.get(&track),
            MapOwner::Item(item) => self.items.get(&item),
        }
    }

    pub fn all(&self) -> impl Iterator<Item = (MapOwner, &NoteMap)> {
        let tracks = self.tracks.iter().map(|(track, map)| (MapOwner::Track(*track), map));
        tracks.chain(self.items.iter().map(|(item, map)| (MapOwner::Item(*item), map)))
    }

    /// The map `item` on `track` is shown with: its own, else its track's,
    /// else the one its instrument `offers`; with whose it is (none: the
    /// instrument's). A map that only names programs has no rows to show.
    #[must_use]
    pub fn resolve<'a>(&'a self, item: ItemId, track: TrackId, offers: Option<&'a NoteMap>) -> Option<(Option<MapOwner>, &'a NoteMap)> {
        let own = [MapOwner::Item(item), MapOwner::Track(track)];
        own.into_iter()
            .filter_map(|owner| Some((Some(owner), self.get(owner)?)))
            .find(|(_, map)| !map.rows.is_empty() || map.programs.is_empty())
            .or_else(|| Some((None, offers?)))
    }

    /// What `track`'s programs are called.
    #[must_use]
    pub fn programs(&self, track: TrackId) -> &[ProgramName] {
        self.tracks.get(&track).map_or(&[], |map| &map.programs)
    }

    /// Only the maps whose owner is still there.
    #[must_use]
    pub fn retain(&self, there: impl Fn(MapOwner) -> bool) -> NoteMaps {
        NoteMaps {
            tracks: self
                .tracks
                .iter()
                .filter(|(id, _)| there(MapOwner::Track(**id)))
                .map(|(id, map)| (*id, map.clone()))
                .collect(),
            items: self
                .items
                .iter()
                .filter(|(id, _)| there(MapOwner::Item(**id)))
                .map(|(id, map)| (*id, map.clone()))
                .collect(),
        }
    }

    /// The maps after `action`, `there` the owners there are; or why it's
    /// refused.
    pub fn apply(&self, action: &NoteMapAction, there: impl Fn(MapOwner) -> bool) -> Result<NoteMaps, NoteMapError> {
        let owner = action.owner();
        if !there(owner) {
            return Err(NoteMapError::NoSuchOwner { owner });
        }
        let mut next = self.clone();
        if let NoteMapAction::ClearNoteNames { .. } = action {
            match owner {
                MapOwner::Track(track) => next.tracks.remove(&track),
                MapOwner::Item(item) => next.items.remove(&item),
            }
            .ok_or(NoteMapError::NoMap { owner })?;
            return Ok(next);
        }
        let mut map = match action {
            NoteMapAction::SetNoteNames { map, .. } => map.clone(),
            // The first name given makes the map.
            NoteMapAction::AddNoteName { .. } => self.get(owner).cloned().unwrap_or_default(),
            _ => self.get(owner).cloned().ok_or(NoteMapError::NoMap { owner })?,
        };
        match action {
            NoteMapAction::SetNoteNames { .. } | NoteMapAction::ClearNoteNames { .. } => {}
            NoteMapAction::AddNoteName { row, at, .. } => {
                let at = at.unwrap_or(map.rows.len()).min(map.rows.len());
                map.rows.insert(at, row.clone());
            }
            NoteMapAction::SetNoteName { row, value, .. } => {
                let at = map.at(*row)?;
                map.rows[at] = value.clone();
            }
            NoteMapAction::MoveNoteName { row, to, .. } => {
                let row = map.rows.remove(map.at(*row)?);
                map.rows.insert((*to).min(map.rows.len()), row);
            }
            NoteMapAction::RemoveNoteName { row, .. } => {
                map.rows.remove(map.at(*row)?);
            }
        }
        map.checked()?;
        next.put(owner, map);
        Ok(next)
    }
}

/// Everything anyone can do to the note names. As JSON
/// `{"action": "set_note_name", "owner": {"track": 3}, "row": {"pitch": 36}, "value": {"pitch": 36, "name": "Low"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum NoteMapAction {
    /// The whole map, in place of the one there was.
    SetNoteNames { owner: MapOwner, map: NoteMap },
    /// No map of its own.
    ClearNoteNames { owner: MapOwner },
    /// One more row, at `at` from the top (none: the last); the first makes
    /// the map.
    AddNoteName {
        owner: MapOwner,
        row: Row,
        #[serde(default)]
        at: Option<usize>,
    },
    /// A row as `value` says, where it was.
    SetNoteName { owner: MapOwner, row: RowKey, value: Row },
    /// A row `to` that many from the top.
    MoveNoteName { owner: MapOwner, row: RowKey, to: usize },
    /// A row gone; its notes stay.
    RemoveNoteName { owner: MapOwner, row: RowKey },
}

impl NoteMapAction {
    /// Whose map it changes.
    #[must_use]
    pub fn owner(&self) -> MapOwner {
        match self {
            NoteMapAction::SetNoteNames { owner, .. }
            | NoteMapAction::ClearNoteNames { owner }
            | NoteMapAction::AddNoteName { owner, .. }
            | NoteMapAction::SetNoteName { owner, .. }
            | NoteMapAction::MoveNoteName { owner, .. }
            | NoteMapAction::RemoveNoteName { owner, .. } => *owner,
        }
    }
}

/// What a row has wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wrong {
    #[error("it needs a name")]
    NoName,
    #[error("a pitch is 0 to 127")]
    Pitch,
    #[error("a channel is 0 to 15")]
    Channel,
    #[error("a velocity is 1 to 127")]
    Velocity,
    #[error("a length is at least a tick")]
    Length,
    #[error("a controller's range is from low to high, 0 to 127")]
    Range,
    #[error("a program is 0 to 127")]
    Program,
    #[error("a bank is 0 to 16383")]
    Bank,
}

/// Why a change to the note names was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum NoteMapError {
    #[error("there's no such track or item: {owner:?}")]
    NoSuchOwner { owner: MapOwner },
    #[error("{owner:?} has no note names of its own")]
    NoMap { owner: MapOwner },
    #[error("no row is at pitch {}", row.pitch)]
    NoSuchRow { row: RowKey },
    #[error("two rows at pitch {} would have the same notes", row.pitch)]
    DuplicateRow { row: RowKey },
    #[error("the row at pitch {}: {why}", row.pitch)]
    BadRow { row: RowKey, why: Wrong },
    #[error("two programs would have one name, the second program {program}")]
    DuplicateProgram { program: u8 },
    #[error("the name of program {program}: {why}")]
    BadProgram { program: u8, why: Wrong },
}

/// The JSON Schema of [`NoteMapAction`].
#[must_use]
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(NoteMapAction)
}

#[cfg(test)]
mod tests;
