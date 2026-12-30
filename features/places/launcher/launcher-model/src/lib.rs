//! What Home shows and what a press on it does, from plain values (#985,
//! the first slice): the projects opened lately ([`Recents`], one small
//! file of this person's on this device), the setlists in the setlists'
//! folder ([`setlist_cards`]), the name a new project takes
//! ([`next_free_name`]), a setlist's running order ([`running_order`]) and
//! each press ([`press`]).
//!
//! Where Home is ([`navigation::Where`]): a place, a stack of detail
//! pages over it, their tabs. Every press ([`press`]) gives where Home
//! goes next, or what the app does.
//!
//! Pure: the app reads the files and the setlist store, hands the values
//! here, and does what [`press`] says.

pub mod address;
pub mod auto;
pub mod busk;
pub mod console;
pub mod desk;
pub mod device_mode;
pub mod editing;
pub mod gesture;
pub mod ignition;
pub mod library_looks;
pub mod live_fx;
pub mod live_play;
pub mod loaded;
pub mod looks;
pub mod macros;
pub mod navigation;
pub mod phone_page;
pub mod plan_player;
pub mod talking;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_apps;
#[cfg(test)]
mod tests_console;
#[cfg(test)]
mod tests_editing;
#[cfg(test)]
mod tests_library;
#[cfg(test)]
mod tests_live;

use navigation::{More, Opened, Place, Tab, TabSet, Where};

use std::collections::BTreeMap;

use people::{OrgId, PersonKey};
use serde::{Deserialize, Serialize};
use setlist::{Availability, Date, EntryId, Event, EventId, Kind, Piece, Resolved, Setlist, SetlistId, Setlists, SlotItem, TimeOfDay};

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

    /// Each path as `now` says it is by now, one twice kept as the latest.
    #[must_use]
    pub fn moved(&self, now: impl Fn(&str) -> String) -> Recents {
        let mut recent: Vec<Recent> = Vec::new();
        for each in &self.recent {
            let path = now(&each.path);
            if recent.iter().all(|before| before.path != path) {
                recent.push(Recent { path, ..each.clone() });
            }
        }
        Recents { recent }
    }

    /// Each by what `title` calls the folder there; those called the same
    /// (each song's `Album`) with the folder they're in.
    #[must_use]
    pub fn titled(&self, title: impl Fn(&str) -> String) -> Recents {
        let titles: Vec<String> = self.recent.iter().map(|each| title(&each.path)).collect();
        let is_shared = |title: &String| titles.iter().filter(|other| *other == title).count() > 1;
        let recent = self.recent.iter().zip(&titles).map(|(each, title)| {
            let mut names = each.path.trim_end_matches('/').rsplit('/').map(str::trim);
            let title = match (names.next(), names.next()) {
                (Some(folder), Some(above)) if is_shared(title) && !above.is_empty() => format!("{above} · {folder}"),
                _ => title.clone(),
            };
            Recent { title, ..each.clone() }
        });
        Recents { recent: recent.collect() }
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
    /// Its date, when it has one.
    pub date: Option<Date>,
    /// When it starts, in words ("7:30"), when it says.
    pub starts: Option<String>,
    /// Studio work (an album, an EP): Sessions shows it, not Setlists.
    pub studio: bool,
    /// The show it's one of: a meeting of a recurring one, or a set of a
    /// night's order. Setlists lists it under its show, not alone.
    pub show: Option<EventId>,
    /// The event it names itself: its show, or the night of it it's in.
    pub night: Option<EventId>,
    /// The organization it's of (its series'); none: someone's own.
    pub org: Option<OrgId>,
    /// I'm in its lineup, or its date's crew ([`scope_cards`]).
    pub with_me: bool,
    /// Its own art (a poster, a photo), as an image URL: the app finds it.
    pub art: Option<String>,
}

/// A show as Setlists lists it: a name its setlists are grouped under. A
/// recurring one (a church's Sunday, a youth night) meets on its weekdays,
/// each meeting a setlist; any other (a recital, a jam, a tour) has one or
/// more nights, each an order of slots holding sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowCard {
    pub id: EventId,
    pub name: String,
    /// The weekdays it meets (0 Sunday), when it recurs.
    pub recurs: Option<Vec<u8>>,
    /// How many songs a meeting's setlist wants (0: no count).
    pub size: u32,
    /// Its first night's date, when it says.
    pub date: Option<Date>,
    pub venue: String,
    /// Its setlists, every night's, as places in [`Launcher::setlists`],
    /// soonest first.
    pub setlists: Vec<usize>,
    /// A show's nights, first first (none for a recurring one: its
    /// setlists are its meetings).
    pub nights: Vec<ShowNight>,
    /// Its art (a logo, a poster), as an image URL.
    pub art: Option<String>,
    /// The organization it's of; none: someone's own.
    pub org: Option<OrgId>,
    /// I'm scheduled in a date of it to come ([`scope_cards`]).
    pub with_me: bool,
}

/// An organization I run, as the sidebar offers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgCard {
    pub id: OrgId,
    pub name: String,
}

/// Who `person` (the config's: a person's key or name) is among the people.
pub fn me_in(setlists: &Setlists, person: Option<&str>) -> Option<PersonKey> {
    let person = person?.trim();
    setlists
        .people()
        .find(|known| known.key.0 == person || known.name.eq_ignore_ascii_case(person))
        .map(|known| known.key.clone())
}

/// Mark what `me` is scheduled in: a setlist whose lineup or date's crew
/// has me, and a series with such a setlist or date today or later. The
/// organizations I run, by name.
pub fn scope_cards(
    setlists: &Setlists,
    me: Option<&PersonKey>,
    today: Option<Date>,
    cards: &mut [SetlistCard],
    shows: &mut [ShowCard],
) -> Vec<OrgCard> {
    let Some(me) = me else { return Vec::new() };
    let crewed = |event: &EventId| setlists.event(event).is_some_and(|event| event.crew.people().contains(&me));
    let coming = |date: Option<Date>| match (date, today) {
        (Some(date), Some(today)) => days_of(date) >= days_of(today),
        _ => true,
    };
    for card in cards.iter_mut() {
        card.with_me =
            setlists.get(&card.id).is_some_and(|set| set.details.lineup.people().contains(&me)) || card.night.as_ref().is_some_and(crewed);
    }
    for show in shows.iter_mut() {
        show.with_me = cards
            .iter()
            .any(|card| card.show.as_ref() == Some(&show.id) && card.with_me && coming(card.date))
            || show.nights.iter().any(|night| coming(night.date) && crewed(&night.id));
    }
    let mut orgs: Vec<OrgCard> = setlists
        .orgs()
        .filter(|org| org.is_admin(me))
        .map(|org| OrgCard {
            id: org.id.clone(),
            name: org.name.clone(),
        })
        .collect();
    orgs.sort_by_key(|org| org.name.to_lowercase());
    orgs
}

impl Launcher {
    /// Who I am, as the config's `person` says (a person's key or name),
    /// and so what's mine: what I'm scheduled in, and the organizations I run.
    #[must_use]
    pub fn as_person(mut self, setlists: &Setlists, person: Option<&str>) -> Launcher {
        let me = me_in(setlists, person);
        self.orgs = scope_cards(setlists, me.as_ref(), self.today, &mut self.setlists, &mut self.shows);
        self.me = me.and_then(|key| setlists.people().find(|known| known.key == key).map(|known| known.name.clone()));
        self
    }
}

