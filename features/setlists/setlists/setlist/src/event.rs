//! Events: a dated occasion holding several setlists in a show order, its
//! crew and its tech notes; and recurring events, whose occurrences are
//! setlists (a one-set service) or events (a night of several sets).

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Date, ItemKind, Lineup, SetlistError, SetlistId, TimeOfDay, check_colour, check_times};

/// An event's id, written in its file: letters, digits, `-` and `_`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EventId(pub String);

impl core::fmt::Display for EventId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A venue's id: the name of its folder where venues are kept (its rig,
/// its patch, its rooms: `room138-cbu`). The venue owns those; an event
/// only names it. Letters, digits, `-` and `_`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct VenueId(pub String);

impl core::fmt::Display for VenueId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where an event is: the venue it names, when it's a known one, and
/// the name as it was written (shown where the venue's folder isn't).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct VenueRef {
    #[serde(default)]
    pub id: Option<VenueId>,
    #[serde(default)]
    pub name: String,
}

impl VenueRef {
    /// A venue known only by its name.
    pub fn named(name: &str) -> VenueRef {
        VenueRef {
            id: None,
            name: name.into(),
        }
    }

    /// Nothing set: no id and no name.
    pub fn is_empty(&self) -> bool {
        self.id.is_none() && self.name.trim().is_empty()
    }

    /// What to show: its name, else its id.
    pub fn shown(&self) -> String {
        match (&self.id, self.name.trim().is_empty()) {
            (Some(id), true) => id.0.clone(),
            _ => self.name.clone(),
        }
    }
}

/// How an event recurs (old `Series`): the weekdays it meets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Recurrence {
    /// 0 for Sunday, in order.
    pub days: Vec<u8>,
    /// How many songs a meeting's setlist wants (0: no count).
    #[serde(default)]
    pub size: u32,
}

/// What takes a place in a slot of the show order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SlotItem {
    /// A setlist: a band's set.
    Set { setlist: SetlistId },
    /// A set that's coming but has no setlist yet ("Band 2b").
    Open { name: String },
    /// Not a set: a switch over, an intermission, a speech.
    Item {
        item: ItemKind,
        title: String,
        #[serde(default)]
        length: Option<f64>,
    },
}

/// A stretch of the night: when, and what's in it, in order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Slot {
    #[serde(default)]
    pub starts: Option<TimeOfDay>,
    #[serde(default)]
    pub ends: Option<TimeOfDay>,
    #[serde(default)]
    pub items: Vec<SlotItem>,
    #[serde(default)]
    pub notes: String,
}

/// A dated occasion, or a recurring one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub id: EventId,
    pub name: String,
    #[serde(default)]
    pub date: Option<Date>,
    /// Doors open, crew and bands called, the show starts, the show ends.
    #[serde(default)]
    pub doors: Option<TimeOfDay>,
    #[serde(default)]
    pub call: Option<TimeOfDay>,
    #[serde(default)]
    pub starts: Option<TimeOfDay>,
    #[serde(default)]
    pub ends: Option<TimeOfDay>,
    /// The venue it's at: the venue owns its rig and rooms; this names it.
    #[serde(default)]
    pub venue: VenueRef,
    #[serde(default)]
    pub notes: String,
    /// For the crew: patching, changeovers, what to watch for.
    #[serde(default)]
    pub tech: String,
    /// The venue's monitor sends a player can be given (`IEM 1`, `AUX 1`,
    /// `Drums`, `Wedge`); empty: any label.
    #[serde(default)]
    pub monitors: Vec<String>,
    /// `0xrrggbb`.
    #[serde(default)]
    pub colour: Option<u32>,
    /// Set on a recurring event: its occurrences are its meetings.
    #[serde(default)]
    pub recurs: Option<Recurrence>,
    /// Set on an occurrence: the show it's one night of (a recurring
    /// event's meeting, a tour's date), never itself a night of another.
    #[serde(default)]
    pub of: Option<EventId>,
    /// The term a date is in (`FA26`, `SP27`): a class's run of dates
    /// ending in a show; empty: none. A series lists its dates by term.
    #[serde(default)]
    pub term: String,
    /// The organization it's of; a date is its series'. None: someone's own.
    #[serde(default)]
    pub org: Option<people::OrgId>,
    /// The night's crew: FOH, monitors, lights, stage, video.
    #[serde(default)]
    pub crew: Lineup,
    /// The show order.
    #[serde(default)]
    pub order: Vec<Slot>,
}

