//! Who is on: a setlist's band and vocalists, an event's crew.
//!
//! A [`Lineup`] is a list of [`Position`]s (what is played or done: Vocals,
//! Guitar 1, Guitar 2, Acoustic, Keys, FOH) and the [`Player`]s' own facts
//! for this lineup (their monitor, their notes). It covers what a tech
//! sheet shows:
//!
//! - **One person, several positions**: a guitarist on Guitar 2 who also
//!   plays acoustic on one song and sax on another holds three positions;
//!   their monitor (IEM 3) is theirs, once.
//! - **Several people on the same kind of seat**: Guitar 1 and Guitar 2 are
//!   two positions of seat `guitar`, numbered; the number is the band's
//!   label for that line and stays as people change.
//! - **A seat that changes hands mid-set**: a position's [`Holder`]s, in
//!   running order, each taking it from the start, at a song, or at a song
//!   not decided yet. Per-song turns (A, then B, then A again) are three
//!   holders.
//! - **Song-only parts**: a position with `songs` is played on those songs
//!   only (acoustic on song 2, BGV on songs 1 and 3, a lead vocal).
//!
//! An event's crew is a lineup with no songs: every holder from the start.

use alloc::{string::String, vec::Vec};

use people::{PersonKey, SeatId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Entry, EntryId, SetlistError};

/// When a holder takes a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "takes", rename_all = "snake_case")]
pub enum Takes {
    /// From the first song (a crew's: the whole night).
    #[default]
    Start,
    /// From this song on.
    At { entry: EntryId },
    /// Somewhere later in the set, the song not decided yet: shown as a
    /// hand-over to settle; until it is, the one before keeps the seat.
    Undecided,
}

/// Someone on a position, from when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Holder {
    pub person: PersonKey,
    #[serde(default)]
    pub from: Takes,
}

/// A place in the lineup: a seat, numbered when the band has more than one
/// of it, who holds it and from when, and the songs it's played on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Position {
    pub seat: SeatId,
    /// Guitar **2**: the band's label for this line (0: not numbered).
    #[serde(default)]
    pub number: u8,
    /// Shown instead of the seat's name, when it says more ("Baritone").
    #[serde(default)]
    pub label: String,
    /// In running order; none: an open seat.
    #[serde(default)]
    pub holders: Vec<Holder>,
    /// Played on these songs only; none: on every song.
    #[serde(default)]
    pub songs: Vec<EntryId>,
    /// This line's own details (its input, its DI, a note for tech).
    #[serde(default)]
    pub notes: String,
}

impl Position {
    /// An unnumbered position of `seat`, held by `person` all set.
    pub fn held(seat: &str, person: &str) -> Position {
        Position {
            seat: SeatId::new(seat),
            number: 0,
            label: String::new(),
            holders: alloc::vec![Holder {
                person: PersonKey::new(person),
                from: Takes::Start,
            }],
            songs: Vec::new(),
            notes: String::new(),
        }
    }

    /// What it's called: its label, else its seat's name, with its number.
    pub fn name(&self) -> String {
        let base = match (self.label.trim().is_empty(), people::seat(&self.seat)) {
            (false, _) => return self.label.clone(),
            (true, Some(seat)) => seat.name,
            (true, None) => self.seat.0.clone(),
        };
        match self.number {
            0 => base,
            n => alloc::format!("{base} {n}"),
        }
    }

    /// Whether it's played on entry `entry`.
    pub fn plays_on(&self, entry: EntryId) -> bool {
        self.songs.is_empty() || self.songs.contains(&entry)
    }

    /// Who holds it on `entry` (of `entries`, the running order), if anyone.
    pub fn holder_on<'p>(&'p self, entries: &[Entry], entry: EntryId) -> Option<&'p PersonKey> {
        if !self.plays_on(entry) {
            return None;
        }
        let at = place(entries, entry)?;
        let mut current = None;
        for holder in &self.holders {
            match holder.from {
                Takes::Start => current = Some(&holder.person),
                Takes::At { entry: from } => match place(entries, from) {
                    Some(from) if from <= at => current = Some(&holder.person),
                    Some(_) | None => break,
                },
                Takes::Undecided => break,
            }
        }
        current
    }

    /// Whether `person` holds it at any point.
    pub fn has(&self, person: &PersonKey) -> bool {
        self.holders.iter().any(|holder| &holder.person == person)
    }

    /// Its hand-overs: each holder after the first, from whom, and when.
    pub fn hand_overs(&self) -> impl Iterator<Item = HandOver<'_>> {
        self.holders.windows(2).map(|pair| HandOver {
            from: &pair[0].person,
            to: &pair[1].person,
            at: pair[1].from,
        })
    }
}