/// One night of a show: when, and its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowNight {
    pub id: EventId,
    pub date: Option<Date>,
    /// Its term (`FA26`), or empty.
    pub term: String,
    pub starts: Option<String>,
    pub venue: String,
    /// Each slot's time and what's in it.
    pub slots: Vec<ShowSlot>,
    /// The setlists for this night in no slot, as places in [`Launcher::setlists`].
    pub unplaced: Vec<usize>,
}

/// A stretch of a show's night.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowSlot {
    /// "18:30–19:00", or empty.
    pub when: String,
    pub items: Vec<SlotCard>,
}

/// What's in a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotCard {
    /// A setlist, at this place in [`Launcher::setlists`].
    Set(usize),
    /// A set coming with no setlist yet ("Band 2b").
    Open(String),
    /// Not a set: a switch over, an intermission.
    Item(String),
}

/// Every show in `setlists`, its setlists found among `cards` (as
/// [`setlist_cards`] made them); `art` a show's by its name. Recurring
/// shows first, by name; then one-offs by date.
pub fn show_cards(setlists: &Setlists, cards: &[SetlistCard], art: impl Fn(&str) -> Option<String>) -> Vec<ShowCard> {
    let mut shows: Vec<ShowCard> = setlists
        .events()
        .filter(|event| event.of.is_none())
        .map(|event| {
            let nights = nights_of(setlists, event)
                .into_iter()
                .map(|night| night_card(night, &event.venue.shown(), cards))
                .collect::<Vec<_>>();
            ShowCard {
                id: event.id.clone(),
                name: event.name.clone(),
                recurs: event.recurs.as_ref().map(|recurs| recurs.days.clone()),
                size: event.recurs.as_ref().map_or(0, |recurs| recurs.size),
                date: nights.iter().find_map(|night| night.date).or(event.date),
                venue: event.venue.shown(),
                setlists: cards
                    .iter()
                    .enumerate()
                    .filter(|(_, card)| card.show.as_ref() == Some(&event.id))
                    .map(|(n, _)| n)
                    .collect(),
                nights,
                art: art(&event.name),
                org: event.org.clone(),
                with_me: false,
            }
        })
        .collect();
    shows.sort_by(|a, b| {
        (a.recurs.is_none(), a.date.map(days_of), a.name.to_lowercase()).cmp(&(
            b.recurs.is_none(),
            b.date.map(days_of),
            b.name.to_lowercase(),
        ))
    });
    shows
}

/// The date of `nights` (first first) a series opens on: today's, else
/// the next, else the last. Without `today`, the last.
pub fn current_night(nights: &[ShowNight], today: Option<Date>) -> Option<usize> {
    today
        .and_then(|today| {
            nights
                .iter()
                .position(|night| night.date.is_some_and(|date| days_of(date) >= days_of(today)))
        })
        .or_else(|| nights.len().checked_sub(1))
}

impl ShowNight {
    /// Its setlists, as places in [`Launcher::setlists`]: those in its
    /// slots, in order, then the rest.
    pub fn setlists(&self) -> impl Iterator<Item = usize> + '_ {
        self.slots
            .iter()
            .flat_map(|slot| &slot.items)
            .filter_map(|item| match item {
                SlotCard::Set(at) => Some(*at),
                SlotCard::Open(_) | SlotCard::Item(_) => None,
            })
            .chain(self.unplaced.iter().copied())
    }

    /// How many sets are coming with no setlist yet.
    pub fn open(&self) -> usize {
        self.slots
            .iter()
            .flat_map(|slot| &slot.items)
            .filter(|item| matches!(item, SlotCard::Open(_)))
            .count()
    }
}

/// A show's nights, by date: its occurrences, and itself when it has an
/// order of its own or no occurrences. A recurring show has none.
fn nights_of<'a>(setlists: &'a Setlists, show: &'a Event) -> Vec<&'a Event> {
    if show.is_recurring() {
        return Vec::new();
    }
    let mut nights: Vec<&Event> = setlists.events().filter(|event| event.of.as_ref() == Some(&show.id)).collect();
    if nights.is_empty() || !show.order.is_empty() {
        nights.push(show);
    }
    nights.sort_by_key(|night| night.date.map(days_of));
    nights
}

/// `night` as a show's page lists it; `venue` its show's, where it names none.
fn night_card(night: &Event, venue: &str, cards: &[SetlistCard]) -> ShowNight {
    let at = |id: &SetlistId| cards.iter().position(|card| &card.id == id);
    let placed: Vec<&SetlistId> = night.setlists().collect();
    ShowNight {
        id: night.id.clone(),
        date: night.date,
        term: night.term.clone(),
        starts: time_words(night.starts),
        venue: Some(night.venue.shown())
            .filter(|own| !own.is_empty())
            .unwrap_or_else(|| venue.to_owned()),
        slots: night
            .order
            .iter()
            .map(|slot| ShowSlot {
                when: match (time_words(slot.starts), time_words(slot.ends)) {
                    (Some(from), Some(to)) => format!("{from}–{to}"),
                    (Some(from), None) => from,
                    _ => String::new(),
                },
                items: slot
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        SlotItem::Set { setlist } => at(setlist).map(SlotCard::Set),
                        SlotItem::Open { name } => Some(SlotCard::Open(name.clone())),
                        SlotItem::Item { title, .. } => Some(SlotCard::Item(title.clone())),
                    })
                    .collect(),
            })
            .collect(),
        unplaced: cards
            .iter()
            .enumerate()
            .filter(|(_, card)| card.night.as_ref() == Some(&night.id) && !placed.contains(&&card.id))
            .map(|(n, _)| n)
            .collect(),
    }
}

/// Days since 1970-01-01 of `date` (Howard Hinnant's `days_from_civil`).
pub fn days_of(date: Date) -> i64 {
    let (month, day) = (i64::from(date.month), i64::from(date.day));
    let year = i64::from(date.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

/// The date `days` after 1970-01-01 (`civil_from_days`).
pub fn date_of(days: i64) -> Date {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let of_cycle = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * of_cycle + of_cycle / 4 - of_cycle / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = of_cycle + era * 400 + i64::from(month <= 2);
    let narrow = |n: i64| u8::try_from(n).expect("a month or a day fits a byte");
    Date {
        year: u16::try_from(year).unwrap_or(u16::MAX),
        month: narrow(month),
        day: narrow(day),
    }
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Its day of the week's name.
pub fn weekday(date: Date) -> &'static str {
    // 1970-01-01 was a Thursday.
    WEEKDAYS[usize::try_from((days_of(date) + 4).rem_euclid(7)).expect("0 to 6")]
}

fn month_name(date: Date) -> &'static str {
    MONTHS[usize::from(date.month.clamp(1, 12) - 1)]
}

/// Today, as Home's title says it: "Tuesday, December 8".
pub fn day_words(date: Date) -> String {
    format!("{}, {} {}", weekday(date), month_name(date), date.day)
}

/// When `date` is, from `today`: "Today", "Tomorrow", its weekday within
/// the week, else "Mon Dec 14"; "Yesterday" and the short form behind.
pub fn when_words(date: Date, today: Date) -> String {
    match days_of(date) - days_of(today) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        2..=6 => weekday(date).to_owned(),
        _ => format!("{} {} {}", &weekday(date)[..3], &month_name(date)[..3], date.day),
    }
}

