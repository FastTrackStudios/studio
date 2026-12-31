//! Setlists: what a show plays, in order, and playing one.
//!
//! - [`Setlist`]: its id (written in its file), name, [`Details`] (kind,
//!   date, times, venue, notes, how many songs it wants, colour, the series
//!   it's a meeting of), and its running order: [`Entry`]s, each a song
//!   (by id, with this set's key, arrangement and tempo), a section that
//!   starts a run of the set ("Act II"), or something that isn't a song (a
//!   break, a reading); each with its notes, colour and how it goes into
//!   the next ([`Transition`]).
//! - [`Event`]: a dated occasion (a recital, a Sunday) holding several
//!   setlists in a show order of [`Slot`]s, its crew and tech notes; a
//!   recurring event (old `Series`) has occurrences: setlists for a
//!   one-set service, events for a night of several sets.
//! - [`Lineup`]: who's on a setlist (its band and vocalists) or an event
//!   (its crew): positions, their holders and hand-overs, monitors.
//! - [`SongPlan`]: this date's choices for a song (what's heard, rigs,
//!   lights, words, capo, count-in); [`gaps`]: what a set still needs.
//! - People, seats and teams: the `people` contract, kept here too.
//! - [`Setlists`]: every setlist, event, person and team under one folder.
//!   [`SetlistAction`] and [`Setlists::apply`]: everything a person does
//!   to them, and when each is refused.
//! - Playing one: [`Resolved`] (a setlist with each entry's song found,
//!   or a typed [`NotHere`]: a missing song folder never stops a setlist
//!   loading), [`Performance`] (the setlist open, its current song, roll-on,
//!   how it's heard), [`PerformAction`] and [`Stage::apply`].
//! - The services: [`SetlistStore`] (the files) and [`SetPerformer`]
//!   (the engine playing a setlist).
//!
//! Setlists are **not** project document state: nothing here is in a
//! session's history.
//!
//! Old Studio, at `6985ad98f`: `apps/studio/src/setlist.rs` (`Info`,
//! `Kind`, `Entry`, `ItemKind`, `Overrides`, `Series`), `setfile.rs` (acts
//! as comment lines; a song named by id with its title as a hint),
//! `features/library/src/model.rs` (`Setlist`: venue; `Entry`: key, bpm,
//! notes) and the engine's `SESSION_SONG*`, `SESSION_LIVE`,
//! `SESSION_HEAR`, `SESSION_FOLLOWED`, `SESSION_CLOSE`. What changed is in
//! `features/setlists/README.md`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use people::{Org, OrgId, PersonKey};
use people::{Person, Team, TeamId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use song::{Library, RelativePath, SongError, SongId, is_id};
use song_key::Key;

// ── ids and small values ────────────────────────────────────────────────

/// A setlist's id, written in its file: letters, digits, `-` and `_`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SetlistId(pub String);

/// An entry of a setlist: unique in it, kept across moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EntryId(pub u64);

macro_rules! shown {
    ($($id:ty),*) => {$(
        impl core::fmt::Display for $id {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                core::fmt::Display::fmt(&self.0, f)
            }
        }
    )*};
}
shown!(SetlistId, EntryId);

mod event;
mod lineup;
mod plan;
pub use event::{Event, EventId, EventReport, Recurrence, Slot, SlotItem, VenueId, VenueRef};
pub use lineup::{HandOver, Holder, Lineup, Player, Playing, Position, Takes};
pub use plan::{
    AlbumTrack, CAPO_MAX, COUNT_IN_MAX, Gap, Hears, NotATimecode, PatchOverride, PresetRef, SeatRig, ShowChoice, SongPlan, SongTimecode,
    StemMix, TRIM_TENTHS_DB, Tracks, Words, gaps, song_name,
};

/// A day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl Date {
    /// Whether it's a day of the calendar.
    pub fn is_valid(&self) -> bool {
        let leap = self.year.is_multiple_of(4) && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return false,
        };
        (1..=days).contains(&self.day)
    }
}

/// A time of day, on a 24-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct TimeOfDay {
    pub hour: u8,
    pub minute: u8,
}

impl TimeOfDay {
    pub fn is_valid(&self) -> bool {
        self.hour < 24 && self.minute < 60
    }
}

/// What a setlist is for (old `setlist.rs` `Kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A church's Sunday, a youth night.
    #[default]
    Service,
    Rehearsal,
    /// A show, a recital, a concert.
    Show,
    /// Studio work: an album, an EP, a single being made, a group of
    /// sessions (old setlist files' `# kind: studio`). Read from `record`
    /// too, its name before (Record is also recording's mode).
    #[serde(alias = "record")]
    Studio,
    /// Not played: a setlist to start others from.
    Template,
}

/// A setlist's own facts, apart from its running order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Details {
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub date: Option<Date>,
    /// When it starts, and when the band is called.
    #[serde(default)]
    pub starts: Option<TimeOfDay>,
    #[serde(default)]
    pub call: Option<TimeOfDay>,
    #[serde(default)]
    pub venue: String,
    #[serde(default)]
    pub notes: String,
    /// How many songs it wants (0: no count).
    #[serde(default)]
    pub size: u32,
    /// `0xrrggbb`.
    #[serde(default)]
    pub colour: Option<u32>,
    /// The event it's in: a set of its show order, or a meeting of a
    /// recurring event (old `series`).
    #[serde(default)]
    pub event: Option<EventId>,
    /// Who's on: the band and the vocalists, their monitors, who plays
    /// what on which song.
    #[serde(default)]
    pub lineup: Lineup,
    /// The setlist it was started from.
    #[serde(default)]
    pub from: Option<SetlistId>,
    /// How its songs are heard when it's played: [`Hearing::Reference`]
    /// is reference mode (each song's reference alone, nothing else
    /// loaded), saved with the setlist so it opens that way.
    #[serde(default)]
    pub hear: Hearing,
    /// Its last publish: what the band was sent. Set only by
    /// [`SetlistAction::PublishSetlist`]; any change after it is unpublished.
    #[serde(default)]
    pub published: Option<Published>,
}

impl Details {
    /// These, with what differs from `from` to `to` as in `to`.
    #[must_use]
    pub fn changed(&self, from: &Details, to: &Details) -> Details {
        fn one<T: Clone + PartialEq>(now: &T, from: &T, to: &T) -> T {
            if from == to { now } else { to }.clone()
        }
        // Taken apart, so a new detail can't be forgotten here.
        let Details {
            kind,
            date,
            starts,
            call,
            venue,
            notes,
            size,
            colour,
            event,
            lineup,
            from: started_from,
            hear,
            published,
        } = self;
        Details {
            kind: one(kind, &from.kind, &to.kind),
            date: one(date, &from.date, &to.date),
            starts: one(starts, &from.starts, &to.starts),
            call: one(call, &from.call, &to.call),
            venue: one(venue, &from.venue, &to.venue),
            notes: one(notes, &from.notes, &to.notes),
            size: one(size, &from.size, &to.size),
            colour: one(colour, &from.colour, &to.colour),
            event: one(event, &from.event, &to.event),
            lineup: lineup.changed(&from.lineup, &to.lineup),
            from: one(started_from, &from.from, &to.from),
            hear: one(hear, &from.hear, &to.hear),
            published: one(published, &from.published, &to.published),
        }
    }
}

/// A publish of a setlist: its revision (1, 2, …), when and by whom, and
/// what the note sent with it says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Published {
    pub revision: u32,
    #[serde(default)]
    pub date: Option<Date>,
    #[serde(default)]
    pub by: Option<PersonKey>,
    #[serde(default)]
    pub note: String,
}

/// A stretch of a session, seconds: where an entry starts and ends when
/// its song is part of a longer session (old Studio's songs of one
/// project, each between its markers).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub start: f64,
    pub end: f64,
}

impl Part {
    /// Whether it's a stretch: finite, from 0 on, ending after it starts.
    pub fn is_valid(&self) -> bool {
        self.start.is_finite() && self.end.is_finite() && self.start >= 0.0 && self.end > self.start
    }
}

/// What isn't a song but takes a place in the running order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Break,
    Reading,
    Announcement,
    Prayer,
    Video,
    /// One band off, the next on.
    Changeover,
    Other,
}

/// What an entry plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Piece {
    /// A song of the library, by id; `title` is its title and `artist`
    /// who it's by when it was added (what's shown when the song isn't
    /// here). In this set: `key`,
    /// `arrangement` and `tempo` when they differ from the song's; `part`,
    /// when the entry plays only a stretch of the song's session (a show
    /// kept as one session, a song a part of it).
    Song {
        song: SongId,
        #[serde(default)]
        title: String,
        #[serde(default)]
        artist: Option<String>,
        #[serde(default)]
        arrangement: Option<String>,
        #[serde(default)]
        key: Option<Key>,
        #[serde(default)]
        tempo: Option<f64>,
        #[serde(default)]
        part: Option<Part>,
        /// This date's other choices for it.
        #[serde(default, skip_serializing_if = "SongPlan::is_default")]
        plan: SongPlan,
    },
    /// Starts a named run of the set: an act, a Top Set, an encore.
    Section { name: String },
    /// A break, a reading, a prayer: `length` in seconds, when known.
    Item {
        item: ItemKind,
        title: String,
        #[serde(default)]
        length: Option<f64>,
    },
}