/// A seat changing hands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandOver<'p> {
    pub from: &'p PersonKey,
    pub to: &'p PersonKey,
    pub at: Takes,
}

/// Someone's own facts in this lineup: what they hear, their notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Player {
    pub person: PersonKey,
    /// From the venue's list: `IEM 3`, `AUX 1`, `Drums`, `Wedge`.
    #[serde(default)]
    pub monitor: String,
    #[serde(default)]
    pub notes: String,
}

/// Who's on, and what they do.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Lineup {
    #[serde(default)]
    pub positions: Vec<Position>,
    #[serde(default)]
    pub players: Vec<Player>,
}

/// `now`, with those that differ from `from` to `to` as in `to`: `same` tells
/// which is which.
fn each_changed<T: Clone + PartialEq>(now: &[T], from: &[T], to: &[T], same: fn(&T, &T) -> bool) -> Vec<T> {
    if now == from {
        return to.to_vec();
    }
    let of = |all: &[T], one: &T| all.iter().find(|other| same(one, other)).cloned();
    let untouched = |one: &T| of(from, one) == of(to, one);
    let kept = now.iter().filter_map(|one| match untouched(one) {
        true => Some(one.clone()),
        false => of(to, one),
    });
    let added = to.iter().filter(|one| of(now, one).is_none() && !untouched(one)).cloned();
    kept.chain(added).collect()
}

/// What one person does in a lineup: a position, and the songs they're on
/// it (every song of the set when it's played all set by them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Playing {
    /// Its place in [`Lineup::positions`].
    pub position: usize,
    pub songs: Vec<EntryId>,
}