/// A kind of setlist in words.
pub fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Service => "Service",
        Kind::Rehearsal => "Rehearsal",
        Kind::Show => "Show",
        Kind::Studio => "Studio",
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
            date: set.details.date,
            starts: time_words(set.details.starts),
            studio: set.details.kind == Kind::Studio,
            // A night's set is listed under the show the night is of.
            show: set.details.event.as_ref().map(|event| {
                setlists
                    .event(event)
                    .and_then(|event| event.of.clone())
                    .unwrap_or_else(|| event.clone())
            }),
            night: set.details.event.clone(),
            org: set.details.event.as_ref().and_then(|event| setlists.org_of(event)).cloned(),
            with_me: false,
            art: None,
        })
        .collect()
}

/// One line of a setlist's running order.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub entry: EntryId,
    pub what: RowKind,
    pub title: String,
    /// What's said about it in this set.
    pub notes: String,
    /// It goes straight into the next.
    pub segue: bool,
    /// Its art, as an image URL (a song's own, from its folder), when it
    /// has some; a cover is generated where there's none.
    pub art: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowKind {
    /// A song: its number in the set, its key when the set or the song
    /// names one, its tempo (bpm) and length (seconds) when known, and its
    /// session folder when it's on this machine (only those load, and only
    /// those have a chart to show).
    Song {
        number: usize,
        /// Who it's by: the setlist entry's, else the library's song's.
        artist: Option<String>,
        key: Option<String>,
        tempo: Option<f64>,
        length: Option<f64>,
        folder: Option<String>,
    },
    /// A named run of the set (an act, an encore).
    Section,
    /// A break, a reading: not played. Its kind in words ("Reading") and
    /// its length (seconds), when it says.
    Item { kind: String, length: Option<f64> },
}

/// A length in seconds as m:ss (h:mm:ss from an hour).
pub fn length_words(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole % 3600 / 60, whole % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// A song row's line, as the prototype's: who it's by and how long it
/// runs ("Nights Out · 2:03"), each when known.
pub fn artist_and_length(artist: Option<&str>, length: Option<f64>) -> String {
    [artist.map(str::to_owned), length.map(length_words)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A song's tempo and length in words ("72 bpm · 3:45"), each when known.
pub fn tempo_and_length(tempo: Option<f64>, length: Option<f64>) -> String {
    let tempo = tempo.map(|bpm| format!("{} bpm", bpm.round()));
    [tempo, length.map(length_words)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A key's colour, round the circle of fifths: its root's place on it, 0
/// to 11 (C 0, G 1, D 2… F 11). None for a key that doesn't read.
pub fn key_place(key: &str) -> Option<u8> {
    const FIFTHS: [&str; 12] = ["C", "G", "D", "A", "E", "B", "F#", "Db", "Ab", "Eb", "Bb", "F"];
    let root = key.trim().trim_end_matches('m');
    let root = match root {
        "Gb" => "F#",
        "C#" => "Db",
        "G#" => "Ab",
        "D#" => "Eb",
        "A#" => "Bb",
        root => root,
    };
    FIFTHS.iter().position(|each| *each == root).and_then(|at| u8::try_from(at).ok())
}

impl RowKind {
    /// A song whose session is on this machine.
    pub fn is_here(&self) -> bool {
        matches!(self, RowKind::Song { folder: Some(_), .. })
    }
}

/// A setlist's running order, as the store resolved it, and what's said
/// about it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunningOrder {
    pub id: SetlistId,
    pub name: String,
    pub detail: String,
    /// Where, and when the band is called and it starts, in words
    /// ("Chapel · Call 6:15 · Starts 7:30"); empty when it says none.
    pub venue: String,
    pub notes: String,
    pub rows: Vec<Row>,
    /// A dedicated show (its kind is Show): Ignition's last tab is its
    /// Cues, not the Rig.
    pub cued: bool,
    /// Its kind in words ("Show"), date, place and times, how many songs it
    /// wants and its colour: the set page's head.
    pub facts: SetFacts,
    /// Who's on: the set's band and vocals, then its night's crew
    /// ([`teams`]; none until it's read with the people).
    pub teams: Vec<LineupRow>,
    /// Each song's lighting, by its entry: Ignition's Overview (none read
    /// for the other apps).
    pub lights: Vec<(EntryId, SongLights)>,
    /// Each song's rig, by its entry: Signal's Overview (none read for the
    /// other apps).
    pub rigs: Vec<(EntryId, SongRig)>,
}

/// A song's rig, as Signal's Overview says it: the profile its session's
/// Signal fx holds and that profile's patches, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongRig {
    /// Its session holds a rig: the profile's name and its patches' names.
    Rig { profile: String, patches: Vec<String> },
    /// No rig in its session: the rig loaded plays on as it is.
    NoRig,
}

impl SongRig {
    /// Its words on the song's row.
    pub fn words(&self) -> String {
        match self {
            SongRig::Rig { profile, patches } if patches.is_empty() => format!("Signal: {profile}"),
            SongRig::Rig { profile, patches } => format!("Signal: {profile} · {}", patches.join(", ")),
            SongRig::NoRig => "No rig in its session".to_owned(),
        }
    }

    /// Its kind in a word, for its chip and a script: rig, none.
    pub fn kind(&self) -> &'static str {
        match self {
            SongRig::Rig { .. } => "rig",
            SongRig::NoRig => "none",
        }
    }
}

/// A song's lighting, as Ignition's Overview says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongLights {
    /// It plays the show of this name, in its file (`Ignition/<name>.ignition`).
    Show { name: String },
    /// It names a show whose file isn't here.
    Missing { name: String },
    /// Its lighting is in its session, as before shows had files.
    InTheSession,
    /// No lighting at all.
    Dark,
}

impl SongLights {
    /// Its words on the song's row.
    pub fn words(&self) -> String {
        match self {
            SongLights::Show { name } => format!("Light show: {name}"),
            SongLights::Missing { name } => format!("Light show {name} missing"),
            SongLights::InTheSession => "Lighting in the session".to_owned(),
            SongLights::Dark => "No light show".to_owned(),
        }
    }

    /// Its kind in a word, for its chip and a script: show, missing,
    /// session, dark.
    pub fn kind(&self) -> &'static str {
        match self {
            SongLights::Show { .. } => "show",
            SongLights::Missing { .. } => "missing",
            SongLights::InTheSession => "session",
            SongLights::Dark => "dark",
        }
    }
}

/// One position of a lineup, as Teams shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineupRow {
    /// "Band" (the set's lineup) or "Crew" (its night's).
    pub group: &'static str,
    /// What it's called: "Guitar 2", "Vocals", "FOH".
    pub position: String,
    /// Who holds it, by name, in running order (empty: an open seat).
    pub people: Vec<String>,
    /// The songs it's played on, when not every song (0: all set).
    pub songs: usize,
    /// The first holder's monitor ("IEM 3"), when given.
    pub monitor: String,
}