impl Event {
    /// An event with only an id and a name.
    pub fn named(id: &str, name: &str) -> Event {
        Event {
            id: EventId(id.into()),
            name: name.into(),
            date: None,
            doors: None,
            call: None,
            starts: None,
            ends: None,
            venue: VenueRef::default(),
            notes: String::new(),
            tech: String::new(),
            monitors: Vec::new(),
            colour: None,
            recurs: None,
            of: None,
            term: String::new(),
            org: None,
            crew: Lineup::default(),
            order: Vec::new(),
        }
    }

    pub fn is_recurring(&self) -> bool {
        self.recurs.is_some()
    }

    /// The id of its occurrence or meeting on `date` (old `meeting_id`:
    /// `<event>_<date>`), so two people planning the same day open one.
    pub fn occurrence(&self, date: Date) -> String {
        alloc::format!("{}_{:04}-{:02}-{:02}", self.id.0, date.year, date.month, date.day)
    }

    /// Every setlist in its show order, in order.
    pub fn setlists(&self) -> impl Iterator<Item = &SetlistId> {
        self.order.iter().flat_map(|slot| slot.items.iter()).filter_map(|item| match item {
            SlotItem::Set { setlist } => Some(setlist),
            SlotItem::Open { .. } | SlotItem::Item { .. } => None,
        })
    }

    /// The slot `setlist` is in, and its place in it.
    pub fn place_of(&self, setlist: &SetlistId) -> Option<(usize, usize)> {
        self.order.iter().enumerate().find_map(|(slot, s)| {
            s.items
                .iter()
                .position(|item| matches!(item, SlotItem::Set { setlist: here } if here == setlist))
                .map(|at| (slot, at))
        })
    }

    /// `setlist` out of the show order, where it was.
    pub fn without(&self, setlist: &SetlistId) -> Event {
        let mut out = self.clone();
        for slot in &mut out.order {
            slot.items
                .retain(|item| !matches!(item, SlotItem::Set { setlist: here } if here == setlist));
        }
        out
    }

    /// Whether its own fields hold what they may (the crew's people and the
    /// setlists it names are the collection's to check).
    pub fn check(&self) -> Result<(), SetlistError> {
        if !song::is_id(&self.id.0) {
            return Err(SetlistError::NotAnId { id: self.id.0.clone() });
        }
        if self.name.trim().is_empty() {
            return Err(SetlistError::NoName);
        }
        if let Some(date) = self.date
            && !date.is_valid()
        {
            return Err(SetlistError::NotADate { date });
        }
        check_times([self.doors, self.call, self.starts, self.ends])?;
        check_colour(self.colour)?;
        if let Some(VenueId(venue)) = &self.venue.id
            && !song::is_id(venue)
        {
            return Err(SetlistError::NotAnId { id: venue.clone() });
        }
        if let Some(recurs) = &self.recurs {
            if let Some(day) = recurs.days.iter().find(|day| **day > 6) {
                return Err(SetlistError::NotAWeekday { day: *day });
            }
            if self.of.is_some() {
                return Err(SetlistError::RecurringOccurrence);
            }
            if !self.order.is_empty() {
                return Err(SetlistError::RecurringHasNoOrder);
            }
        }
        for slot in &self.order {
            check_times([slot.starts, slot.ends])?;
            for item in &slot.items {
                match item {
                    SlotItem::Open { name } | SlotItem::Item { title: name, .. } if name.trim().is_empty() => {
                        return Err(SetlistError::NoName);
                    }
                    SlotItem::Item { length: Some(seconds), .. } if !(seconds.is_finite() && *seconds >= 0.0) => {
                        return Err(SetlistError::NotALength { seconds: *seconds });
                    }
                    SlotItem::Set { .. } | SlotItem::Open { .. } | SlotItem::Item { .. } => {}
                }
            }
        }
        let mut sets: Vec<&SetlistId> = self.setlists().collect();
        sets.sort_unstable();
        match sets.windows(2).find(|pair| pair[0] == pair[1]) {
            Some(pair) => Err(SetlistError::SetlistTwice { setlist: pair[0].clone() }),
            None => Ok(()),
        }
    }
}

/// Which view of an event a report gives (`read.get_event_report`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "report", rename_all = "snake_case")]
pub enum EventReport {
    /// The whole night: times, sets, who's in each, their songs.
    ShowOrder,
    /// Per band: name, what they play, their monitor, notes; hand-overs.
    TechSheet,
    /// Who's on what: the crew, and each set's band and vocals.
    Teams,
    /// One person's night: every set they're in, what they play, when.
    Schedule { person: people::PersonKey },
}