impl Lineup {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.players.is_empty()
    }

    /// This, with what differs from `from` to `to` as in `to`, position by
    /// position and player by player.
    #[must_use]
    pub fn changed(&self, from: &Lineup, to: &Lineup) -> Lineup {
        Lineup {
            positions: each_changed(&self.positions, &from.positions, &to.positions, |one, other| {
                (&one.seat, one.number, &one.label) == (&other.seat, other.number, &other.label)
            }),
            players: each_changed(&self.players, &from.players, &to.players, |one, other| one.person == other.person),
        }
    }

    /// Everyone in it, in the order they first appear.
    pub fn people(&self) -> Vec<&PersonKey> {
        let mut out: Vec<&PersonKey> = Vec::new();
        for person in self.positions.iter().flat_map(|p| p.holders.iter().map(|h| &h.person)) {
            if !out.contains(&person) {
                out.push(person);
            }
        }
        out
    }

    /// `person`'s own facts, when they're given.
    pub fn player(&self, person: &PersonKey) -> Option<&Player> {
        self.players.iter().find(|player| &player.person == person)
    }

    /// What `person` does, position by position, against `entries`: the
    /// song entries they're on in each (positions they hold where no song
    /// falls to them, such as a hand-over not placed yet, are kept, with no
    /// songs).
    pub fn playing(&self, person: &PersonKey, entries: &[Entry]) -> Vec<Playing> {
        self.positions
            .iter()
            .enumerate()
            .filter(|(_, position)| position.has(person))
            .map(|(at, position)| Playing {
                position: at,
                songs: entries
                    .iter()
                    .filter(|entry| entry.song().is_some() && position.holder_on(entries, entry.id) == Some(person))
                    .map(|entry| entry.id)
                    .collect(),
            })
            .collect()
    }

    /// Entry `entry` is gone: song lists forget it, a hand-over at it is
    /// undecided again. A position played only on that song goes with it
    /// (it isn't played at all now, not on every song), and so does a
    /// player left with no position.
    pub fn forget_entry(&mut self, entry: EntryId) {
        self.positions.retain(|position| position.songs != [entry]);
        for position in &mut self.positions {
            position.songs.retain(|song| *song != entry);
            for holder in &mut position.holders {
                if holder.from == (Takes::At { entry }) {
                    holder.from = Takes::Undecided;
                }
            }
        }
        let positions = &self.positions;
        self.players
            .retain(|player| positions.iter().any(|position| position.has(&player.person)));
    }

    /// Whether it holds what it may, or the first thing that doesn't.
    /// `entries`: the set's running order, none for an event's crew;
    /// `known`: whether a person is one of the people; `monitors`: the
    /// venue's list, empty when it has none (any label then).
    pub fn check(&self, entries: Option<&[Entry]>, known: impl Fn(&PersonKey) -> bool, monitors: &[String]) -> Result<(), SetlistError> {
        for (at, position) in self.positions.iter().enumerate() {
            if people::seat(&position.seat).is_none() {
                return Err(people::PeopleError::NoSuchSeat {
                    seat: position.seat.clone(),
                }
                .into());
            }
            let same = |other: &&Position| other.seat == position.seat && other.number == position.number && other.label == position.label;
            if self.positions[..at].iter().any(|other| same(&other)) {
                return Err(SetlistError::SeatTwice {
                    seat: position.seat.clone(),
                    number: position.number,
                });
            }
            if let Some(unknown) = position.holders.iter().find(|holder| !known(&holder.person)) {
                return Err(people::PeopleError::NoSuchPerson {
                    person: unknown.person.clone(),
                }
                .into());
            }
            check_holders(position, entries)?;
        }
        for (at, player) in self.players.iter().enumerate() {
            if !self.positions.iter().any(|position| position.has(&player.person)) {
                return Err(SetlistError::NotInLineup {
                    person: player.person.clone(),
                });
            }
            if self.players[..at].iter().any(|other| other.person == player.person) {
                return Err(SetlistError::PlayerTwice {
                    person: player.person.clone(),
                });
            }
            if !player.monitor.is_empty() && !monitors.is_empty() && !monitors.contains(&player.monitor) {
                return Err(SetlistError::NoSuchMonitor {
                    monitor: player.monitor.clone(),
                });
            }
        }
        Ok(())
    }
}

/// Where entry `id` is in the running order.
fn place(entries: &[Entry], id: EntryId) -> Option<usize> {
    entries.iter().position(|entry| entry.id == id)
}

fn check_holders(position: &Position, entries: Option<&[Entry]>) -> Result<(), SetlistError> {
    let out_of_order = || SetlistError::HandOverOutOfOrder {
        seat: position.seat.clone(),
        number: position.number,
    };
    let Some(entries) = entries else {
        // A crew's: no songs, everyone from the start, one at a time.
        return match (position.songs.is_empty(), position.holders.as_slice()) {
            (true, [] | [Holder { from: Takes::Start, .. }]) => Ok(()),
            _ => Err(SetlistError::NoSongsInACrew),
        };
    };
    for song in &position.songs {
        let entry = entries
            .iter()
            .find(|entry| entry.id == *song)
            .ok_or(SetlistError::NoSuchEntryHere { entry: *song })?;
        if entry.song().is_none() {
            return Err(SetlistError::NotASong { entry: *song });
        }
    }
    let mut songs = position.songs.clone();
    songs.sort_unstable();
    if let Some(pair) = songs.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(SetlistError::RepeatedEntry { entry: pair[0] });
    }
    let mut last: Option<usize> = None;
    for (at, holder) in position.holders.iter().enumerate() {
        match holder.from {
            Takes::Start if at == 0 => last = Some(0),
            Takes::Start => return Err(out_of_order()),
            Takes::At { entry } => {
                let here = place(entries, entry).ok_or(SetlistError::NoSuchEntryHere { entry })?;
                if last.is_some_and(|last| here <= last && at > 0) {
                    return Err(out_of_order());
                }
                last = Some(here);
            }
            // Not placed: whatever comes after it can't be placed either.
            Takes::Undecided if at == 0 => return Err(out_of_order()),
            Takes::Undecided => last = Some(usize::MAX),
        }
    }
    Ok(())
}