/// Who's on in `set`: its lineup's positions, then its night's crew (in
/// `setlists`), each holder by name (else their key).
pub fn teams(set: &Setlist, setlists: &Setlists) -> Vec<LineupRow> {
    let named = |key: &PersonKey| setlists.person(key).map_or_else(|| key.0.clone(), |person| person.name.clone());
    let rows = |group: &'static str, lineup: &setlist::Lineup| -> Vec<LineupRow> {
        lineup
            .positions
            .iter()
            .map(|position| LineupRow {
                group,
                position: position.name(),
                people: position.holders.iter().map(|holder| named(&holder.person)).collect(),
                songs: position.songs.len(),
                monitor: position
                    .holders
                    .first()
                    .and_then(|holder| lineup.player(&holder.person))
                    .map(|player| player.monitor.clone())
                    .unwrap_or_default(),
            })
            .collect()
    };
    let crew = set
        .details
        .event
        .as_ref()
        .and_then(|event| setlists.event(event))
        .map(|event| rows("Crew", &event.crew))
        .unwrap_or_default();
    rows("Band", &set.details.lineup).into_iter().chain(crew).collect()
}

/// A setlist's facts as its page's head shows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetFacts {
    pub kind: String,
    pub date: Option<Date>,
    pub place: String,
    pub call: Option<String>,
    pub starts: Option<String>,
    /// How many songs it wants (0: no count).
    pub size: u32,
    /// Its colour as a hue (0–359), from its own colour or its name.
    pub hue: u32,
    /// Its art, as an image URL, when it has some (beside its file).
    pub art: Option<String>,
}

/// A hue from any text, the same every time (old Studio's `str_hue`).
pub fn text_hue(text: &str) -> u32 {
    text.chars().fold(7u32, |h, c| (h.wrapping_mul(31).wrapping_add(c as u32)) % 360)
}

/// The hue of `0xrrggbb`.
pub fn colour_hue(colour: u32) -> u32 {
    let (r, g, b) = (
        f64::from((colour >> 16) & 0xff) / 255.0,
        f64::from((colour >> 8) & 0xff) / 255.0,
        f64::from(colour & 0xff) / 255.0,
    );
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d <= f64::EPSILON {
        return 0;
    }
    let h = if (max - r).abs() < f64::EPSILON {
        ((g - b) / d).rem_euclid(6.0)
    } else if (max - g).abs() < f64::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0).round() as u32 % 360
}

pub fn item_words(kind: setlist::ItemKind) -> &'static str {
    match kind {
        setlist::ItemKind::Break => "Break",
        setlist::ItemKind::Reading => "Reading",
        setlist::ItemKind::Announcement => "Announcement",
        setlist::ItemKind::Prayer => "Prayer",
        setlist::ItemKind::Video => "Video",
        setlist::ItemKind::Changeover => "Changeover",
        setlist::ItemKind::Other => "Other",
    }
}

impl RunningOrder {
    /// A set of the one song `title`, which is no setlist here and whose
    /// session is on no disk of this device's.
    pub fn of_one(id: SetlistId, name: String, title: String) -> RunningOrder {
        RunningOrder {
            id,
            name,
            detail: String::new(),
            venue: String::new(),
            notes: String::new(),
            cued: false,
            rows: vec![Row {
                entry: EntryId(0),
                what: RowKind::Song {
                    number: 1,
                    artist: None,
                    key: None,
                    tempo: None,
                    // Not said: the set doesn't end it.
                    length: None,
                    folder: None,
                },
                title,
                notes: String::new(),
                segue: false,
                art: None,
            }],
            facts: SetFacts::default(),
            teams: Vec::new(),
            lights: Vec::new(),
            rigs: Vec::new(),
        }
    }

    /// Song `entry`'s lighting, when it's been read.
    pub fn lights_of(&self, entry: EntryId) -> Option<&SongLights> {
        self.lights.iter().find(|(each, _)| *each == entry).map(|(_, lights)| lights)
    }

    /// Its songs, in order.
    pub fn songs(&self) -> Vec<&Row> {
        self.rows.iter().filter(|row| matches!(row.what, RowKind::Song { .. })).collect()
    }
}

fn time_words(time: Option<TimeOfDay>) -> Option<String> {
    time.map(|time| format!("{}:{:02}", time.hour, time.minute))
}

/// The running order of `resolved`: songs numbered in order, each by its
/// entry's artist, else its song's in `library`.
pub fn running_order(resolved: &Resolved, library: &song::Library) -> RunningOrder {
    let set = &resolved.setlist;
    let mut number = 0;
    let rows = set
        .entries
        .iter()
        .zip(&resolved.availability)
        .map(|(entry, available)| {
            let (what, title) = match &entry.piece {
                Piece::Song {
                    song,
                    title,
                    artist,
                    key,
                    tempo,
                    ..
                } => {
                    number += 1;
                    let (folder, found, length) = match available {
                        Availability::Here { folder, key, length, .. } => (Some(folder.clone()), *key, *length),
                        Availability::NotHere(_) | Availability::NotASong => (None, None, None),
                    };
                    let key = (*key)
                        .or(found)
                        .map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" }));
                    let artist = artist
                        .clone()
                        .or_else(|| library.get_or_titled(song, title).and_then(|placed| placed.song.artist.clone()))
                        .filter(|artist| !artist.trim().is_empty());
                    let what = RowKind::Song {
                        number,
                        artist,
                        key,
                        tempo: *tempo,
                        length,
                        folder,
                    };
                    (what, title.clone())
                }
                Piece::Section { name } => (RowKind::Section, name.clone()),
                Piece::Item { item, title, length } => (
                    RowKind::Item {
                        kind: item_words(*item).to_owned(),
                        length: *length,
                    },
                    title.clone(),
                ),
            };
            Row {
                entry: entry.id,
                what,
                title,
                notes: entry.notes.trim().to_owned(),
                segue: entry.transition == setlist::Transition::Segue,
                art: None,
            }
        })
        .collect();
    let details = &set.details;
    let venue = [
        Some(details.venue.trim().to_owned()).filter(|venue| !venue.is_empty()),
        time_words(details.call).map(|call| format!("Call {call}")),
        time_words(details.starts).map(|starts| format!("Starts {starts}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    RunningOrder {
        id: set.id.clone(),
        name: set.name.clone(),
        detail: detail_of(set),
        venue,
        notes: details.notes.trim().to_owned(),
        rows,
        cued: details.kind == Kind::Show,
        facts: SetFacts {
            kind: kind_words(details.kind).to_owned(),
            date: details.date,
            place: details.venue.trim().to_owned(),
            call: time_words(details.call),
            starts: time_words(details.starts),
            size: details.size,
            hue: details.colour.map_or_else(|| text_hue(&set.name), colour_hue),
            art: None,
        },
        teams: Vec::new(),
        lights: Vec::new(),
        rigs: Vec::new(),
    }
}

/// Where a session can be opened on another device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnDevice {
    pub key: String,
    pub name: String,
    pub project: u64,
    pub online: bool,
    pub opening: bool,
    pub open: bool,
}

/// A session as Sessions lists it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionCard {
    /// Display names below Songs, excluding the song itself. Never a file locator.
    pub folders: Vec<String>,
    pub album_position: Option<usize>,
    pub song_id: Option<String>,
    pub revision: Option<u64>,
    pub copies: Vec<OnDevice>,
    /// None for a session on this device.
    pub device: Option<OnDevice>,
    pub path: String,
    pub title: String,
    /// When it was last saved (ms since 1970).
    pub saved: i64,
    pub artist: Option<String>,
    /// Its own tags and those the sets it's in give it (a show's `live`,
    /// studio work's `studio` and the record's name), lowercase, once each.
    pub tags: Vec<String>,
    pub stage: Option<song::Stage>,
    pub length: Option<f64>,
    /// Its key in words ("Db", "F#m").
    pub key: Option<String>,
    /// Its art (a `data:` URL), when it has some.
    pub art: Option<String>,
    /// The sets that play it (shows, services, rehearsals), by name, in
    /// the setlists' order; studio work is in its tags.
    pub sets: Vec<String>,
}

