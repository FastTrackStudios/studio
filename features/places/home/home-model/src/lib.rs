//! What Home shows and what a press on it does, from plain values (#985,
//! the first slice): the projects opened lately ([`Recents`], one small
//! file of this person's on this device), the setlists in the setlists'
//! folder ([`setlist_cards`]), the name a new project takes
//! ([`next_free_name`]), a setlist's running order ([`running_order`]) and
//! each press ([`press`]).
//!
//! Pure: the app reads the files and the setlist store, hands the values
//! here, and does what [`press`] says.

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use setlist::{Availability, EntryId, Kind, Piece, Resolved, Setlist, SetlistId, Setlists};

/// How many projects [`Recents`] keeps.
pub const MAX_RECENT: usize = 12;

/// What a new project is called when nothing else is: "Untitled", then
/// "Untitled 2", "Untitled 3"…
pub const UNTITLED: &str = "Untitled";

/// A project opened lately: its session folder, its name, and when
/// (milliseconds since 1970).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub path: String,
    pub title: String,
    pub at: i64,
}

/// The projects opened lately, the latest first, each once, at most
/// [`MAX_RECENT`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Recents {
    #[serde(default)]
    recent: Vec<Recent>,
}

impl Recents {
    /// Every one, the latest first.
    pub fn list(&self) -> &[Recent] {
        &self.recent
    }

    /// `path` opened at `at`: first, once; the oldest past [`MAX_RECENT`] dropped.
    #[must_use]
    pub fn note(&self, path: &str, title: &str, at: i64) -> Recents {
        let mut recent: Vec<Recent> = self.recent.iter().filter(|each| each.path != path).cloned().collect();
        recent.insert(
            0,
            Recent {
                path: path.to_owned(),
                title: title.to_owned(),
                at,
            },
        );
        recent.truncate(MAX_RECENT);
        Recents { recent }
    }

    /// Only those `here` says are still there (a folder deleted or moved
    /// isn't offered).
    #[must_use]
    pub fn still_here(&self, here: impl Fn(&str) -> bool) -> Recents {
        Recents {
            recent: self.recent.iter().filter(|each| here(&each.path)).cloned().collect(),
        }
    }

    /// The file's text.
    pub fn text(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain strings and numbers always serialise")
    }

    /// Read from the file's text. A file that doesn't read is an empty list:
    /// it's a convenience, never a reason not to start.
    pub fn parse(text: &str) -> Recents {
        serde_json::from_str(text).unwrap_or_default()
    }
}

/// The first of "Untitled", "Untitled 2", "Untitled 3"… that `taken` says
/// isn't; `wanted` in place of "Untitled" when a name was asked for.
pub fn next_free_name(wanted: Option<&str>, taken: impl Fn(&str) -> bool) -> String {
    let base = wanted.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(UNTITLED);
    if !taken(base) {
        return base.to_owned();
    }
    (2u32..)
        .map(|n| format!("{base} {n}"))
        .find(|name| !taken(name))
        .expect("some number is free")
}

/// A setlist as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetlistCard {
    pub id: SetlistId,
    pub name: String,
    /// Its date and kind in words ("2026-12-14 · Service"), or its kind alone.
    pub detail: String,
    /// How many songs it plays.
    pub songs: usize,
}

/// A kind of setlist in words.
pub fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Service => "Service",
        Kind::Rehearsal => "Rehearsal",
        Kind::Show => "Show",
        Kind::Record => "Record",
        Kind::Template => "Template",
    }
}

/// A setlist's date and kind in words.
pub fn detail_of(set: &Setlist) -> String {
    let kind = kind_words(set.details.kind);
    match set.details.date {
        Some(date) => format!("{:04}-{:02}-{:02} · {kind}", date.year, date.month, date.day),
        None => kind.to_owned(),
    }
}