impl Piece {
    /// A song, as the library has it (no overrides).
    pub fn song(song: SongId, title: &str) -> Piece {
        Piece::Song {
            song,
            title: title.into(),
            artist: None,
            arrangement: None,
            key: None,
            tempo: None,
            part: None,
            plan: SongPlan::default(),
        }
    }

    /// What it's called: a song's title (its id when it has none).
    pub fn title(&self) -> String {
        match self {
            Piece::Song { song, title, .. } if title.trim().is_empty() => song.0.clone(),
            Piece::Song { title, .. } | Piece::Section { name: title } | Piece::Item { title, .. } => title.clone(),
        }
    }
}

/// How an entry goes into the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Transition {
    /// It ends, and the next waits to be started.
    #[default]
    Stop,
    /// The next follows on the sample it ends, even with roll-on off.
    Segue,
    /// As `stop`, with its pad ([`SongPlan::pad`]) risen under its last bar
    /// and held till the next song's first, then faded out over `fade_ms`.
    Pad { fade_ms: u32 },
}

/// A place in the running order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub id: EntryId,
    pub piece: Piece,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub colour: Option<u32>,
    #[serde(default)]
    pub transition: Transition,
}

impl Entry {
    /// The song it plays, if it's a song.
    pub fn song(&self) -> Option<&SongId> {
        match &self.piece {
            Piece::Song { song, .. } => Some(song),
            Piece::Section { .. } | Piece::Item { .. } => None,
        }
    }
}

/// A setlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Setlist {
    pub id: SetlistId,
    pub name: String,
    #[serde(default)]
    pub details: Details,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl Setlist {
    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    fn place(&self, id: EntryId) -> Result<usize, SetlistError> {
        self.entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| SetlistError::NoSuchEntry {
                setlist: self.id.clone(),
                entry: id,
            })
    }

    /// The id the next entry added gets: one past the highest.
    pub fn next_entry_id(&self) -> EntryId {
        EntryId(self.entries.iter().map(|entry| entry.id.0).max().map_or(1, |most| most + 1))
    }

    /// `piece` as a new entry at place `at` (the end when not given).
    fn insert(&mut self, piece: Piece, at: Option<usize>) -> Result<(), SetlistError> {
        let len = self.entries.len();
        let at = at.unwrap_or(len);
        if at > len {
            return Err(SetlistError::PastTheEnd { at, len });
        }
        let entry = Entry {
            id: self.next_entry_id(),
            piece,
            notes: String::new(),
            colour: None,
            transition: Transition::Stop,
        };
        self.entries.insert(at, entry);
        Ok(())
    }

    /// Its song entries, in order.
    pub fn songs(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.song().is_some())
    }

    /// Whether every field holds what it may, or the first that doesn't.
    pub fn check(&self) -> Result<(), SetlistError> {
        if !is_id(&self.id.0) {
            return Err(SetlistError::NotAnId { id: self.id.0.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(SetlistError::NoName);
        }
        check_details(&self.details)?;
        let mut ids: Vec<EntryId> = self.entries.iter().map(|entry| entry.id).collect();
        ids.sort_unstable();
        if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(SetlistError::RepeatedEntry { entry: pair[0] });
        }
        for entry in &self.entries {
            check_entry(entry)?;
        }
        Ok(())
    }
}

fn check_times<const N: usize>(times: [Option<TimeOfDay>; N]) -> Result<(), SetlistError> {
    match times.into_iter().flatten().find(|time| !time.is_valid()) {
        Some(time) => Err(SetlistError::NotATime { time }),
        None => Ok(()),
    }
}

fn check_colour(colour: Option<u32>) -> Result<(), SetlistError> {
    match colour {
        Some(colour) if colour > 0xff_ffff => Err(SetlistError::NotAColour { colour }),
        Some(_) | None => Ok(()),
    }
}

fn check_details(details: &Details) -> Result<(), SetlistError> {
    if let Some(date) = details.date
        && !date.is_valid()
    {
        return Err(SetlistError::NotADate { date });
    }
    check_times([details.starts, details.call])?;
    check_colour(details.colour)
}

fn check_entry(entry: &Entry) -> Result<(), SetlistError> {
    check_colour(entry.colour)?;
    match &entry.piece {
        Piece::Song {
            key,
            tempo,
            arrangement,
            plan,
            ..
        } => {
            if let Some(key) = key
                && key.root > 11
            {
                return Err(SetlistError::NoSuchRoot { root: key.root });
            }
            if let Some(bpm) = *tempo
                && !(bpm.is_finite() && bpm > 0.0 && bpm <= 999.0)
            {
                return Err(SetlistError::NotATempo { bpm });
            }
            if arrangement.as_deref().is_some_and(|name| name.trim().is_empty()) {
                return Err(SetlistError::UnnamedArrangement);
            }
            plan.check()
        }
        Piece::Section { name } if name.trim().is_empty() => Err(SetlistError::NoName),
        Piece::Item { title, .. } if title.trim().is_empty() => Err(SetlistError::NoName),
        Piece::Item { length: Some(seconds), .. } if !(seconds.is_finite() && *seconds >= 0.0) => {
            Err(SetlistError::NotALength { seconds: *seconds })
        }
        Piece::Section { .. } | Piece::Item { .. } => Ok(()),
    }
}

// ── every setlist, and what a person does to them ───────────────────────

/// Every setlist, event, person and team under the setlists' folder.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Setlists {
    setlists: BTreeMap<SetlistId, Setlist>,
    events: BTreeMap<EventId, Event>,
    #[serde(default)]
    people: BTreeMap<PersonKey, Person>,
    #[serde(default)]
    teams: BTreeMap<TeamId, Team>,
    orgs: BTreeMap<OrgId, Org>,
    /// Each setlist's published revisions, oldest first: the setlist as
    /// it was sent, its `published` the publish that sent it. Not served
    /// with the setlists; read one with [`Setlists::revision`].
    #[serde(skip)]
    published: BTreeMap<SetlistId, Vec<Setlist>>,
}

