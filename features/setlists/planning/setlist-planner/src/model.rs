//! What the Coordinate page shows and what each press sends: pure
//! functions over the setlist contract. Every gesture is a
//! [`SetlistAction`] (or nothing, when it would change nothing), so the
//! page holds no rule of its own: the store's `apply` decides.

use setlist::{Date, Details, EntryId, Kind, Piece, Setlist, SetlistAction, SetlistId, Setlists, TimeOfDay, Transition};
use song::{Library, Placed, SongId};
use song_key::Key;

/// One line of the running order, as the page draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub entry: EntryId,
    /// Its place in the order, from 1 (songs only; sections and items have none).
    pub number: Option<usize>,
    pub what: RowKind,
    pub title: String,
    /// The artist, or what an item is ("Break · 5 min").
    pub detail: String,
    /// The key this set plays it in, written (`F#m`); empty: none set.
    pub key: String,
    /// The song's own key, when the set changes it.
    pub from_key: Option<String>,
    pub tempo: Option<f64>,
    pub arrangement: Option<String>,
    pub notes: String,
    pub segue: bool,
    /// The song's file is in the library (a song only).
    pub here: bool,
    /// Who plays on it, as "Bass · Jo".
    pub players: Vec<String>,
}

/// What a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Song,
    Section,
    Item,
}

/// The running order of `setlist`, each song read from `library` and its
/// players from the lineup (people named by `setlists`).
pub fn rows(setlist: &Setlist, library: &Library, setlists: &Setlists) -> Vec<Row> {
    let mut number = 0;
    setlist
        .entries
        .iter()
        .map(|entry| {
            let base = Row {
                entry: entry.id,
                number: None,
                what: RowKind::Item,
                title: String::new(),
                detail: String::new(),
                key: String::new(),
                from_key: None,
                tempo: None,
                arrangement: None,
                notes: entry.notes.clone(),
                segue: entry.transition == Transition::Segue,
                here: false,
                players: Vec::new(),
            };
            match &entry.piece {
                Piece::Song {
                    song,
                    title,
                    artist,
                    arrangement,
                    key,
                    tempo,
                    ..
                } => {
                    number += 1;
                    let placed = library.get_or_titled(song, title);
                    let own_key = placed.and_then(|placed| placed.song.key);
                    let played = key.or(own_key);
                    Row {
                        number: Some(number),
                        what: RowKind::Song,
                        title: placed.map_or_else(|| title.clone(), |placed| placed.song.title.clone()),
                        detail: artist
                            .clone()
                            .or_else(|| placed.and_then(|placed| placed.song.artist.clone()))
                            .unwrap_or_default(),
                        key: played.map(key_name).unwrap_or_default(),
                        from_key: match (key, own_key) {
                            (Some(set), Some(own)) if set.root != own.root || set.minor != own.minor => Some(key_name(own)),
                            _ => None,
                        },
                        tempo: tempo.or_else(|| placed.and_then(|placed| placed.song.tempo)),
                        arrangement: arrangement.clone(),
                        here: placed.is_some(),
                        players: players_on(setlist, setlists, entry.id),
                        ..base
                    }
                }
                Piece::Section { name } => Row {
                    what: RowKind::Section,
                    title: name.clone(),
                    ..base
                },
                Piece::Item { title, .. } => Row {
                    what: RowKind::Item,
                    title: title.clone(),
                    ..base
                },
            }
        })
        .collect()
}

/// "Bass · Jo" for each position played on `entry`, by whoever holds it there.
fn players_on(setlist: &Setlist, setlists: &Setlists, entry: EntryId) -> Vec<String> {
    let lineup = &setlist.details.lineup;
    lineup
        .positions
        .iter()
        .filter(|position| position.plays_on(entry))
        .filter_map(|position| {
            let person = position.holder_on(&setlist.entries, entry)?;
            let name = setlists
                .person(person)
                .map_or_else(|| person.0.clone(), |person| person.name.clone());
            Some(format!("{} · {name}", position.name()))
        })
        .collect()
}

/// A key as a musician writes it: `D`, `F#m`, `Bb`.
pub fn key_name(key: Key) -> String {
    format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })
}

/// Why a key typed in wasn't taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("“{0}” isn't a key: write it as D, F#m or Bb")]
pub struct NotAKey(pub String);

/// The key `text` names: empty is none (the song's own), `m` or `min`
/// after the root is minor.
///
/// # Errors
///
/// [`NotAKey`] when it names none.
pub fn parse_key(text: &str) -> Result<Option<Key>, NotAKey> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let lower = text.to_ascii_lowercase();
    let (root, minor) = match lower.strip_suffix("min").or_else(|| lower.strip_suffix('m')) {
        // "Bbm": the suffix taken from the text as written, not lowercased.
        Some(_) if lower.ends_with("min") => (&text[..text.len() - 3], true),
        Some(_) => (&text[..text.len() - 1], true),
        None => (text, false),
    };
    let (root, sharps) = Key::parse_root(root).ok_or_else(|| NotAKey(text.to_owned()))?;
    Ok(Some(Key { root, minor, sharps }))
}