impl SessionCard {
    /// A stable key for a standalone session, without putting its path in a URL.
    pub fn single_id(&self) -> SetlistId {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        self.path.hash(&mut hash);
        SetlistId(format!("session-{}", hash.finish()))
    }

    pub fn single(&self) -> RunningOrder {
        let mut order = RunningOrder::of_one(self.single_id(), self.title.clone(), self.title.clone());
        if let RowKind::Song { folder, .. } = &mut order.rows[0].what {
            *folder = Some(self.path.clone());
        }
        order
    }
}

/// Local entries keep their indices, for the launcher's local presses.
/// A reachable copy wins over an offline one, but never over a local song.
pub fn together(mut local: Vec<SessionCard>, elsewhere: &[SessionCard]) -> Vec<SessionCard> {
    let mut remote: Vec<_> = elsewhere.iter().collect();
    remote.sort_by_key(|row| row.device.as_ref().is_none_or(|device| !device.online));
    for row in remote {
        let Some(device) = &row.device else { continue };
        let same = row
            .song_id
            .as_ref()
            .and_then(|id| local.iter_mut().find(|card| card.song_id.as_ref() == Some(id)));
        if let Some(card) = same {
            if card.revision.zip(row.revision).is_some_and(|(here, there)| here != there) {
                card.copies.push(device.clone());
            }
        } else {
            local.push(row.clone());
        }
    }
    local
}

/// Studio work as Sessions shows it: an album, an EP, a single being made.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecordCard {
    /// Its place in [`Home::setlists`]: what a press opens.
    pub at: usize,
    pub name: String,
    pub tracks: usize,
    /// How many of its tracks are at each stage, in stage order (stages
    /// with none left out); tracks with no stage aren't counted.
    pub stages: Vec<(song::Stage, usize)>,
    pub art: Option<String>,
}

/// The ancestors of a song, relative to the library.
pub fn parent_names(relative: &str) -> Vec<String> {
    let mut names: Vec<_> = relative.split('/').filter(|name| !name.is_empty()).map(String::from).collect();
    names.pop();
    names
}

/// A folder displayed once even if its songs come from several devices.
#[derive(Default)]
pub struct SessionFolder {
    pub count: usize,
    pub local: bool,
    pub art: Option<String>,
}

pub fn folders_under<'a>(cards: impl Iterator<Item = &'a SessionCard>, path: &[String]) -> BTreeMap<String, SessionFolder> {
    let mut rows = BTreeMap::<String, SessionFolder>::new();
    for card in cards {
        if let Some(name) = card.folders.strip_prefix(path).and_then(|rest| rest.first()) {
            let row = rows.entry(name.clone()).or_default();
            row.count += 1;
            row.local |= card.device.is_none();
            if row.art.is_none() {
                row.art.clone_from(&card.art);
            }
        }
    }
    rows
}

/// Every song of `library` with a session, as Sessions lists it, its tags
/// with those `setlists` give it: a show, a service or a rehearsal gives
/// `live`; studio work gives `studio` and its own name. `root` is the
/// songs' folder; `saved` and `art` read a session folder's last save and
/// art (the app's, from the disk). By title. A set's song is the
/// library's by id, else by title (any case): a set names a song by its
/// session's id where the library knows it by its folder.
pub fn library_sessions(
    library: &song::Library,
    setlists: &Setlists,
    root: &str,
    saved: impl Fn(&str) -> i64,
    art: impl Fn(&str) -> Option<String>,
) -> Vec<SessionCard> {
    let titled: BTreeMap<String, &song::SongId> = library
        .songs()
        .map(|placed| (placed.song.title.to_lowercase(), &placed.song.id))
        .collect();
    let mut positions = BTreeMap::new();
    let mut given: BTreeMap<song::SongId, Vec<String>> = BTreeMap::new();
    let mut played: BTreeMap<song::SongId, Vec<String>> = BTreeMap::new();
    for set in setlists.setlists() {
        let tags: Vec<String> = match set.details.kind {
            Kind::Studio => ["studio".to_owned()].into_iter().chain(song::tag(&set.name)).collect(),
            Kind::Template => Vec::new(),
            Kind::Service | Kind::Rehearsal | Kind::Show => vec!["live".to_owned()],
        };
        let live = matches!(set.details.kind, Kind::Service | Kind::Rehearsal | Kind::Show);
        for (position, entry) in set.entries.iter().enumerate() {
            if let Piece::Song { song, title, .. } = &entry.piece {
                let song = match library.get(song) {
                    Some(_) => song.clone(),
                    None => match titled.get(&title.to_lowercase()) {
                        Some(id) => (*id).clone(),
                        None => continue,
                    },
                };
                if set.details.kind == Kind::Studio {
                    positions.insert((song.clone(), set.name.to_lowercase()), position);
                }
                given.entry(song.clone()).or_default().extend(tags.iter().cloned());
                let sets = played.entry(song).or_default();
                if live && !sets.contains(&set.name) {
                    sets.push(set.name.clone());
                }
            }
        }
    }
    let mut cards: Vec<SessionCard> = library
        .songs()
        .filter_map(|placed| {
            let folder = placed.session_folder(None).ok().flatten()?;
            let path = format!("{}/{}", root.trim_end_matches('/'), folder.as_str());
            let mut tags: Vec<String> = Vec::new();
            for tag in placed
                .song
                .tags
                .iter()
                .cloned()
                .chain(given.get(&placed.song.id).into_iter().flatten().cloned())
            {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
            let song_dir = format!("{}/{}", root.trim_end_matches('/'), placed.folder.as_str());
            let folders = parent_names(placed.folder.as_str());
            let album_position = folders
                .last()
                .and_then(|name| positions.get(&(placed.song.id.clone(), name.to_lowercase())).copied());
            Some(SessionCard {
                folders,
                album_position,
                device: None,
                song_id: None,
                revision: None,
                copies: Vec::new(),
                saved: saved(&path),
                art: art(&song_dir),
                title: placed.song.title.clone(),
                artist: placed.song.artist.clone().filter(|artist| !artist.trim().is_empty()),
                tags,
                stage: placed.song.stage,
                length: placed.song.length,
                key: placed
                    .song
                    .key
                    .map(|key| format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })),
                sets: played.get(&placed.song.id).cloned().unwrap_or_default(),
                path,
            })
        })
        .collect();
    cards.sort_by_key(|a| a.title.to_lowercase());
    cards
}