/// Everything a person does to setlists. As JSON
/// `{"action": "move_entry", "setlist": "sunday", "entry": 3, "to": 0}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SetlistAction {
    /// A new, empty setlist (old `STUDIO_SET_CREATE`). In a recurring
    /// event (`details.event` and a date) it's a meeting: its id is the
    /// meeting's and what isn't given (name, times, size, venue) comes from
    /// the event. In any other event it's placed at the end of the show
    /// order, in a slot of its own.
    CreateSetlist {
        id: SetlistId,
        name: String,
        #[serde(default)]
        details: Details,
    },
    /// Rename a setlist.
    RenameSetlist { setlist: SetlistId, name: String },
    /// Every one of its details (old `STUDIO_SET_UPDATE`). A new event
    /// moves it there (the end of that show order, unless it recurs).
    SetDetails { setlist: SetlistId, details: Details },
    /// Those of its details that differ from `from` (as they were when it
    /// was changed) to `to`; the others stay as they are now, so what was
    /// changed elsewhere since is kept.
    ChangeDetails { setlist: SetlistId, from: Details, to: Details },
    /// Old `STUDIO_SET_DELETE`: its file goes, and its place in its event.
    DeleteSetlist { setlist: SetlistId },
    /// A copy, under a new id and name, started from it (in no event's
    /// show order: place it).
    DuplicateSetlist { setlist: SetlistId, id: SetlistId, name: String },
    /// Add `piece` at `at` (from 0; the end when not given). A song must
    /// be in the library; its title is filled in from there when empty
    /// (old `STUDIO_SET_SONG_ADD`).
    AddEntry {
        setlist: SetlistId,
        piece: Piece,
        #[serde(default)]
        at: Option<usize>,
    },
    /// Add a song by its title and where to hear it (`reference`, a link),
    /// whether or not the library has it: the library's when it has one of
    /// that title, else an entry shown by its title, which is the song once
    /// one of that title is made.
    AddReferenceSong {
        setlist: SetlistId,
        title: String,
        #[serde(default)]
        artist: Option<String>,
        #[serde(default)]
        reference: String,
        #[serde(default)]
        at: Option<usize>,
    },
    /// Old `STUDIO_SET_SONG_REMOVE`. The lineup forgets it: a hand-over at
    /// it is undecided again.
    RemoveEntry { setlist: SetlistId, entry: EntryId },
    /// Move an entry to place `to` (from 0) (old `STUDIO_SET_SONG_MOVE`,
    /// `SESSION_SONG_SET`'s `to`). Refused when it would put a seat's
    /// hand-overs out of order.
    MoveEntry { setlist: SetlistId, entry: EntryId, to: usize },
    /// Play a song entry in `key`; none goes back to the song's own (old
    /// `STUDIO_SET_SONG_KEY`).
    SetEntryKey {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        key: Option<Key>,
    },
    /// Play an arrangement of a song entry's song; none: as recorded.
    SetEntryArrangement {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        arrangement: Option<String>,
    },
    /// Play a song entry at `tempo` (BPM); none goes back to the song's own.
    SetEntryTempo {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        tempo: Option<f64>,
    },
    /// What's heard with the band on a song: the click, the guide, which
    /// tracks.
    SetEntryHears { setlist: SetlistId, entry: EntryId, hears: Hears },
    /// The rig `seat` plays a song on; none: what the song has.
    SetEntryRig {
        setlist: SetlistId,
        entry: EntryId,
        seat: people::SeatId,
        #[serde(default)]
        preset: Option<PresetRef>,
    },
    /// A song's lights: its own show, a generated one, by hand, none.
    SetEntryShow {
        setlist: SetlistId,
        entry: EntryId,
        show: ShowChoice,
    },
    /// What's projected on a song.
    SetEntryWords { setlist: SetlistId, entry: EntryId, words: Words },
    /// The guitars' capo on a song, by fret; 0: none.
    SetEntryCapo { setlist: SetlistId, entry: EntryId, capo: u8 },
    /// Bars counted before a song (0: none); not given: the song's own.
    SetEntryCountIn {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        bars: Option<u8>,
    },
    /// The stems muted or trimmed on a song, all of them: a layer over its
    /// own mix, which stays as it is.
    SetEntryStems {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        stems: Vec<StemMix>,
    },
    /// Which patches hardware is put on for this date, in place of the
    /// song's own: the whole list (empty: as the song has them).
    SetEntryPatches {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        patches: Vec<PatchOverride>,
    },
    /// What timecode sent from here says where the song starts on this date
    /// (`01:00:00:00`); none: the song's own time.
    SetEntryTimecode {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        timecode: Option<SongTimecode>,
    },
    /// The pad played under a song's end: a sound file, or a folder of them
    /// named by their keys; none: no pad.
    SetEntryPad {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        pad: Option<RelativePath>,
    },
    /// Album bounds in seconds, fades and following gap in ms, optional
    /// limiter settings in tenths of a dB and the recording code.
    SetEntryMaster {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        part: Option<Part>,
        album: AlbumTrack,
    },
    /// Write an entry's notes, in place of what they were.
    SetEntryNotes { setlist: SetlistId, entry: EntryId, notes: String },
    /// Old `SESSION_SONG_SET`'s `color`.
    SetEntryColour {
        setlist: SetlistId,
        entry: EntryId,
        #[serde(default)]
        colour: Option<u32>,
    },
    /// How the set goes on from an entry to the next.
    SetEntryTransition {
        setlist: SetlistId,
        entry: EntryId,
        transition: Transition,
    },
    /// Who's on a setlist: its whole lineup (seats, holders and hand-overs,
    /// song-only parts, monitors). Everyone must be one of the people.
    SetLineup { setlist: SetlistId, lineup: Lineup },
    /// Make event `event.id`, or change every field of it (old
    /// `STUDIO_SERIES_PUT` for a recurring one). Each setlist in its show
    /// order is linked to it (moved out of any other event's); one it no
    /// longer holds is unlinked.
    PutEvent { event: Event },
    /// Recurring event `event`'s occurrence on `date`: an event with id
    /// `<event>_<date>`, its name, times, venue, notes, monitors and crew
    /// from the recurring one, and an empty show order.
    CreateOccurrence { event: EventId, date: Date },
    /// The event goes; its setlists stay, in no event.
    RemoveEvent { event: EventId },
    /// Add `slot` to the show order at `at` (the end when not given).
    AddSlot {
        event: EventId,
        slot: Slot,
        #[serde(default)]
        at: Option<usize>,
    },
    /// Slot number `slot` (from 0) goes; its setlists stay, in no event.
    RemoveSlot { event: EventId, slot: usize },
    /// Put `setlist` in slot `slot` at `at` (the end of it when not given),
    /// out of wherever it was.
    PlaceSetlist {
        event: EventId,
        slot: usize,
        setlist: SetlistId,
        #[serde(default)]
        at: Option<usize>,
    },
    /// Take `setlist` out of its event.
    UnplaceSetlist { setlist: SetlistId },
    /// The event's crew: a lineup with no songs.
    SetCrew { event: EventId, crew: Lineup },
    /// Send the setlist as it is now: its next revision, kept as sent.
    /// `date` and `by` (a person) are when and who, when known; `note`
    /// goes with it ("Swapped the closer").
    PublishSetlist {
        setlist: SetlistId,
        #[serde(default)]
        note: String,
        #[serde(default)]
        by: Option<PersonKey>,
        #[serde(default)]
        date: Option<Date>,
    },
    /// Make person `person.key`, or change every field of them.
    PutPerson { person: Person },
    /// Refused while they're in a lineup or a team.
    RemovePerson { person: PersonKey },
    /// Make team `team.id`, or change every field of it.
    PutTeam { team: Team },
    /// Take a team away; its people stay.
    RemoveTeam { team: TeamId },
}

/// A set lit as one (#1149): the open song's rig, palettes and desk kept
/// the same across a setlist's songs. The engine's, as it writes the songs'
/// files: `setlist_lighting.*`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SetlistLighting {
    /// The open song's fixture types and patch, safety rules, palettes and
    /// desk into every other song of `setlist` whose session folder is
    /// here: written into each song's session text as the difference from
    /// what it holds, so the song takes it as one undo step when it next
    /// opens. Each song keeps its own lighting items, cue lists and
    /// library. Answers, per song, whether it changed, was already the
    /// same, or couldn't be written (and why).
    CopyToSet { setlist: SetlistId },
}