/// The key typed for `entry`, as the action that sets it; none when it's
/// the key it already has.
///
/// # Errors
///
/// [`NotAKey`] when the text names no key.
pub fn set_key(setlist: &Setlist, entry: EntryId, text: &str) -> Result<Option<SetlistAction>, NotAKey> {
    let key = parse_key(text)?;
    let now = setlist.entry(entry).and_then(|entry| match &entry.piece {
        Piece::Song { key, .. } => *key,
        Piece::Section { .. } | Piece::Item { .. } => None,
    });
    Ok((now != key).then(|| SetlistAction::SetEntryKey {
        setlist: setlist.id.clone(),
        entry,
        key,
    }))
}

/// `entry` moved `by` places (−1 up, +1 down); none at either end.
pub fn move_by(setlist: &Setlist, entry: EntryId, by: isize) -> Option<SetlistAction> {
    let at = setlist.entries.iter().position(|e| e.id == entry)?;
    let to = at.checked_add_signed(by).filter(|to| *to < setlist.entries.len())?;
    (to != at).then(|| SetlistAction::MoveEntry {
        setlist: setlist.id.clone(),
        entry,
        to,
    })
}

/// `placed` added at the end of the set.
pub fn add_song(setlist: &Setlist, placed: &Placed) -> SetlistAction {
    SetlistAction::AddEntry {
        setlist: setlist.id.clone(),
        piece: Piece::song(placed.song.id.clone(), &placed.song.title),
        at: None,
    }
}

/// Stop after `entry`, or roll straight into the next.
pub fn toggle_segue(setlist: &Setlist, entry: EntryId) -> Option<SetlistAction> {
    let now = setlist.entry(entry)?.transition;
    let transition = match now {
        Transition::Stop => Transition::Segue,
        Transition::Segue | Transition::Pad { .. } => Transition::Stop,
    };
    Some(SetlistAction::SetEntryTransition {
        setlist: setlist.id.clone(),
        entry,
        transition,
    })
}

/// The notes typed for `entry`; none when unchanged.
pub fn set_notes(setlist: &Setlist, entry: EntryId, notes: &str) -> Option<SetlistAction> {
    let now = &setlist.entry(entry)?.notes;
    (now != notes).then(|| SetlistAction::SetEntryNotes {
        setlist: setlist.id.clone(),
        entry,
        notes: notes.to_owned(),
    })
}

/// The songs whose title or artist holds `query` (any case), by title; all
/// of them for an empty query.
pub fn search<'l>(library: &'l Library, query: &str) -> Vec<&'l Placed> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<&Placed> = library
        .songs()
        .filter(|placed| {
            query.is_empty()
                || placed.song.title.to_lowercase().contains(&query)
                || placed
                    .song
                    .artist
                    .as_deref()
                    .is_some_and(|artist| artist.to_lowercase().contains(&query))
        })
        .collect();
    found.sort_by_key(|placed| placed.song.title.to_lowercase());
    found
}

/// A new setlist's id: its name as a slug, its date after it
/// (`sunday-morning_2026-12-20`), numbered when taken.
pub fn new_id(name: &str, date: Option<Date>, taken: impl Fn(&SetlistId) -> bool) -> SetlistId {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug = if slug.is_empty() { "setlist".to_owned() } else { slug };
    let base = match date {
        Some(date) => format!("{slug}_{:04}-{:02}-{:02}", date.year, date.month, date.day),
        None => slug,
    };
    let mut id = SetlistId(base.clone());
    let mut n = 2;
    while taken(&id) {
        id = SetlistId(format!("{base}-{n}"));
        n += 1;
    }
    id
}

/// A new setlist named `name`, on `date` at `starts`, a show unless said.
pub fn create(setlists: &Setlists, name: &str, date: Option<Date>, starts: Option<TimeOfDay>) -> SetlistAction {
    let id = new_id(name, date, |id| setlists.get(id).is_some());
    SetlistAction::CreateSetlist {
        id,
        name: name.trim().to_owned(),
        details: Details {
            kind: Kind::default(),
            date,
            starts,
            ..Details::default()
        },
    }
}

/// `2026-12-20` as a date.
pub fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    let date = Date { year, month, day };
    date.is_valid().then_some(date)
}

/// `18:30` as a time of day.
pub fn parse_time(text: &str) -> Option<TimeOfDay> {
    let (hour, minute) = text.trim().split_once(':')?;
    let time = TimeOfDay {
        hour: hour.parse().ok()?,
        minute: minute.parse().ok()?,
    };
    time.is_valid().then_some(time)
}

/// The song ids of a set, in order (what a share of it must carry).
pub fn songs_of(setlist: &Setlist) -> Vec<SongId> {
    setlist.songs().filter_map(|entry| entry.song().cloned()).collect()
}

/// A setlist as Home lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: SetlistId,
    pub name: String,
    pub date: Option<Date>,
    pub starts: Option<TimeOfDay>,
    pub venue: String,
    pub kind: Kind,
    pub songs: usize,
    pub people: usize,
    /// Published (sent) at this revision, and nothing changed since.
    pub sent: bool,
}