/// The studio work among `cards` (Home's setlists, in order), each with
/// its tracks' stages from `library`; `art` reads a setlist's art by name.
pub fn record_cards(
    cards: &[SetlistCard],
    setlists: &Setlists,
    library: &song::Library,
    art: impl Fn(&str) -> Option<String>,
) -> Vec<RecordCard> {
    cards
        .iter()
        .enumerate()
        .filter(|(_, card)| card.studio)
        .filter_map(|(at, card)| {
            let set = setlists.get(&card.id)?;
            let songs: Vec<&song::SongId> = set
                .entries
                .iter()
                .filter_map(|entry| match &entry.piece {
                    Piece::Song { song, .. } => Some(song),
                    _ => None,
                })
                .collect();
            let stages = song::Stage::ALL
                .into_iter()
                .map(|stage| {
                    (
                        stage,
                        songs
                            .iter()
                            .filter(|id| library.get(id).and_then(|placed| placed.song.stage) == Some(stage))
                            .count(),
                    )
                })
                .filter(|(_, n)| *n > 0)
                .collect();
            Some(RecordCard {
                at,
                name: card.name.clone(),
                tracks: songs.len(),
                stages,
                art: art(&card.name),
            })
        })
        .collect()
}

/// Every tag among `cards`, the most used first, then by name.
pub fn all_tags(cards: &[SessionCard]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for card in cards {
        for tag in &card.tags {
            *counts.entry(tag.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<(String, usize)> = counts.into_iter().map(|(tag, n)| (tag.to_owned(), n)).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

/// The cards with every tag of `tags` and `search` (any case) in their
/// title, artist or tags.
pub fn filter_sessions<'c>(cards: &'c [SessionCard], tags: &[String], search: &str) -> Vec<(usize, &'c SessionCard)> {
    let search = search.trim().to_lowercase();
    cards
        .iter()
        .enumerate()
        .filter(|(_, card)| tags.iter().all(|tag| card.tags.contains(tag)))
        .filter(|(_, card)| {
            search.is_empty()
                || card.title.to_lowercase().contains(&search)
                || card.artist.as_deref().is_some_and(|artist| artist.to_lowercase().contains(&search))
                || card.tags.iter().any(|tag| tag.contains(&search))
        })
        .collect()
}

/// The session folders `found` (path, name, last saved), the latest saved
/// first, then by name.
pub fn session_cards(found: impl IntoIterator<Item = (String, String, i64)>) -> Vec<SessionCard> {
    let mut cards: Vec<SessionCard> = found
        .into_iter()
        .map(|(path, title, saved)| SessionCard {
            path,
            title,
            saved,
            ..SessionCard::default()
        })
        .collect();
    cards.sort_by(|a, b| {
        b.saved
            .cmp(&a.saved)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    cards
}

/// What a session's files say about it, read without opening it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionFacts {
    pub title: String,
    pub path: String,
    /// Its tracks, by name, in order.
    pub tracks: Vec<String>,
    /// Its key and tempo in words, when it says.
    pub key: Option<String>,
    pub tempo: Option<String>,
    /// Its chart's sections, in order.
    pub sections: Vec<String>,
    /// Whether its chart has lyrics.
    pub lyrics: bool,
    /// Why it didn't read, when it didn't.
    pub unread: Option<String>,
}

/// The rigs and presets, as Signal lists them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SignalList {
    /// The chain presets: a whole rig each.
    pub rigs: Vec<String>,
    /// The other presets, each with its level ("Block", "Module", "Layer").
    pub presets: Vec<(String, &'static str)>,
    /// Where they're kept.
    pub folder: String,
}

/// One song of a set as its Chart and Lyrics show it, read from its
/// session's file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SongSheet {
    /// Its place in the set, from 1, and how many songs the set has.
    pub number: usize,
    pub of: usize,
    pub title: String,
    pub key: Option<String>,
    pub tempo: Option<f64>,
    /// Its chart's sections and how many bars each lasts.
    pub sections: Vec<(String, usize)>,
}

impl SongSheet {
    /// Its key and tempo in words ("Ab · 63 bpm").
    pub fn key_and_tempo(&self) -> String {
        let tempo = self.tempo.map(|bpm| format!("{} bpm", bpm.round()));
        [self.key.clone(), tempo].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }
}

/// A section's name short enough for the progress bar: "Verse 1" V1,
/// "Chorus" C, "Bridge" B, "Intro" In, "Outro" Out, "Pre-Chorus" PC;
/// anything else its first three letters.
pub fn section_short(name: &str) -> String {
    let name = name.trim();
    let (word, number) = name
        .rsplit_once(' ')
        .filter(|(_, n)| n.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or((name, ""));
    let short = match word.to_lowercase().as_str() {
        "verse" => "V".to_owned(),
        "chorus" => "C".to_owned(),
        "bridge" => "B".to_owned(),
        "intro" => "In".to_owned(),
        "outro" | "ending" => "Out".to_owned(),
        "pre-chorus" | "prechorus" | "pre chorus" => "PC".to_owned(),
        "tag" => "Tag".to_owned(),
        "instrumental" => "Inst".to_owned(),
        _ => word.chars().take(3).collect(),
    };
    format!("{short}{number}")
}

/// A section's colour, by its kind: 0 intro and outro, 1 verse, 2 chorus,
/// 3 bridge, 4 pre-chorus, 5 anything else.
pub fn section_colour(name: &str) -> u8 {
    let word = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    match word.as_str() {
        "intro" | "outro" | "ending" => 0,
        "verse" => 1,
        "chorus" => 2,
        "bridge" => 3,
        "pre-chorus" | "prechorus" | "pre" => 4,
        _ => 5,
    }
}

/// What Home shows now, every place's list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Launcher {
    pub recent: Vec<Recent>,
    pub setlists: Vec<SetlistCard>,
    /// The shows the setlists are grouped under ([`show_cards`]).
    pub shows: Vec<ShowCard>,
    pub sessions: Vec<SessionCard>,
    /// The studio work among the setlists: Sessions' records.
    pub records: Vec<RecordCard>,
    pub signal: SignalList,
    /// Where new projects go, and where setlists are looked for: said in
    /// the empty state.
    pub songs_folder: String,
    pub setlists_folder: String,
    /// The project open in the window, by name, when there is one: the
    /// sidebar offers to go back into it.
    pub project: Option<String>,
    /// The setlist loaded on this device, when one is: a recent project
    /// pressed then is shown, not opened over it ([`loaded`]).
    pub set_loaded: Option<SetlistId>,
    /// Today, for what's next up and the title's date.
    pub today: Option<Date>,
    /// Who I am, by name, when the config says and they're among the
    /// people: what's mine is what I'm scheduled in. None: everything's mine.
    pub me: Option<String>,
    /// The organizations I run: each a view of all of its things.
    pub orgs: Vec<OrgCard>,
    /// Whose things show (the page sets it from [`Where::org`]): an
    /// organization's, else mine.
    pub scope: Option<OrgId>,
}

/// The setlist coming up next, as Home's first card shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextUp {
    /// Its place in [`Home::setlists`].
    pub at: usize,
    pub name: String,
    /// When, in words: "Today · 7:30", "Sunday", "Mon Dec 14".
    pub when: String,
    pub detail: String,
    pub songs: usize,
}

impl Launcher {
    /// The setlists in no show, but studio work: listed alone, each its
    /// own show, with their places in [`Launcher::setlists`].
    pub fn loose(&self) -> impl Iterator<Item = (usize, &SetlistCard)> {
        self.setlists.iter().enumerate().filter(|(_, card)| {
            !card.studio
                && self.setlist_here(card)
                && card
                    .show
                    .as_ref()
                    .is_none_or(|show| !self.shows.iter().any(|known| &known.id == show))
        })
    }

    /// Whether `show` is listed here: in an organization's view, if it's
    /// of it; in mine, if it's my own or I'm scheduled in it (all, when
    /// it's not known who I am).
    pub fn show_here(&self, show: &ShowCard) -> bool {
        match &self.scope {
            Some(org) => show.org.as_ref() == Some(org),
            None => self.me.is_none() || show.org.is_none() || show.with_me,
        }
    }

    /// Whether the setlist `card` is listed here, as [`Launcher::show_here`].
    pub fn setlist_here(&self, card: &SetlistCard) -> bool {
        match &self.scope {
            Some(org) => card.org.as_ref() == Some(org),
            None => self.me.is_none() || card.org.is_none() || card.with_me,
        }
    }

    /// Whether the session `card` is listed here: mine, all of them; an
    /// organization's, those its setlists play.
    pub fn session_here(&self, card: &SessionCard) -> bool {
        self.scope.is_none()
            || self
                .setlists
                .iter()
                .filter(|set| self.setlist_here(set))
                .any(|set| card.sets.contains(&set.name))
    }

    /// The art `card` shows: its own, else its series'.
    pub fn setlist_art(&self, card: &SetlistCard) -> Option<String> {
        card.art.clone().or_else(|| {
            self.shows
                .iter()
                .find(|show| card.show.as_ref() == Some(&show.id))
                .and_then(|show| show.art.clone())
        })
    }

    /// The name of whose things show: the organization's, else mine.
    pub fn scope_name(&self) -> Option<&str> {
        let org = self.scope.as_ref()?;
        self.orgs.iter().find(|known| &known.id == org).map(|known| known.name.as_str())
    }

    /// Nothing opened lately and no setlists: Home says how to start.
    pub fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.setlists.is_empty()
    }

    /// The dated setlist nearest from today on (templates aside); none
    /// without a date for today or one to come.
    pub fn next_up(&self) -> Option<NextUp> {
        let today = self.today?;
        let (at, card, date) = self
            .setlists
            .iter()
            .enumerate()
            .filter(|(_, card)| self.setlist_here(card))
            .filter_map(|(at, card)| card.date.map(|date| (at, card, date)))
            .filter(|(_, _, date)| days_of(*date) >= days_of(today))
            .min_by_key(|(_, _, date)| days_of(*date))?;
        let when = when_words(date, today);
        Some(NextUp {
            at,
            name: card.name.clone(),
            when: card.starts.as_ref().map_or(when.clone(), |starts| format!("{when} · {starts}")),
            detail: card.detail.clone(),
            songs: card.songs,
        })
    }

    /// How many a place lists, as the sidebar counts it (Home, none).
    pub fn count(&self, place: Place) -> Option<usize> {
        match place {
            Place::Home => None,
            Place::Sessions => Some(self.sessions.iter().filter(|card| self.session_here(card)).count()),
            Place::Setlists => Some(self.shows.iter().filter(|show| self.show_here(show)).count() + self.loose().count()),
            Place::LightShows => Some(self.setlists.iter().filter(|card| !card.studio && self.setlist_here(card)).count()),
            Place::Rig => Some(self.signal.rigs.len() + self.signal.presets.len()),
        }
    }
}

/// What was pressed on Home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    NewProject,
    /// The recent project at this place in the list.
    Recent(usize),
    /// The setlist card at this place in the list.
    Setlist(usize),
    /// The setlist card at `set`, opened on its song `song` (its place
    /// among the set's songs) in one press: the set isn't opened on its
    /// first song on the way.
    SetlistAt {
        set: usize,
        song: usize,
    },
    /// The show at this place in [`Launcher::shows`].
    Show(usize),
    /// The session at this place in Sessions' list.
    Session(usize),
    /// A song of the running order showing.
    Song(EntryId),
    /// The round primary button: Play the set, Play the latest versions.
    Primary,
    /// Back (the bar's chevron, the phone's Back).
    Back,
    Place(Place),
    Tab(Tab),
    /// The drawer out (true) or in.
    Drawer(bool),
    /// An item of the More sheet.
    More(More),
    /// The song before (-1) or after (1) on Chart and Lyrics.
    Step(isize),
    /// The section before (-1) or after (1) in the song playing, as the
    /// transport bar's back and forward go.
    Section(isize),
    /// The transport's play on Chart and Lyrics: the set, from the song showing.
    PlaySong,
    /// Back into the project open in the window.
    Project,
    /// An organization's view (one I run), or none: mine.
    Org(Option<OrgId>),
    /// Open the setlist showing in full: every track, as made.
    OpenSet,
    /// Listening: the guide (click, count-ins, cues) heard with the
    /// references, or not.
    Guide,
    /// Realtime: a session with no set planned, for busking.
    Realtime,
    /// The pill on this set of tabs (its dot).
    Set(crate::navigation::TabSet),
    /// The pill swiped this many sets on (left, 1: the next).
    Swipe(isize),
    /// The round button beside the pill: what the tab showing has there
    /// ([`navigation::Where::round`]).
    Round,
    /// Teams' "+ add people", in the bar.
    AddPeople,
    /// A split app's Overview: into the app's own view.
    OpenView,
}