/// Why a setlist action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SetlistError {
    #[error(
        "check the album bounds, fades, trim (−96 to 0 dB) and gap or crossfade (0–600 s), drive (−12 to +24 dB), ceiling (−20 to 0 dBTP) and 12-character ISRC"
    )]
    InvalidMaster,
    #[error("`{id}` can't be an id: letters, digits, `-` and `_`, at most 64")]
    NotAnId { id: String },
    #[error("`{stem}` can't be a stem's mix: a name, once, trimmed −60 to 12 dB")]
    NotAStemMix { stem: String },
    #[error("`{track}` can't have that patch: a track's name and channel (1 to 16) once, a bank of 0 to 16383 and a program of 0 to 127")]
    NotAPatch { track: String },
    #[error("it needs a name")]
    NoName,
    #[error("there's no setlist `{setlist}`")]
    NoSuchSetlist { setlist: SetlistId },
    #[error("there's already a setlist `{setlist}`")]
    SetlistTaken { setlist: SetlistId },
    #[error("setlist `{setlist}` has no entry {entry}")]
    NoSuchEntry { setlist: SetlistId, entry: EntryId },
    #[error("the setlist has no entry {entry}")]
    NoSuchEntryHere { entry: EntryId },
    #[error("two entries are numbered {entry}")]
    RepeatedEntry { entry: EntryId },
    #[error("entry {entry} isn't a song")]
    NotASong { entry: EntryId },
    #[error("there's no song `{song}` in the library")]
    NoSuchSong { song: SongId },
    #[error("there's no event `{event}`")]
    NoSuchEvent { event: EventId },
    #[error("there's already an event `{event}`")]
    EventTaken { event: EventId },
    #[error("event `{event}` is itself a night of another show")]
    NestedOccurrence { event: EventId },
    #[error("a recurring event's meeting needs a date")]
    MeetingWithoutADate,
    #[error("a recurring event can't be an occurrence of another")]
    RecurringOccurrence,
    #[error("a recurring event has no show order: its occurrences do")]
    RecurringHasNoOrder,
    #[error("event `{event}` has no slot {slot}")]
    NoSuchSlot { event: EventId, slot: usize },
    #[error("setlist `{setlist}` is in the show order twice")]
    SetlistTwice { setlist: SetlistId },
    #[error("place {at} is past the end ({len} entries)")]
    PastTheEnd { at: usize, len: usize },
    #[error("{date:?} isn't a day")]
    NotADate { date: Date },
    #[error("{time:?} isn't a time of day")]
    NotATime { time: TimeOfDay },
    #[error("{day} isn't a weekday (0 for Sunday to 6)")]
    NotAWeekday { day: u8 },
    #[error("{colour:#x} isn't a colour (0xrrggbb)")]
    NotAColour { colour: u32 },
    #[error("there's no root {root}: a root is 0 (C) to 11 (B)")]
    NoSuchRoot { root: u8 },
    #[error("{bpm} isn't a tempo (above 0, at most 999 BPM)")]
    NotATempo { bpm: f64 },
    #[error("{seconds} isn't a length in seconds")]
    NotALength { seconds: f64 },
    #[error("an arrangement needs a name")]
    UnnamedArrangement,
    #[error("a capo goes on fret 1 to {CAPO_MAX} (0: none), not {fret}")]
    NotACapo { fret: u8 },
    #[error("a count-in is at most {COUNT_IN_MAX} bars, not {bars}")]
    NotACountIn { bars: u8 },
    #[error("name the tracks that play, or play none or all of them")]
    NoTracksNamed,
    #[error("seat `{seat}` has two rigs on one song")]
    RigTwice { seat: people::SeatId },
    #[error("seat `{seat}` number {number} is in the lineup twice: number them, or label one")]
    SeatTwice { seat: people::SeatId, number: u8 },
    #[error("seat `{seat}` number {number} changes hands out of running order: the first holder starts it, each next one later")]
    HandOverOutOfOrder { seat: people::SeatId, number: u8 },
    #[error("a crew has no songs: everyone on it from the start, one person a position")]
    NoSongsInACrew,
    #[error("`{person}` has a monitor but no position in the lineup")]
    NotInLineup { person: PersonKey },
    #[error("`{person}` is listed twice among the players")]
    PlayerTwice { person: PersonKey },
    #[error("`{monitor}` isn't one of the venue's monitors")]
    NoSuchMonitor { monitor: String },
    #[error("`{person}` is still in {by}: take them out first")]
    PersonInUse { person: PersonKey, by: String },
    #[error("there's no team `{team}`")]
    NoSuchTeam { team: TeamId },
    #[error("setlist `{setlist}` hasn't changed since it was last published")]
    NothingToPublish { setlist: SetlistId },
    #[error("setlist `{setlist}` has never been published")]
    NotPublished { setlist: SetlistId },
    #[error("setlist `{setlist}` has no revision {revision}")]
    NoSuchRevision { setlist: SetlistId, revision: u32 },
    /// The files couldn't be written (the store's): the words, and where.
    #[error("{path}: {why}")]
    Files { path: String, why: String },
    /// A set's lighting is copied from the song open, and none is.
    #[error("no song is open: open the song whose lighting the set takes")]
    NoSongOpen,
    /// A person's or a team's, and a song's below, each written as it
    /// writes itself (its own `error` word), so it reads back as itself.
    #[error(transparent)]
    #[serde(untagged)]
    People(#[from] people::PeopleError),
    #[error(transparent)]
    #[serde(untagged)]
    Song(#[from] SongError),
}

impl Setlists {
    pub fn from_parts(setlists: impl IntoIterator<Item = Setlist>, events: impl IntoIterator<Item = Event>) -> Setlists {
        Setlists {
            setlists: setlists.into_iter().map(|setlist| (setlist.id.clone(), setlist)).collect(),
            events: events.into_iter().map(|event| (event.id.clone(), event)).collect(),
            people: BTreeMap::new(),
            teams: BTreeMap::new(),
            orgs: BTreeMap::new(),
            published: BTreeMap::new(),
        }
    }

    /// The same, with these published revisions (each with its
    /// `published`; one whose setlist isn't here, or without a
    /// `published`, is left out), in revision order.
    pub fn with_revisions(mut self, revisions: impl IntoIterator<Item = Setlist>) -> Setlists {
        for revision in revisions {
            if revision.details.published.is_some() && self.setlists.contains_key(&revision.id) {
                self.published.entry(revision.id.clone()).or_default().push(revision);
            }
        }
        for kept in self.published.values_mut() {
            kept.sort_by_key(|one| one.details.published.as_ref().map(|p| p.revision));
            kept.dedup_by_key(|one| one.details.published.as_ref().map(|p| p.revision));
        }
        self
    }

    /// Setlist `id`'s published revisions, oldest first.
    pub fn revisions(&self, id: &SetlistId) -> &[Setlist] {
        self.published.get(id).map_or(&[], Vec::as_slice)
    }

    /// Setlist `id` as it was sent in `revision`; the last one when `None`.
    pub fn revision(&self, id: &SetlistId, revision: Option<u32>) -> Result<&Setlist, SetlistError> {
        self.setlist(id)?;
        let kept = self.revisions(id);
        match revision {
            None => kept.last().ok_or_else(|| SetlistError::NotPublished { setlist: id.clone() }),
            Some(n) => kept
                .iter()
                .find(|one| one.details.published.as_ref().is_some_and(|p| p.revision == n))
                .ok_or_else(|| SetlistError::NoSuchRevision {
                    setlist: id.clone(),
                    revision: n,
                }),
        }
    }

    /// Whether setlist `id` has changed since it was last published (or
    /// was never published).
    pub fn unpublished(&self, id: &SetlistId) -> bool {
        self.revisions(id).last() != self.setlists.get(id)
    }

    /// The same, with these people and teams.
    pub fn with_people(self, people: impl IntoIterator<Item = Person>, teams: impl IntoIterator<Item = Team>) -> Setlists {
        Setlists {
            people: people.into_iter().map(|person| (person.key.clone(), person)).collect(),
            teams: teams.into_iter().map(|team| (team.id.clone(), team)).collect(),
            ..self
        }
    }

    pub fn get(&self, id: &SetlistId) -> Option<&Setlist> {
        self.setlists.get(id)
    }

    /// Every setlist, by id.
    pub fn setlists(&self) -> impl Iterator<Item = &Setlist> {
        self.setlists.values()
    }

    /// Every event, recurring or not, by id.
    pub fn events(&self) -> impl Iterator<Item = &Event> {
        self.events.values()
    }

    pub fn event(&self, id: &EventId) -> Option<&Event> {
        self.events.get(id)
    }

    /// Every person, by key.
    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.people.values()
    }

    pub fn person(&self, key: &PersonKey) -> Option<&Person> {
        self.people.get(key)
    }

    /// Every team, by id.
    /// The same, with these organizations.
    pub fn with_orgs(self, orgs: impl IntoIterator<Item = Org>) -> Setlists {
        Setlists {
            orgs: orgs.into_iter().map(|org| (org.id.clone(), org)).collect(),
            ..self
        }
    }

    pub fn orgs(&self) -> impl Iterator<Item = &Org> {
        self.orgs.values()
    }

    /// The organization `event` is of: its own, else its series'.
    pub fn org_of(&self, event: &EventId) -> Option<&OrgId> {
        let event = self.events.get(event)?;
        event.org.as_ref().or_else(|| self.events.get(event.of.as_ref()?)?.org.as_ref())
    }

    pub fn teams(&self) -> impl Iterator<Item = &Team> {
        self.teams.values()
    }

    pub fn team(&self, id: &TeamId) -> Option<&Team> {
        self.teams.get(id)
    }

    /// The occurrences of event `id`: a recurring event's meetings, a show's
    /// nights (events and setlists), by id.
    pub fn occurrences(&self, id: &EventId) -> (Vec<&Event>, Vec<&Setlist>) {
        let events = self.events.values().filter(|event| event.of.as_ref() == Some(id)).collect();
        let setlists = self
            .setlists
            .values()
            .filter(|setlist| setlist.details.event.as_ref() == Some(id))
            .collect();
        (events, setlists)
    }

    fn setlist(&self, id: &SetlistId) -> Result<&Setlist, SetlistError> {
        self.setlists
            .get(id)
            .ok_or_else(|| SetlistError::NoSuchSetlist { setlist: id.clone() })
    }

    fn event_of(&self, id: &EventId) -> Result<&Event, SetlistError> {
        self.events.get(id).ok_or_else(|| SetlistError::NoSuchEvent { event: id.clone() })
    }

    /// The setlists after `action`, or why it's refused. `library` is where
    /// an added song must be.
    pub fn apply(&self, action: &SetlistAction, library: &Library) -> Result<Setlists, SetlistError> {
        let mut next = self.clone();
        match action {
            SetlistAction::CreateSetlist { id, name, details } => {
                let mut made = Setlist {
                    id: id.clone(),
                    name: name.clone(),
                    details: Details {
                        event: None,
                        published: None,
                        ..details.clone()
                    },
                    entries: Vec::new(),
                };
                if let Some(event) = &details.event {
                    let event = self.event_of(event)?;
                    if event.is_recurring() {
                        let date = details.date.ok_or(SetlistError::MeetingWithoutADate)?;
                        made = meeting(event, date, made);
                    }
                }
                if self.setlists.contains_key(&made.id) {
                    return Err(SetlistError::SetlistTaken { setlist: made.id });
                }
                let id = made.id.clone();
                next.put(made)?;
                next.move_to_event(&id, details.event.as_ref())?;
            }
            SetlistAction::RenameSetlist { setlist, name } => {
                let mut changed = self.setlist(setlist)?.clone();
                changed.name = name.clone();
                next.put(changed)?;
            }
            SetlistAction::ChangeDetails { setlist, from, to } => {
                let details = self.setlist(setlist)?.details.changed(from, to);
                return self.apply(
                    &SetlistAction::SetDetails {
                        setlist: setlist.clone(),
                        details,
                    },
                    library,
                );
            }
            SetlistAction::SetDetails { setlist, details } => {
                let mut changed = self.setlist(setlist)?.clone();
                let was = changed.details.event.clone();
                if let Some(event) = &details.event {
                    self.event_of(event)?;
                }
                let published = changed.details.published.clone();
                changed.details = Details {
                    event: was.clone(),
                    published,
                    ..details.clone()
                };
                next.put(changed)?;
                if details.event != was {
                    next.move_to_event(setlist, details.event.as_ref())?;
                }
            }
            SetlistAction::DeleteSetlist { setlist } => {
                self.setlist(setlist)?;
                next.move_to_event(setlist, None)?;
                next.setlists.remove(setlist);
                next.published.remove(setlist);
            }
            SetlistAction::DuplicateSetlist { setlist, id, name } => {
                let mut copy = self.setlist(setlist)?.clone();
                if self.setlists.contains_key(id) {
                    return Err(SetlistError::SetlistTaken { setlist: id.clone() });
                }
                copy.id = id.clone();
                copy.name = name.clone();
                copy.details.from = Some(setlist.clone());
                copy.details.published = None;
                // A meeting's copy is still a meeting; a set's isn't placed.
                let recurring = copy
                    .details
                    .event
                    .as_ref()
                    .and_then(|event| self.events.get(event))
                    .is_some_and(Event::is_recurring);
                if !recurring {
                    copy.details.event = None;
                }
                next.put(copy)?;
            }
            SetlistAction::AddEntry { setlist, piece, at } => {
                let mut changed = self.setlist(setlist)?.clone();
                let mut piece = piece.clone();
                if let Piece::Song {
                    song,
                    title,
                    artist,
                    arrangement,
                    ..
                } = &mut piece
                {
                    let placed = library.get(song).ok_or_else(|| SetlistError::NoSuchSong { song: song.clone() })?;
                    placed.song.session_of(arrangement.as_deref())?;
                    if title.trim().is_empty() {
                        title.clone_from(&placed.song.title);
                    }
                    if artist.as_deref().is_none_or(|artist| artist.trim().is_empty()) {
                        artist.clone_from(&placed.song.artist);
                    }
                }
                changed.insert(piece, *at)?;
                next.put(changed)?;
            }
            SetlistAction::AddReferenceSong {
                setlist,
                title,
                artist,
                reference,
                at,
            } => {
                let mut changed = self.setlist(setlist)?.clone();
                let title = title.trim();
                if title.is_empty() {
                    return Err(SetlistError::NoName);
                }
                // By title, never by the id it makes: an id has only a
                // title's ASCII letters, so two songs can make one.
                let here = library
                    .songs()
                    .map(|placed| &placed.song)
                    .find(|song| plan::same_title(&song.title, title));
                let given = artist
                    .as_deref()
                    .map(str::trim)
                    .filter(|artist| !artist.is_empty())
                    .map(String::from);
                let piece = Piece::Song {
                    song: here.map_or_else(|| plan::reference_id(title, library, &changed.entries), |song| song.id.clone()),
                    title: here.map_or_else(|| title.into(), |song| song.title.clone()),
                    artist: here.and_then(|song| song.artist.clone()).or(given),
                    arrangement: None,
                    key: None,
                    tempo: None,
                    part: None,
                    plan: SongPlan {
                        reference: reference.trim().into(),
                        ..SongPlan::default()
                    },
                };
                changed.insert(piece, *at)?;
                next.put(changed)?;
            }
            SetlistAction::RemoveEntry { setlist, entry } => {
                let mut changed = self.setlist(setlist)?.clone();
                let at = changed.place(*entry)?;
                changed.entries.remove(at);
                changed.details.lineup.forget_entry(*entry);
                next.put(changed)?;
            }
            SetlistAction::MoveEntry { setlist, entry, to } => {
                let mut changed = self.setlist(setlist)?.clone();
                let at = changed.place(*entry)?;
                let last = changed.entries.len() - 1;
                if *to > last {
                    return Err(SetlistError::PastTheEnd {
                        at: *to,
                        len: changed.entries.len(),
                    });
                }
                let moved = changed.entries.remove(at);
                changed.entries.insert(*to, moved);
                next.put(changed)?;
            }
            SetlistAction::SetEntryKey { setlist, entry, key } => {
                next.put(self.with_song_entry(setlist, *entry, |piece| {
                    if let Piece::Song { key: was, .. } = piece {
                        *was = *key;
                    }
                    Ok(())
                })?)?;
            }
            SetlistAction::SetEntryArrangement {
                setlist,
                entry,
                arrangement,
            } => {
                next.put(self.with_song_entry(setlist, *entry, |piece| {
                    if let Piece::Song {
                        song,
                        title,
                        arrangement: was,
                        ..
                    } = piece
                    {
                        // A song no longer in the library keeps what it had.
                        if let Some(placed) = library.get_or_titled(song, title) {
                            placed.song.session_of(arrangement.as_deref())?;
                        }
                        was.clone_from(arrangement);
                    }
                    Ok(())
                })?)?;
            }
            SetlistAction::SetEntryTempo { setlist, entry, tempo } => {
                next.put(self.with_song_entry(setlist, *entry, |piece| {
                    if let Piece::Song { tempo: was, .. } = piece {
                        *was = *tempo;
                    }
                    Ok(())
                })?)?;
            }
            SetlistAction::SetEntryHears { setlist, entry, hears } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.hears.clone_from(hears))?)?;
            }
            SetlistAction::SetEntryRig {
                setlist,
                entry,
                seat,
                preset,
            } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.set_rig(seat, preset.clone()))?)?;
            }
            SetlistAction::SetEntryShow { setlist, entry, show } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.show = *show)?)?;
            }
            SetlistAction::SetEntryWords { setlist, entry, words } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.words = *words)?)?;
            }
            SetlistAction::SetEntryCapo { setlist, entry, capo } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.capo = *capo)?)?;
            }
            SetlistAction::SetEntryCountIn { setlist, entry, bars } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.count_in = *bars)?)?;
            }
            SetlistAction::SetEntryStems { setlist, entry, stems } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.stems.clone_from(stems))?)?;
            }
            SetlistAction::SetEntryTimecode { setlist, entry, timecode } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.timecode = *timecode)?)?;
            }
            SetlistAction::SetEntryPatches { setlist, entry, patches } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.patches.clone_from(patches))?)?;
            }
            SetlistAction::SetEntryPad { setlist, entry, pad } => {
                next.put(self.with_plan(setlist, *entry, |plan| plan.pad.clone_from(pad))?)?;
            }
            SetlistAction::SetEntryMaster {
                setlist,
                entry,
                part,
                album,
            } => {
                if part.is_some_and(|p| !p.is_valid()) || !album.valid() {
                    return Err(SetlistError::InvalidMaster);
                }
                next.put(self.with_song_entry(setlist, *entry, |piece| {
                    if let Piece::Song { part: bounds, plan, .. } = piece {
                        *bounds = *part;
                        plan.album.clone_from(album);
                    }
                    Ok(())
                })?)?;
            }
            SetlistAction::SetEntryNotes { setlist, entry, notes } => {
                next.put(self.with_entry(setlist, *entry, |changed| changed.notes.clone_from(notes))?)?;
            }
            SetlistAction::SetEntryColour { setlist, entry, colour } => {
                next.put(self.with_entry(setlist, *entry, |changed| changed.colour = *colour)?)?;
            }
            SetlistAction::SetEntryTransition {
                setlist,
                entry,
                transition,
            } => {
                next.put(self.with_entry(setlist, *entry, |changed| changed.transition = *transition)?)?;
            }
            SetlistAction::SetLineup { setlist, lineup } => {
                let mut changed = self.setlist(setlist)?.clone();
                changed.details.lineup = lineup.clone();
                next.put(changed)?;
            }
            SetlistAction::PutEvent { event } => next.put_event(event.clone())?,
            SetlistAction::CreateOccurrence { event, date } => {
                let recurring = self.event_of(event)?;
                if recurring.of.is_some() {
                    return Err(SetlistError::NestedOccurrence { event: event.clone() });
                }
                let id = EventId(recurring.occurrence(*date));
                if self.events.contains_key(&id) {
                    return Err(SetlistError::EventTaken { event: id });
                }
                next.put_event(Event {
                    id,
                    date: Some(*date),
                    recurs: None,
                    of: Some(event.clone()),
                    order: Vec::new(),
                    ..recurring.clone()
                })?;
            }
            SetlistAction::RemoveEvent { event } => {
                self.event_of(event)?;
                next.events.remove(event);
                for setlist in next
                    .setlists
                    .values_mut()
                    .filter(|setlist| setlist.details.event.as_ref() == Some(event))
                {
                    setlist.details.event = None;
                }
                for occurrence in next.events.values_mut().filter(|other| other.of.as_ref() == Some(event)) {
                    occurrence.of = None;
                }
            }
            SetlistAction::AddSlot { event, slot, at } => {
                let mut changed = self.event_of(event)?.clone();
                let at = at.unwrap_or(changed.order.len());
                if at > changed.order.len() {
                    return Err(SetlistError::PastTheEnd {
                        at,
                        len: changed.order.len(),
                    });
                }
                changed.order.insert(at, slot.clone());
                next.put_event(changed)?;
            }
            SetlistAction::RemoveSlot { event, slot } => {
                let mut changed = self.event_of(event)?.clone();
                if *slot >= changed.order.len() {
                    return Err(SetlistError::NoSuchSlot {
                        event: event.clone(),
                        slot: *slot,
                    });
                }
                changed.order.remove(*slot);
                next.put_event(changed)?;
            }
            SetlistAction::PlaceSetlist { event, slot, setlist, at } => {
                self.setlist(setlist)?;
                next.move_to_event(setlist, None)?;
                let mut changed = next.event_of(event)?.clone();
                let items = &mut changed
                    .order
                    .get_mut(*slot)
                    .ok_or_else(|| SetlistError::NoSuchSlot {
                        event: event.clone(),
                        slot: *slot,
                    })?
                    .items;
                let at = at.unwrap_or(items.len());
                if at > items.len() {
                    return Err(SetlistError::PastTheEnd { at, len: items.len() });
                }
                items.insert(at, SlotItem::Set { setlist: setlist.clone() });
                next.put_event(changed)?;
            }
            SetlistAction::UnplaceSetlist { setlist } => {
                self.setlist(setlist)?;
                next.move_to_event(setlist, None)?;
            }
            SetlistAction::SetCrew { event, crew } => {
                let mut changed = self.event_of(event)?.clone();
                changed.crew = crew.clone();
                next.put_event(changed)?;
            }
            SetlistAction::PublishSetlist { setlist, note, by, date } => {
                let current = self.setlist(setlist)?;
                if let Some(by) = by.as_ref().filter(|by| !self.people.contains_key(*by)) {
                    return Err(people::PeopleError::NoSuchPerson { person: by.clone() }.into());
                }
                if let Some(date) = date.filter(|date| !date.is_valid()) {
                    return Err(SetlistError::NotADate { date });
                }
                let kept = self.revisions(setlist);
                if kept.last() == Some(current) {
                    return Err(SetlistError::NothingToPublish { setlist: setlist.clone() });
                }
                let revision = kept
                    .last()
                    .and_then(|last| last.details.published.as_ref())
                    .map_or(1, |last| last.revision + 1);
                let mut sent = current.clone();
                sent.details.published = Some(Published {
                    revision,
                    date: *date,
                    by: by.clone(),
                    note: note.clone(),
                });
                next.setlists.insert(setlist.clone(), sent.clone());
                next.published.entry(setlist.clone()).or_default().push(sent);
            }
            SetlistAction::PutPerson { person } => {
                person.check_among(self.people.values())?;
                next.people.insert(person.key.clone(), person.clone());
            }
            SetlistAction::RemovePerson { person } => {
                if !self.people.contains_key(person) {
                    return Err(people::PeopleError::NoSuchPerson { person: person.clone() }.into());
                }
                let on_a_team = || {
                    self.teams
                        .values()
                        .find(|team| team.member(person).is_some())
                        .map(|team| alloc::format!("team `{}`", team.id))
                };
                if let Some(by) = self.where_is(person).or_else(on_a_team) {
                    return Err(SetlistError::PersonInUse {
                        person: person.clone(),
                        by,
                    });
                }
                next.people.remove(person);
            }
            SetlistAction::PutTeam { team } => {
                team.check_change(self.teams.get(&team.id), |person| self.people.contains_key(person))?;
                next.teams.insert(team.id.clone(), team.clone());
            }
            SetlistAction::RemoveTeam { team } => {
                next.teams
                    .remove(team)
                    .ok_or_else(|| SetlistError::NoSuchTeam { team: team.clone() })?;
            }
        }
        Ok(next)
    }

    /// Where `person` is still named by a plan: a setlist's lineup, a crew.
    /// What the people's own store can't see (`people::Elsewhere`).
    pub fn where_is(&self, person: &PersonKey) -> Option<String> {
        let in_lineup = |lineup: &Lineup| lineup.people().contains(&person);
        if let Some(setlist) = self.setlists.values().find(|setlist| in_lineup(&setlist.details.lineup)) {
            return Some(alloc::format!("setlist `{}`", setlist.id));
        }
        self.events
            .values()
            .find(|event| in_lineup(&event.crew))
            .map(|event| alloc::format!("event `{}`'s crew", event.id))
    }

    /// The monitors a setlist's players may be given: its event's.
    fn monitors_for(&self, setlist: &Setlist) -> &[String] {
        setlist
            .details
            .event
            .as_ref()
            .and_then(|event| self.events.get(event))
            .map_or(&[], |event| event.monitors.as_slice())
    }

    /// Put a changed setlist back, once it's checked.
    fn put(&mut self, setlist: Setlist) -> Result<(), SetlistError> {
        setlist.check()?;
        setlist.details.lineup.check(
            Some(&setlist.entries),
            |person| self.people.contains_key(person),
            self.monitors_for(&setlist),
        )?;
        self.setlists.insert(setlist.id.clone(), setlist);
        Ok(())
    }

    /// Put a changed event back, once it's checked, its setlists linked to
    /// it (out of any other show order) and the ones it dropped unlinked.
    fn put_event(&mut self, event: Event) -> Result<(), SetlistError> {
        event.check()?;
        event.crew.check(None, |person| self.people.contains_key(person), &event.monitors)?;
        if let Some(of) = &event.of
            && self.event_of(of)?.of.is_some()
        {
            return Err(SetlistError::NestedOccurrence { event: of.clone() });
        }
        for setlist in event.setlists() {
            self.setlist(setlist)?;
        }
        let held: Vec<SetlistId> = event.setlists().cloned().collect();
        let others: Vec<EventId> = self.events.keys().filter(|id| **id != event.id).cloned().collect();
        for other in others {
            let mut changed = self.events[&other].clone();
            for setlist in &held {
                changed = changed.without(setlist);
            }
            self.events.insert(other, changed);
        }
        let id = event.id.clone();
        let recurring = event.is_recurring();
        self.events.insert(id.clone(), event);
        let ids: Vec<SetlistId> = self.setlists.keys().cloned().collect();
        for setlist in ids {
            let mut changed = self.setlists[&setlist].clone();
            let linked = changed.details.event.as_ref() == Some(&id);
            changed.details.event = match (held.contains(&setlist), linked) {
                (true, _) => Some(id.clone()),
                (false, true) if !recurring => None,
                (false, _) => changed.details.event,
            };
            // Re-checked: the monitors it may use are this event's now.
            self.put(changed)?;
        }
        Ok(())
    }

    /// Setlist `setlist` out of the show order it's in, then into event
    /// `to`: a meeting of it when it recurs, else at the end of its show
    /// order in a slot of its own (starting when the setlist does).
    fn move_to_event(&mut self, setlist: &SetlistId, to: Option<&EventId>) -> Result<(), SetlistError> {
        let holding: Vec<EventId> = self
            .events
            .values()
            .filter(|event| event.place_of(setlist).is_some())
            .map(|event| event.id.clone())
            .collect();
        for event in holding {
            let changed = self.events[&event].without(setlist);
            self.events.insert(event, changed);
        }
        let mut changed = self.setlist(setlist)?.clone();
        changed.details.event = to.cloned();
        self.put(changed.clone())?;
        let Some(to) = to else {
            return Ok(());
        };
        let mut event = self.event_of(to)?.clone();
        if event.is_recurring() {
            return Ok(());
        }
        event.order.push(Slot {
            starts: changed.details.starts,
            items: alloc::vec![SlotItem::Set { setlist: setlist.clone() }],
            ..Slot::default()
        });
        self.put_event(event)
    }

    fn with_entry(&self, setlist: &SetlistId, entry: EntryId, change: impl FnOnce(&mut Entry)) -> Result<Setlist, SetlistError> {
        let mut changed = self.setlist(setlist)?.clone();
        let at = changed.place(entry)?;
        change(&mut changed.entries[at]);
        Ok(changed)
    }

    fn with_plan(&self, setlist: &SetlistId, entry: EntryId, change: impl FnOnce(&mut SongPlan)) -> Result<Setlist, SetlistError> {
        self.with_song_entry(setlist, entry, |piece| {
            if let Piece::Song { plan, .. } = piece {
                change(plan);
            }
            Ok(())
        })
    }

    fn with_song_entry(
        &self,
        setlist: &SetlistId,
        entry: EntryId,
        change: impl FnOnce(&mut Piece) -> Result<(), SetlistError>,
    ) -> Result<Setlist, SetlistError> {
        let mut changed = self.setlist(setlist)?.clone();
        let at = changed.place(entry)?;
        let piece = &mut changed.entries[at].piece;
        if !matches!(piece, Piece::Song { .. }) {
            return Err(SetlistError::NotASong { entry });
        }
        change(piece)?;
        Ok(changed)
    }
}