/// Home's two lists: from `today` on, soonest first (undated last), and
/// before it, latest first. Templates and studio work are left out.
pub fn cards(setlists: &Setlists, today: Date) -> (Vec<Card>, Vec<Card>) {
    let (mut coming, mut past): (Vec<Card>, Vec<Card>) = setlists
        .setlists()
        .filter(|setlist| !matches!(setlist.details.kind, Kind::Studio | Kind::Template))
        .map(|setlist| Card {
            id: setlist.id.clone(),
            name: setlist.name.clone(),
            date: setlist.details.date,
            starts: setlist.details.starts,
            venue: setlist.details.venue.clone(),
            kind: setlist.details.kind,
            songs: setlist.songs().count(),
            people: setlist.details.lineup.people().len(),
            sent: setlist.details.published.is_some() && !setlists.unpublished(&setlist.id),
        })
        .partition(|card| card.date.is_none_or(|date| date >= today));
    coming.sort_by_key(|card| (card.date.is_none(), card.date, card.starts));
    past.sort_by_key(|card| core::cmp::Reverse((card.date, card.starts)));
    (coming, past)
}

/// `lineup` with `seat` held by `person` all set, numbered when the seat is
/// already in it (Guitar 1, Guitar 2).
pub fn add_position(lineup: &setlist::Lineup, seat: &str, person: &str) -> setlist::Lineup {
    let mut next = lineup.clone();
    let same: Vec<usize> = next
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p.seat.0 == seat)
        .map(|(at, _)| at)
        .collect();
    let mut position = setlist::Position::held(seat, person);
    if let Some(&first) = same.first() {
        if next.positions[first].number == 0 {
            next.positions[first].number = 1;
        }
        position.number = u8::try_from(same.len() + 1).unwrap_or(u8::MAX);
    }
    next.positions.push(position);
    next
}

/// `lineup` without its position `at`.
pub fn remove_position(lineup: &setlist::Lineup, at: usize) -> setlist::Lineup {
    let mut next = lineup.clone();
    if at < next.positions.len() {
        next.positions.remove(at);
    }
    next
}

/// The lineup change as the action that makes it; none when unchanged.
pub fn set_lineup(setlist: &Setlist, lineup: setlist::Lineup) -> Option<SetlistAction> {
    (setlist.details.lineup != lineup).then(|| SetlistAction::SetLineup {
        setlist: setlist.id.clone(),
        lineup,
    })
}

/// A person added to the org's roster, keyed by their name.
pub fn add_person(setlists: &Setlists, name: &str, seats: &[&str]) -> Option<SetlistAction> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let base = new_id(name, None, |_| false).0;
    let mut key = people::PersonKey::new(&base);
    let mut n = 2;
    while setlists.person(&key).is_some() {
        key = people::PersonKey::new(&format!("{base}-{n}"));
        n += 1;
    }
    Some(SetlistAction::PutPerson {
        person: people::Person {
            key,
            name: name.to_owned(),
            seats: seats.iter().map(|seat| people::SeatId::new(seat)).collect(),
            contact: String::new(),
            colour: None,
            notes: String::new(),
            account: None,
        },
    })
}

/// The other apps of the family a set opens in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenIn {
    Session,
    Signal,
    Ignition,
}

impl OpenIn {
    pub const ALL: [OpenIn; 3] = [OpenIn::Session, OpenIn::Signal, OpenIn::Ignition];

    pub fn name(self) -> &'static str {
        match self {
            OpenIn::Session => "Session",
            OpenIn::Signal => "Signal",
            OpenIn::Ignition => "Ignition",
        }
    }

    /// What it does with the set, in a few words.
    pub fn does(self) -> &'static str {
        match self {
            OpenIn::Session => "the multitracks, mix and edit",
            OpenIn::Signal => "the rig and its patch changes",
            OpenIn::Ignition => "the lights and the stage",
        }
    }

    fn host(self) -> &'static str {
        match self {
            OpenIn::Session => "session",
            OpenIn::Signal => "signal",
            OpenIn::Ignition => "ignition",
        }
    }
}

/// Where `app`'s web build opens `setlist` (docs/apps.md, "The app's routes"):
/// `/setlists/<id>`, on song `song` (from 1) when one is asked for, in `org`.
/// `domain` is the family's (`fasttrackstudio.app`).
pub fn open_in(app: OpenIn, domain: &str, org: Option<&str>, setlist: &SetlistId, song: Option<usize>) -> String {
    let mut query = Vec::new();
    if let Some(org) = org {
        query.push(format!("org={}", encode(org)));
    }
    if let Some(song) = song {
        query.push(format!("song={song}"));
    }
    let query = if query.is_empty() {
        String::new()
    } else {
        format!("?{}", query.join("&"))
    };
    format!("https://{}.{domain}/setlists/{}{query}", app.host(), encode(&setlist.0))
}

/// `text` safe in a URL's path or query.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