/// What a press does: for the app to do, or where Home goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    /// Make an empty project in the songs' folder, and open it.
    NewProject,
    /// Open this session folder.
    Open(String),
    /// Go here.
    Go(Where),
    /// Open the setlist (as `--setlist` does), from this song or its
    /// first, and show it: on the project's screen, or on `on`'s. `full`:
    /// heard in full (every track, as made), else as it's heard now (its
    /// references, when listening).
    PlaySetlist {
        setlist: SetlistId,
        from: Option<EntryId>,
        on: Option<More>,
        full: bool,
    },
    /// Open this song of the setlist: its Session project, in the app's own
    /// window (an app whose view isn't a Launcher page: Keyflow).
    OpenSong { setlist: SetlistId, entry: EntryId },
    /// Listen to the setlist from this song or its first: each song's
    /// reference alone (else its whole session), played through, Home
    /// staying `then` (the song's chart) and following the song playing.
    /// The song already playing: paused, or on again.
    Listen {
        setlist: SetlistId,
        from: Option<EntryId>,
        then: Where,
    },
    /// The guide heard with the references, or not: listening's toggle.
    Guide,
    /// The song playing to the section before (-1) or after (1).
    Section(isize),
    /// The song playing, or about to, to the one before (-1) or after (1)
    /// in the set: Ignition's transport, whose lights follow the song the
    /// engine has (Home's song showing follows it).
    StepSong(isize),
    /// Show the project open in the window.
    Project,
    /// Open Ignition's settings: venue and rig, outputs, safety (the
    /// strobe limit), the library.
    LightingSettings,
    /// Add people to the set's team.
    AddPeople,
    /// Nothing: a press on something no longer there, or a song whose
    /// session isn't on this machine.
    Nothing,
}