/// A recurring event's meeting on `date`: its id, and what `made` doesn't
/// say taken from the event (old `STUDIO_SET_CREATE` with `series`).
fn meeting(event: &Event, date: Date, made: Setlist) -> Setlist {
    let Setlist {
        name, details, entries, ..
    } = made;
    let or = |given: String, from: &str| if given.trim().is_empty() { String::from(from) } else { given };
    let size = event.recurs.as_ref().map_or(0, |recurs| recurs.size);
    Setlist {
        id: SetlistId(event.occurrence(date)),
        name: or(name, &event.name),
        details: Details {
            starts: details.starts.or(event.starts),
            call: details.call.or(event.call),
            venue: or(details.venue, &event.venue.shown()),
            size: if details.size == 0 { size } else { details.size },
            colour: details.colour.or(event.colour),
            ..details
        },
        entries,
    }
}

// ── playing a setlist ───────────────────────────────────────────────────

/// Why a song entry can't be played here. Never an error that stops the
/// setlist loading: the entry is shown, and skipped when playing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "not_here", rename_all = "snake_case")]
pub enum NotHere {
    /// The library has no song with its id.
    NotInLibrary,
    /// The song has no session yet (old `= Title` lines).
    NoSession,
    /// Its session folder isn't on this disk (or can't be read): where it
    /// was looked for.
    Missing { folder: String },
    /// The entry's arrangement isn't one of the song's.
    NoSuchArrangement { name: String },
}