/// Every setlist, as Home lists them: those with a date first, by date,
/// then the rest by name; templates last.
pub fn setlist_cards(setlists: &Setlists) -> Vec<SetlistCard> {
    let mut all: Vec<&Setlist> = setlists.setlists().collect();
    all.sort_by(|a, b| {
        let order = |set: &Setlist| {
            (
                set.details.kind == Kind::Template,
                set.details.date.is_none(),
                set.details.date.map(|d| (d.year, d.month, d.day)),
            )
        };
        order(a)
            .cmp(&order(b))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    all.into_iter()
        .map(|set| SetlistCard {
            id: set.id.clone(),
            name: set.name.clone(),
            detail: detail_of(set),
            songs: set.entries.iter().filter(|entry| matches!(entry.piece, Piece::Song { .. })).count(),
        })
        .collect()
}

/// One line of a setlist's running order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub entry: EntryId,
    pub what: RowKind,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowKind {
    /// A song: its number in the set, its key when the set or the song
    /// names one, and whether its session is on this machine (only those
    /// load).
    Song { number: usize, key: Option<String>, here: bool },
    /// A named run of the set (an act, an encore).
    Section,
    /// A break, a reading: not played.
    Item,
}

/// A setlist's running order, as the store resolved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningOrder {
    pub id: SetlistId,
    pub name: String,
    pub detail: String,
    pub rows: Vec<Row>,
}

/// The running order of `resolved`: songs numbered in order.
pub fn running_order(resolved: &Resolved) -> RunningOrder {
    let set = &resolved.setlist;
    let mut number = 0;
    let rows = set
        .entries
        .iter()
        .zip(&resolved.availability)
        .map(|(entry, available)| {
            let (what, title) = match &entry.piece {
                Piece::Song { title, key, .. } => {
                    number += 1;
                    let (here, found) = match available {
                        Availability::Here { key, .. } => (true, key.clone()),
                        Availability::NotHere(_) | Availability::NotASong => (false, None),
                    };
                    let key = (*key)
                        .or(found)
                        .map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" }));
                    (RowKind::Song { number, key, here }, title.clone())
                }
                Piece::Section { name } => (RowKind::Section, name.clone()),
                Piece::Item { title, .. } => (RowKind::Item, title.clone()),
            };
            Row {
                entry: entry.id,
                what,
                title,
            }
        })
        .collect();
    RunningOrder {
        id: set.id.clone(),
        name: set.name.clone(),
        detail: detail_of(set),
        rows,
    }
}

/// What Home shows now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Home {
    pub recent: Vec<Recent>,
    pub setlists: Vec<SetlistCard>,
    /// Where new projects go, and where setlists are looked for: said in
    /// the empty state.
    pub songs_folder: String,
    pub setlists_folder: String,
}

impl Home {
    /// Nothing opened lately and no setlists: Home says how to start.
    pub fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.setlists.is_empty()
    }
}

/// Which page of Home is showing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Showing {
    /// The start: New project, recent projects, setlists.
    #[default]
    Start,
    /// One setlist's running order.
    Setlist(SetlistId),
}

/// What was pressed on Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    NewProject,
    /// The recent project at this place in the list.
    Recent(usize),
    /// The setlist card at this place in the list.
    Setlist(usize),
    /// A song of the running order showing.
    Song(EntryId),
    /// The setlist showing, played from its first song.
    PlaySet,
    /// Back from a setlist to the start.
    Back,
}

/// What a press does: for the app to do, or for Home to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    /// Make an empty project in the songs' folder, and open it.
    NewProject,
    /// Open this session folder.
    Open(String),
    /// Show this page of Home.
    Show(Showing),
    /// Open the setlist (as `--setlist` does), from this song or its first.
    PlaySetlist { setlist: SetlistId, from: Option<EntryId> },
    /// Nothing: a press on something no longer there, or a song whose
    /// session isn't on this machine.
    Nothing,
}

/// What `pressed` does on `home`, `showing` this page (and, on a setlist's
/// page, its running order `order`).
pub fn press(home: &Home, showing: &Showing, order: Option<&RunningOrder>, pressed: Press) -> Does {
    match pressed {
        Press::NewProject => Does::NewProject,
        Press::Recent(n) => home.recent.get(n).map_or(Does::Nothing, |recent| Does::Open(recent.path.clone())),
        Press::Setlist(n) => home
            .setlists
            .get(n)
            .map_or(Does::Nothing, |card| Does::Show(Showing::Setlist(card.id.clone()))),
        Press::Back => Does::Show(Showing::Start),
        Press::PlaySet => match showing {
            Showing::Setlist(id) => Does::PlaySetlist {
                setlist: id.clone(),
                from: None,
            },
            Showing::Start => Does::Nothing,
        },
        Press::Song(entry) => {
            let here = order
                .and_then(|order| order.rows.iter().find(|row| row.entry == entry))
                .is_some_and(|row| matches!(row.what, RowKind::Song { here: true, .. }));
            match (showing, here) {
                (Showing::Setlist(id), true) => Does::PlaySetlist {
                    setlist: id.clone(),
                    from: Some(entry),
                },
                (Showing::Setlist(_) | Showing::Start, _) => Does::Nothing,
            }
        }
    }
}