/// What `pressed` does on `home`, at `at`, `order` the running order of
/// the setlist on top (when one is).
pub fn press(home: &Launcher, at: &Where, order: Option<&RunningOrder>, pressed: Press) -> Does {
    let setlist = match at.top() {
        Some(Opened::Setlist(id)) => Some(id.clone()),
        Some(Opened::Session(_) | Opened::Notes(_) | Opened::Show(_) | Opened::Realtime) | None => None,
    };
    let play = |from: Option<EntryId>, on: Option<More>| {
        setlist.clone().map_or(Does::Nothing, |setlist| Does::PlaySetlist {
            setlist,
            from,
            on,
            full: false,
        })
    };
    let songs = order.map(RunningOrder::songs).unwrap_or_default();
    // Listen from song `n` of the set, Home on its chart.
    let listen = |n: usize, then: Where| match (&setlist, songs.get(n)) {
        (Some(setlist), Some(row)) if row.what.is_here() => Does::Listen {
            setlist: setlist.clone(),
            from: Some(row.entry),
            then: Where { song: n, ..then },
        },
        _ => Does::Nothing,
    };
    // The app's own window has the song: pressed, or the set's first.
    if at.app == navigation::App::Keyflow {
        let song = match pressed {
            Press::Song(entry) => songs.iter().find(|row| row.entry == entry),
            Press::Primary | Press::OpenSet | Press::OpenView => songs.iter().find(|row| row.what.is_here()),
            _ => None,
        };
        if let (Some(setlist), Some(row)) = (&setlist, song) {
            return Does::OpenSong {
                setlist: setlist.clone(),
                entry: row.entry,
            };
        }
    }
    match pressed {
        Press::NewProject => Does::NewProject,
        // A set loaded: the project is looked at, not opened over it; its
        // page's Play opens it.
        Press::Recent(n) => home.recent.get(n).map_or(Does::Nothing, |recent| {
            if home.set_loaded.is_some() {
                Does::Go(at.push(Opened::Session(recent.path.clone())))
            } else {
                Does::Open(recent.path.clone())
            }
        }),
        Press::Setlist(n) => home
            .setlists
            .get(n)
            .map_or(Does::Nothing, |card| Does::Go(at.push(Opened::Setlist(card.id.clone())))),
        Press::SetlistAt { set, song } => home.setlists.get(set).map_or(Does::Nothing, |card| {
            let at = at.push(Opened::Setlist(card.id.clone())).open_view();
            Does::Go(Where { song, ..at })
        }),
        Press::Show(n) => home
            .shows
            .get(n)
            .map_or(Does::Nothing, |show| Does::Go(at.push(Opened::Show(show.id.clone())))),
        Press::Session(n) => home
            .sessions
            .get(n)
            .map_or(Does::Nothing, |card| Does::Go(at.push(Opened::Session(card.path.clone())))),
        Press::Song(entry) => match songs.iter().position(|row| row.entry == entry) {
            // A split app opens its own view on the song (docs/apps.md).
            Some(n) if at.app.view().is_some() => Does::Go(Where { song: n, ..at.open_view() }),
            Some(n) => listen(n, at.show_tab(Tab::Chart)),
            None => Does::Nothing,
        },
        Press::OpenView => Does::Go(at.open_view()),
        Press::Round => match at.round() {
            Some(navigation::Round::Play) => press(home, at, order, Press::Primary),
            Some(navigation::Round::Guide) => Does::Guide,
            Some(navigation::Round::LightingSettings) => Does::LightingSettings,
            Some(navigation::Round::More) => Does::Go(at.show_tab(Tab::More)),
            Some(navigation::Round::Open) => Does::Go(at.open_view()),
            None => Does::Nothing,
        },
        Press::AddPeople => Does::AddPeople,
        Press::Primary => match at.top() {
            Some(Opened::Setlist(_)) => match songs.iter().position(|row| row.what.is_here()) {
                Some(n) => listen(n, at.show_tab(Tab::Chart)),
                None => Does::Nothing,
            },
            Some(Opened::Session(path)) => Does::Open(path.clone()),
            Some(Opened::Notes(_) | Opened::Show(_) | Opened::Realtime) | None => Does::Nothing,
        },
        Press::Back => Does::Go(at.pop()),
        Press::Place(place) => Does::Go(at.show_place(place)),
        Press::Org(org) => Does::Go(at.show_org(org)),
        Press::Tab(tab) => Does::Go(at.show_tab(tab)),
        Press::Drawer(out) => Does::Go(at.with_drawer(out)),
        // A page this app hasn't (Ignition's Notes, Session, Mixer).
        Press::More(more) if !at.app.more().contains(&more) => Does::Nothing,
        Press::More(More::Notes) => match &setlist {
            Some(id) => Does::Go(
                Where {
                    sheet: false,
                    ..at.clone()
                }
                .push(Opened::Notes(id.clone())),
            ),
            None => Does::Nothing,
        },
        Press::More(More::Rig) => Does::Go(at.show_tab(Tab::Rig)),
        // The cue list is a page of Ignition's here (Cues left the pill).
        Press::More(More::LightingCues) => Does::Go(at.show_tab(Tab::Cues)),
        Press::More(More::ColourPresets) => Does::Go(at.show_tab(Tab::LightColours)),
        Press::More(more) => play(None, Some(more)),
        // Ignition: the engine's song, which its lights and bar follow.
        Press::Step(by) if at.drives_the_engine() => Does::StepSong(by),
        Press::Step(by) => Does::Go(at.step_song(by, songs.len())),
        Press::PlaySong => listen(at.song, at.clone()),
        Press::Guide => Does::Guide,
        Press::Section(by) => Does::Section(by),
        // Realtime is the lights': an app without them has no way in.
        Press::Realtime if !at.app.has(TabSet::Ignition) => Does::Nothing,
        Press::Realtime => Does::Go(at.push(Opened::Realtime)),
        Press::Set(set) => Does::Go(at.show_set(set)),
        Press::Swipe(by) => Does::Go(at.swipe_set(by)),
        // A split app's Open goes into its own view (docs/apps.md), as its
        // round button does; Studio's opens the set to perform.
        Press::OpenSet if at.app.view().is_some() => Does::Go(at.open_view()),
        Press::OpenSet => match play(None, None) {
            Does::PlaySetlist { setlist, from, on, .. } => Does::PlaySetlist {
                setlist,
                from,
                on,
                full: true,
            },
            other => other,
        },
        Press::Project => {
            if home.project.is_some() {
                Does::Project
            } else {
                Does::Nothing
            }
        }
    }
}

/// A stage's colour (the prototype's `STAGES` hues).
pub fn stage_hue(stage: song::Stage) -> u32 {
    use song::Stage;
    match stage {
        Stage::Writing => 320,
        Stage::Recording => 25,
        Stage::Editing => 290,
        Stage::Mixing => 65,
        Stage::Mastering => 215,
        Stage::Approval => 90,
        Stage::Complete => 150,
        Stage::Released => 180,
        Stage::Archived => 0,
    }
}