/// Where an entry's song is, on this machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Availability {
    /// Not a song: a section or an item.
    NotASong,
    /// Its session folder, as a path on this machine; its chart file,
    /// when it has one; its length in seconds, when the song says.
    Here {
        folder: String,
        #[serde(default)]
        chart: Option<String>,
        #[serde(default)]
        length: Option<f64>,
        /// The song's own key, for the entry's key to move from.
        #[serde(default)]
        key: Option<Key>,
    },
    NotHere(NotHere),
}

/// A setlist, every entry's song looked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub setlist: Setlist,
    /// One for each entry, in the same order.
    pub availability: Vec<Availability>,
}

impl Resolved {
    /// The song entries that can be played here, in order.
    pub fn playable(&self) -> Vec<EntryId> {
        self.setlist
            .entries
            .iter()
            .zip(&self.availability)
            .filter(|(_, availability)| matches!(availability, Availability::Here { .. }))
            .map(|(entry, _)| entry.id)
            .collect()
    }

    /// Entry `id`, and where its song is.
    pub fn find(&self, id: EntryId) -> Option<(&Entry, &Availability)> {
        self.setlist
            .entries
            .iter()
            .zip(&self.availability)
            .find(|(entry, _)| entry.id == id)
    }
}

/// How every song of the setlist is heard (old `SESSION_HEAR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Hearing {
    /// Each song as its session says: the multitracks.
    #[default]
    Stems,
    /// Reference mode: each song's reference tracks alone, heard even
    /// where the session mutes them; every other track's sound left out
    /// (not loaded, not streamed). The sessions aren't changed: switched
    /// back, each song is heard as it was. A song with no reference is
    /// heard as its session says.
    Reference,
    /// Reference mode with the guide: the references, and each song's
    /// guide tracks (its click, count-ins, spoken cues) and the metronome.
    ReferenceWithGuide,
}

impl Hearing {
    /// Reference mode, with the guide or without.
    pub fn is_reference(self) -> bool {
        matches!(self, Hearing::Reference | Hearing::ReferenceWithGuide)
    }

    /// The guide is heard with the references.
    pub fn guide(self) -> bool {
        self == Hearing::ReferenceWithGuide
    }
}

/// A setlist being played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Performance {
    pub setlist: SetlistId,
    /// The song entry loaded as the project.
    pub current: EntryId,
    /// Roll-on (old `SESSION_LIVE`): when the song playing ends, the next
    /// plays from the same frame. On when a setlist is first opened (a set
    /// plays through, gapless, unless someone turns it off); kept across
    /// reopening.
    pub live: bool,
    pub hearing: Hearing,
    /// The song entries that can be played here, in order: what next and
    /// previous step through.
    pub playable: Vec<EntryId>,
    /// The section played round and round until it's released: its region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vamping: Option<u64>,
    /// The move that's coming, before it lands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<QueuedMove>,
    /// The song's stems muted or trimmed tonight, kept with its entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stems: Vec<StemMix>,
    #[serde(default, skip_serializing_if = "Pad::is_default")]
    pub pad: Pad,
    /// How much faster than its tempo the song is played, percent (slower
    /// below 0), its pitch kept: till the next song.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub nudge_percent: f64,
}

fn is_zero(percent: &f64) -> bool {
    *percent == 0.0
}

/// The pad under the set.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Pad {
    /// It sounds, or fades out.
    pub on: bool,
    #[serde(default)]
    pub level_db: f64,
}

impl Pad {
    fn is_default(&self) -> bool {
        *self == Pad::default()
    }
}

/// The furthest a tempo is nudged either way, percent.
pub const MOST_NUDGE_PERCENT: f64 = 10.0;

/// A move within the song that lands on a bar line, till it does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMove {
    pub to: MoveTo,
    /// Where in the song playing it's made, seconds.
    pub lands_at: f64,
    /// Asked too near the place it was asked for: it lands a bar later.
    #[serde(default)]
    pub late: bool,
    /// Bars counted in before it lands.
    #[serde(default)]
    pub count_in: u8,
}

/// Where a queued move goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum MoveTo {
    /// The section whose region is `section`, from `start` (seconds).
    Section { section: u64, name: String, start: f64 },
    /// The song's end (the section skipped was its last).
    End { start: f64 },
    /// Stopped there, faded out over `fade_ms`.
    Stop { fade_ms: u32 },
}

/// When a move within the song is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Now,
    EndOfBar,
    #[default]
    EndOfSection,
}

/// When a set stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopWhen {
    #[default]
    Now,
    EndOfBar,
    EndOfSection,
    EndOfSong,
}

/// The longest a stop fades, milliseconds.
pub const MOST_FADE_MS: u32 = 30_000;

impl Performance {
    /// The playable entry after the current, if any.
    pub fn next(&self) -> Option<EntryId> {
        let at = self.playable.iter().position(|id| *id == self.current)?;
        self.playable.get(at + 1).copied()
    }

    pub fn previous(&self) -> Option<EntryId> {
        let at = self.playable.iter().position(|id| *id == self.current)?;
        at.checked_sub(1).map(|before| self.playable[before])
    }

    /// Whether `entry` was played before the current one.
    pub fn comes_before(&self, entry: EntryId) -> bool {
        self.playable.iter().take_while(|id| **id != self.current).any(|id| *id == entry)
    }

    /// The same performance once `resolved` (its setlist, changed or
    /// looked for again) is what's played: the current entry kept if it's
    /// still playable, else the one now after the nearest song that came
    /// before it, else the last. None when nothing is playable any more.
    pub fn follow(&self, resolved: &Resolved) -> Option<Performance> {
        let playable = resolved.playable();
        let current = if playable.contains(&self.current) {
            self.current
        } else {
            let was = self.playable.iter().position(|id| *id == self.current).unwrap_or(0);
            let before = self.playable[..was]
                .iter()
                .rev()
                .find_map(|id| playable.iter().position(|now| now == id));
            let after = before.map_or(0, |before| before + 1);
            playable.get(after).or_else(|| playable.last()).copied()?
        };
        Some(Performance {
            current,
            playable,
            setlist: resolved.setlist.id.clone(),
            ..self.clone()
        })
    }
}

/// What a person does while playing a setlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PerformAction {
    /// Open `setlist` in the engine, at entry `from` (its first playable
    /// song when not given): that song loaded as the project, the next
    /// queued (old `STUDIO_SESSION_OPEN`, `STUDIO_SET_PLAY`, `session_open`).
    OpenSetlist {
        setlist: SetlistId,
        #[serde(default)]
        from: Option<EntryId>,
    },
    /// Stop and close it (old `SESSION_CLOSE`).
    CloseSetlist,
    /// Play the current song from its start, as the set: with roll-on, or
    /// an entry's segue, each song hands over to the next on the sample it
    /// ends (old `STUDIO_SET_PLAY`, `STUDIO_PLAYBACK`).
    PlaySetlist,
    /// Stop the set: what was queued is called off.
    StopSetlist,
    /// Old `SESSION_SONG_NEXT`, `STUDIO_NEXT`.
    NextSong,
    /// Old `SESSION_SONG_PREV`, `STUDIO_PREVIOUS`.
    PreviousSong,
    /// Old `SESSION_SONG`'s `to`.
    GoToSong { entry: EntryId },
    /// Roll-on on or off (old `SESSION_LIVE`).
    SetLive { on: bool },
    /// Old `SESSION_HEAR`'s `by`.
    Hear { by: Hearing },
    /// Play the section now playing round and round, until released.
    VampSection,
    /// Leave the vamp at the section's end, and go on.
    ReleaseVamp,
    /// To the section whose region is `section`, from its first bar.
    JumpToSection {
        section: u64,
        #[serde(default)]
        when: When,
    },
    /// The section after the one now playing.
    NextSection {
        #[serde(default)]
        when: When,
    },
    /// The section before the one now playing.
    PreviousSection {
        #[serde(default)]
        when: When,
    },
    /// Play this section once more, then go on.
    RepeatSection,
    /// Leave out the section after this one.
    SkipSection,
    /// Stop the set on a bar line, faded out over `fade_ms` up to it (now:
    /// from now).
    StopSetAt {
        #[serde(default)]
        when: StopWhen,
        #[serde(default)]
        fade_ms: u32,
    },
    /// Count `bars` bars in before the move that's queued lands; stopped,
    /// play from `bars` bars before here, counted in.
    CountIn { bars: u8 },
    /// Call off the move that's queued.
    CancelQueued,
    /// Mute `stem` (a track of the song, or a folder of them) tonight, or
    /// let it be heard: kept with the setlist's entry, the song unchanged.
    SetStemMute { stem: String, muted: bool },
    /// Trim `stem` by `db` (−60 to 12) on top of its fader, tonight.
    SetStemLevel { stem: String, db: f64 },
    /// Every stem of the song as the song has it.
    ResetStems,
    /// Play the song's pad now, round and round, until it's stopped.
    StartPad,
    /// Fade the pad out.
    StopPad {
        #[serde(default)]
        fade_ms: u32,
    },
    /// How loud the pad is, dB (−60 to 12).
    SetPadLevel { db: f64 },
    /// Play the song `percent` faster (−10 to 10) from the next bar, its
    /// pitch kept: till the next song.
    NudgeTempo { percent: f64 },
    /// Back to the song's own tempo, from the next bar.
    ResetTempo,
}

/// Why a perform action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PerformError {
    #[error("no setlist is open")]
    NothingOpen,
    #[error("setlist `{setlist}` has no song that's here to play")]
    NothingToPlay { setlist: SetlistId },
    #[error("entry {entry} isn't a song")]
    NotASong { entry: EntryId },
    #[error("entry {entry}'s song isn't here: {why:?}")]
    NotHere { entry: EntryId, why: NotHere },
    #[error("there's no entry {entry}")]
    NoSuchEntry { entry: EntryId },
    #[error("that's the last song")]
    AtTheEnd,
    #[error("that's the first song")]
    AtTheStart,
    /// By its region; none: there's none where that asks for one.
    #[error("the song has no such section")]
    NoSuchSection {
        #[serde(default)]
        section: Option<u64>,
    },
    #[error("nothing is queued")]
    NothingQueued,
    #[error("no section is played round")]
    NotVamping,
    #[error("the set isn't playing")]
    NotPlaying,
    #[error("there's no bar before here to count in")]
    NoBarToCount,
    #[error("a fade of {fade_ms} ms is longer than {MOST_FADE_MS} ms")]
    FadeTooLong { fade_ms: u32 },
    #[error("a count of {bars} bars isn't 1 to {} bars", plan::COUNT_IN_MAX)]
    CountOutOfRange { bars: u8 },
    #[error("the song has no stem `{stem}`")]
    NoSuchStem { stem: String },
    #[error("{db} dB isn't −60 to 12 dB")]
    LevelOutOfRange { db: f64 },
    #[error("there's no pad for this song, or none playing")]
    NoPad,
    #[error("a nudge of {percent} % isn't −{MOST_NUDGE_PERCENT} to {MOST_NUDGE_PERCENT} %")]
    NudgeOutOfRange { percent: f64 },
    /// The engine couldn't load or play the song: its words.
    #[error("the engine couldn't load {folder}: {why}")]
    Stage { folder: String, why: String },
    /// The setlist's, written as it writes itself (its own `error` word),
    /// so it reads back as itself.
    #[error(transparent)]
    #[serde(untagged)]
    Setlist(#[from] SetlistError),
}

/// What's open: a performance, or nothing.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Stage {
    pub performance: Option<Performance>,
}

impl Stage {
    /// The stage after `action`, or why it's refused. Opening a setlist
    /// needs it `resolved` (the store's); nothing else looks at it.
    pub fn apply(&self, action: &PerformAction, resolved: Option<&Resolved>) -> Result<Stage, PerformError> {
        let open = || self.performance.clone().ok_or(PerformError::NothingOpen);
        let performance = match action {
            PerformAction::OpenSetlist { setlist, from } => {
                let resolved = resolved
                    .filter(|resolved| &resolved.setlist.id == setlist)
                    .ok_or_else(|| SetlistError::NoSuchSetlist { setlist: setlist.clone() })?;
                let playable = resolved.playable();
                let current = match from {
                    Some(entry) => playable_entry(resolved, *entry)?,
                    None => *playable
                        .first()
                        .ok_or_else(|| PerformError::NothingToPlay { setlist: setlist.clone() })?,
                };
                let was = self.performance.as_ref();
                Some(Performance {
                    setlist: setlist.clone(),
                    current,
                    live: was.is_none_or(|was| was.live),
                    // Reference mode when the setlist was saved in it, or
                    // the one before was in it (kept across reopening).
                    hearing: match (resolved.setlist.details.hear, was.map(|was| was.hearing)) {
                        (own, _) if own.is_reference() => own,
                        (_, Some(was)) if was.is_reference() => was,
                        _ => Hearing::Stems,
                    },
                    playable,
                    vamping: None,
                    queued: None,
                    stems: Vec::new(),
                    pad: was.map_or(Pad::default(), |was| was.pad),
                    nudge_percent: 0.0,
                })
            }
            PerformAction::CloseSetlist => {
                open()?;
                None
            }
            PerformAction::NextSong => {
                let was = open()?;
                Some(Performance {
                    current: was.next().ok_or(PerformError::AtTheEnd)?,
                    ..was
                })
            }
            PerformAction::PreviousSong => {
                let was = open()?;
                Some(Performance {
                    current: was.previous().ok_or(PerformError::AtTheStart)?,
                    ..was
                })
            }
            PerformAction::GoToSong { entry } => {
                let was = open()?;
                if !was.playable.contains(entry) {
                    return Err(match resolved.and_then(|resolved| resolved.find(*entry)) {
                        Some((_, Availability::NotASong)) => PerformError::NotASong { entry: *entry },
                        Some((_, Availability::NotHere(why))) => PerformError::NotHere {
                            entry: *entry,
                            why: why.clone(),
                        },
                        Some((_, Availability::Here { .. })) | None => PerformError::NoSuchEntry { entry: *entry },
                    });
                }
                Some(Performance { current: *entry, ..was })
            }
            PerformAction::PlaySetlist | PerformAction::StopSetlist => Some(open()?),
            // Where in the song they land is the performer's to say.
            PerformAction::VampSection
            | PerformAction::JumpToSection { .. }
            | PerformAction::NextSection { .. }
            | PerformAction::PreviousSection { .. }
            | PerformAction::RepeatSection
            | PerformAction::SkipSection => Some(open()?),
            PerformAction::ReleaseVamp => {
                let was = open()?;
                was.vamping.ok_or(PerformError::NotVamping)?;
                Some(was)
            }
            PerformAction::CancelQueued => {
                let was = open()?;
                was.queued.as_ref().ok_or(PerformError::NothingQueued)?;
                Some(Performance { queued: None, ..was })
            }
            PerformAction::StopSetAt { fade_ms, .. } if *fade_ms > MOST_FADE_MS => {
                return Err(PerformError::FadeTooLong { fade_ms: *fade_ms });
            }
            PerformAction::StopSetAt { .. } => Some(open()?),
            PerformAction::CountIn { bars } if !(1..=plan::COUNT_IN_MAX).contains(bars) => {
                return Err(PerformError::CountOutOfRange { bars: *bars });
            }
            PerformAction::CountIn { .. } => Some(open()?),
            PerformAction::StopPad { fade_ms } if *fade_ms > MOST_FADE_MS => {
                return Err(PerformError::FadeTooLong { fade_ms: *fade_ms });
            }
            PerformAction::StopPad { .. } => {
                let was = open()?;
                was.pad.on.then_some(()).ok_or(PerformError::NoPad)?;
                Some(was)
            }
            PerformAction::SetStemLevel { db, .. } | PerformAction::SetPadLevel { db } if !is_a_trim(*db) => {
                return Err(PerformError::LevelOutOfRange { db: *db });
            }
            PerformAction::SetPadLevel { db } => {
                let was = open()?;
                Some(Performance {
                    pad: Pad { level_db: *db, ..was.pad },
                    ..was
                })
            }
            // Which stems and which pad the song has is the performer's to say.
            PerformAction::SetStemMute { .. }
            | PerformAction::SetStemLevel { .. }
            | PerformAction::ResetStems
            | PerformAction::StartPad => Some(open()?),
            PerformAction::NudgeTempo { percent } if !(-MOST_NUDGE_PERCENT..=MOST_NUDGE_PERCENT).contains(percent) => {
                return Err(PerformError::NudgeOutOfRange { percent: *percent });
            }
            PerformAction::NudgeTempo { percent } => Some(Performance {
                nudge_percent: *percent,
                ..open()?
            }),
            PerformAction::ResetTempo => Some(Performance {
                nudge_percent: 0.0,
                ..open()?
            }),
            PerformAction::SetLive { on } => Some(Performance { live: *on, ..open()? }),
            PerformAction::Hear { by } => Some(Performance { hearing: *by, ..open()? }),
        };
        Ok(Stage { performance })
    }
}

fn is_a_trim(db: f64) -> bool {
    let (least, most) = (*TRIM_TENTHS_DB.start(), *TRIM_TENTHS_DB.end());
    (f64::from(least) / 10.0..=f64::from(most) / 10.0).contains(&db)
}

fn playable_entry(resolved: &Resolved, entry: EntryId) -> Result<EntryId, PerformError> {
    match resolved.find(entry) {
        None => Err(PerformError::NoSuchEntry { entry }),
        Some((_, Availability::NotASong)) => Err(PerformError::NotASong { entry }),
        Some((_, Availability::NotHere(why))) => Err(PerformError::NotHere { entry, why: why.clone() }),
        Some((_, Availability::Here { .. })) => Ok(entry),
    }
}

/// The song followed: the one open in the engine, where its session and
/// chart are (old `SESSION_FOLLOWED`: what the chart and the lighting
/// follow).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Followed {
    pub setlist: SetlistId,
    pub entry: EntryId,
    pub song: SongId,
    pub title: String,
    pub folder: String,
    #[serde(default)]
    pub chart: Option<String>,
    /// The key it's played in: the entry's, else the song's.
    #[serde(default)]
    pub key: Option<Key>,
    /// This date's other choices for it: what's heard, each seat's rig,
    /// its lights and words. Whoever serves each reads it here.
    #[serde(default, skip_serializing_if = "SongPlan::is_default")]
    pub plan: SongPlan,
}

/// A file under a root that didn't load: which, where in it, and why.
/// Shown beside what did load; never stops the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileProblem {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub why: String,
}

// ── the services ────────────────────────────────────────────────────────

/// The songs and setlists, kept somewhere (the files: `setlist-files`).
/// Every answer is as of now.
#[architect::service(fake)]
pub trait SetlistStore {
    /// Run a setlist action, by [`Setlists::apply`]'s rule.
    #[traced(name = "setlist action", record(action))]
    fn execute(&self, action: SetlistAction) -> Result<(), SetlistError>;

    /// Run a library action, by `Library::apply`'s rule.
    #[traced(name = "library action", record(action))]
    fn change_library(&self, action: song::LibraryAction) -> Result<(), SetlistError>;

    #[traced(skip)]
    fn setlists(&self) -> Setlists;

    #[traced(skip)]
    fn library(&self) -> Library;

    /// Setlist `id` with each entry's song looked for on this machine.
    fn resolve(&self, id: SetlistId) -> Result<Resolved, SetlistError>;

    /// What didn't load, and why.
    #[traced(skip)]
    fn problems(&self) -> Vec<FileProblem>;
}

/// A setlist played in the engine.
#[architect::service(fake)]
pub trait SetPerformer {
    /// Run a perform action, by [`Stage::apply`]'s rule.
    #[traced(name = "perform action", record(action))]
    fn perform(&self, action: PerformAction) -> Result<(), PerformError>;

    #[traced(skip)]
    fn performance(&self) -> Option<Performance>;

    /// The song open in the engine.
    #[traced(skip)]
    fn followed(&self) -> Option<Followed>;
}

/// The JSON Schema of [`SetlistAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SetlistAction)
}

/// The JSON Schema of [`PerformAction`].
pub fn perform_schema() -> schemars::Schema {
    schemars::schema_for!(PerformAction)
}

#[cfg(test)]
mod tests;
