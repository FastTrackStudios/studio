//! Changing the setlists from their pages: what there is to change
//! ([`Shelf`]), what each press sends ([`SetlistAction`]), how a set plays
//! a song, and a set's songs in turn. The rules are the `setlist`
//! contract's; nothing here writes.

use setlist::{
    Availability, Date, Details, Entry, EntryId, Event, EventId, ItemKind, Kind, Piece, Resolved, Setlist, SetlistAction, SetlistId,
    Setlists, TimeOfDay,
};
use song::{Library, SongId};
use song_key::Key;

use crate::{Launcher, RowKind};

/// The songs and setlists, as the app's store has them now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shelf {
    pub setlists: Setlists,
    pub library: Library,
}

impl Shelf {
    /// It after `actions`, in order; why, at the first one refused.
    ///
    /// # Errors
    ///
    /// The contract's refusal, in words.
    pub fn after(&self, actions: &[SetlistAction]) -> Result<Shelf, String> {
        let setlists = actions.iter().try_fold(self.setlists.clone(), |setlists, action| {
            setlists.apply(action, &self.library).map_err(|why| why.to_string())
        })?;
        Ok(Shelf {
            setlists,
            library: self.library.clone(),
        })
    }
}

/// The song `action` changes how the set plays: what was read of it is to
/// be read again.
#[must_use]
pub fn replays(action: &SetlistAction) -> Option<EntryId> {
    match action {
        SetlistAction::SetEntryKey { entry, .. }
        | SetlistAction::SetEntryArrangement { entry, .. }
        | SetlistAction::SetEntryTempo { entry, .. } => Some(*entry),
        _ => None,
    }
}

/// `order` as its set is in `shelf`, for the moment before it's read again:
/// what was found of each song (its folder, length and art) kept with it.
#[must_use]
pub fn amended(order: &crate::RunningOrder, shelf: &Shelf) -> Option<crate::RunningOrder> {
    let was = |entry: EntryId| order.rows.iter().find(|row| row.entry == entry);
    let mut now = in_order(&order.id, shelf, |entry| match was(entry.id).map(|row| &row.what) {
        Some(RowKind::Song {
            folder: Some(folder),
            length,
            ..
        }) => Some((folder.clone(), *length)),
        _ => None,
    })?;
    for row in &mut now.rows {
        row.art = was(row.entry).and_then(|row| row.art.clone());
    }
    now.facts.art.clone_from(&order.facts.art);
    now.teams.clone_from(&order.teams);
    now.lights.clone_from(&order.lights);
    now.rigs.clone_from(&order.rigs);
    Some(now)
}

/// Set `id` as `shelf` has it, each song's project under `songs`: a set
/// looked at while another is open, nothing of it read.
#[must_use]
pub fn order(shelf: &Shelf, id: &SetlistId, songs: &str) -> Option<crate::RunningOrder> {
    in_order(id, shelf, |entry| {
        let playing = Playing {
            setlist: id.clone(),
            entry: entry.id,
        };
        let session = open_entry(shelf, &playing)?.session?;
        Some((format!("{songs}/{}", session.as_str()), None))
    })
}

/// Set `id` of `shelf`, each song `found` in its folder, that long.
fn in_order(id: &SetlistId, shelf: &Shelf, found: impl Fn(&Entry) -> Option<(String, Option<f64>)>) -> Option<crate::RunningOrder> {
    let set = shelf.setlists.get(id)?;
    let here = |entry: &Entry| match found(entry) {
        Some((folder, length)) => Availability::Here {
            folder,
            chart: None,
            length,
            key: played(&shelf.library, entry).own_key,
        },
        None => Availability::NotASong,
    };
    let resolved = Resolved {
        setlist: set.clone(),
        availability: set.entries.iter().map(here).collect(),
    };
    Some(crate::running_order(&resolved, &shelf.library))
}

/// What the setlists' pages list of `shelf`, its songs under `songs`: for an
/// app that shows the setlists and none of Home's other places.
#[must_use]
pub fn listed(shelf: &Shelf, songs: &str, today: Date) -> Launcher {
    let setlists = crate::setlist_cards(&shelf.setlists);
    Launcher {
        shows: crate::show_cards(&shelf.setlists, &setlists, |_| None),
        records: crate::record_cards(&setlists, &shelf.setlists, &shelf.library, |_| None),
        setlists,
        songs_folder: songs.to_owned(),
        today: Some(today),
        ..Launcher::default()
    }
}

/// `was`, its setlists and shows as `shelf` has them now (each with the art
/// it had), as `person` sees them: for a page of a set, where the list
/// stands beside it, with no file read.
#[must_use]
pub fn relisted(was: Launcher, shelf: &Shelf, person: Option<&str>) -> Launcher {
    let mut setlists = crate::setlist_cards(&shelf.setlists);
    for card in &mut setlists {
        card.art = was
            .setlists
            .iter()
            .find(|before| before.id == card.id)
            .and_then(|before| before.art.clone());
    }
    let mut shows = crate::show_cards(&shelf.setlists, &setlists, |_| None);
    for show in &mut shows {
        show.art = was
            .shows
            .iter()
            .find(|before| before.id == show.id)
            .and_then(|before| before.art.clone());
    }
    Launcher { setlists, shows, ..was }.as_person(&shelf.setlists, person)
}

/// Where in which set the open song is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub setlist: SetlistId,
    pub entry: EntryId,
}

/// A song to open: its Session project, the same one in every app, each
/// showing its own part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub song: SongId,
    /// The project's folder (the arrangement's, when the set plays one),
    /// from the songs' root; none: the song has no project yet.
    pub session: Option<song::RelativePath>,
    pub title: String,
    /// The set it was opened from; none: from the songs.
    pub playing: Option<Playing>,
    /// The key the set plays it in, when it says one.
    pub key: Option<Key>,
    /// The arrangement the set plays; none: as recorded.
    pub arrangement: Option<String>,
}

/// The song at `playing`, as its set plays it; none for a section or an
/// item, or a song the library doesn't have.
#[must_use]
pub fn open_entry(shelf: &Shelf, playing: &Playing) -> Option<Open> {
    let entry = shelf.setlists.get(&playing.setlist)?.entry(playing.entry)?;
    let Piece::Song {
        song,
        title,
        key,
        arrangement,
        ..
    } = &entry.piece
    else {
        return None;
    };
    let placed = shelf.library.get_or_titled(song, title)?;
    let song = &placed.song;
    Some(Open {
        session: placed.session_folder(arrangement.as_deref()).ok().flatten(),
        song: song.id.clone(),
        title: song.title.clone(),
        playing: Some(playing.clone()),
        key: *key,
        arrangement: arrangement.clone(),
    })
}

/// The song `by` places on from `playing` (1: the next, −1: the one before),
/// past what has no project to open; none at the set's end.
#[must_use]
pub fn step(shelf: &Shelf, playing: &Playing, by: isize) -> Option<Open> {
    let set = shelf.setlists.get(&playing.setlist)?;
    let at = set.entries.iter().position(|entry| entry.id == playing.entry)?;
    let there = |place: usize| {
        let entry = set.entries.get(place)?.id;
        let setlist = set.id.clone();
        open_entry(shelf, &Playing { setlist, entry }).filter(|open| open.session.is_some())
    };
    let beyond = by.unsigned_abs().checked_sub(1)?;
    if by > 0 {
        (at + 1..set.entries.len()).filter_map(there).nth(beyond)
    } else {
        (0..at).rev().filter_map(there).nth(beyond)
    }
}

/// How a set plays a song: what it says itself, else the song's own.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Played {
    pub key: Option<Key>,
    /// The song's own key, when the library says one.
    pub own_key: Option<Key>,
    pub tempo: Option<f64>,
    /// None: as recorded.
    pub arrangement: Option<String>,
    /// The arrangements the song has.
    pub arrangements: Vec<String>,
}

/// How `entry` is played; nothing for a section or an item.
#[must_use]
pub fn played(library: &Library, entry: &Entry) -> Played {
    let Piece::Song {
        song,
        title,
        key,
        tempo,
        arrangement,
        ..
    } = &entry.piece
    else {
        return Played::default();
    };
    let own = library.get_or_titled(song, title).map(|placed| &placed.song);
    let own_key = own.and_then(|song| song.key);
    Played {
        key: key.or(own_key),
        own_key,
        tempo: tempo.or(own.and_then(|song| song.tempo)),
        arrangement: arrangement.clone(),
        arrangements: own
            .map(|song| song.arrangements.iter().map(|each| each.name.clone()).collect())
            .unwrap_or_default(),
    }
}

/// Whether a song played as `played` is minor: with no key said, as `shown`
/// (its chart's key, "Am") is.
#[must_use]
pub fn is_minor(played: &Played, shown: Option<&str>) -> bool {
    match played.key.or(played.own_key) {
        Some(key) => key.minor,
        None => shown.is_some_and(|name| name.ends_with('m')),
    }
}

/// `key` by name: "Eb", "F#m".
#[must_use]
pub fn key_name(key: Key) -> String {
    format!("{}{}", key.root_name(), if key.minor { "m" } else { "" })
}

/// Semitones from `from` up to `to`, the short way (−6 to 5).
#[must_use]
pub fn semitones(from: Key, to: Key) -> i32 {
    (i32::from(to.root) - i32::from(from.root) + 6).rem_euclid(12) - 6
}

/// `entry` played in the key named `root` (none: the song's own), minor
/// when the song is: as the library says, else as `shown` (its chart's
/// key, "Am") does.
#[must_use]
pub fn in_key(setlist: &Setlist, library: &Library, entry: EntryId, root: Option<&str>, shown: Option<&str>) -> Option<SetlistAction> {
    let key = match root {
        Some(root) => {
            let (root, sharps) = Key::parse_root(root)?;
            let minor = is_minor(&played(library, setlist.entry(entry)?), shown);
            Some(Key { root, minor, sharps })
        }
        None => None,
    };
    Some(SetlistAction::SetEntryKey {
        setlist: setlist.id.clone(),
        entry,
        key,
    })
}

/// The songs `query` finds, by title or artist, in title order: `few` of
/// them with nothing asked, `many` else.
#[must_use]
pub fn search<'l>(library: &'l Library, query: &str, few: usize, many: usize) -> Vec<&'l song::Placed> {
    let query = query.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&query);
    let mut found: Vec<&song::Placed> = library
        .songs()
        .filter(|placed| query.is_empty() || has(&placed.song.title) || placed.song.artist.as_deref().is_some_and(has))
        .collect();
    found.sort_by_key(|placed| placed.song.title.to_lowercase());
    found.truncate(if query.is_empty() { few } else { many });
    found
}

/// How many times `song` is in `setlist`.
#[must_use]
pub fn times_in(setlist: &Setlist, song: &SongId) -> usize {
    setlist.songs().filter(|entry| entry.song() == Some(song)).count()
}

/// `song` at the end of `setlist`.
#[must_use]
pub fn add_song(setlist: &Setlist, song: &song::Song) -> SetlistAction {
    SetlistAction::AddEntry {
        setlist: setlist.id.clone(),
        piece: Piece::song(song.id.clone(), &song.title),
        at: None,
    }
}

/// What isn't a song, to add: a section (none) or an item of its kind.
pub const ELSE: [Option<ItemKind>; 8] = [
    None,
    Some(ItemKind::Reading),
    Some(ItemKind::Announcement),
    Some(ItemKind::Prayer),
    Some(ItemKind::Video),
    Some(ItemKind::Break),
    Some(ItemKind::Changeover),
    Some(ItemKind::Other),
];

/// `kind` in words: "Section" for none.
#[must_use]
pub fn else_words(kind: Option<ItemKind>) -> &'static str {
    kind.map_or("Section", crate::item_words)
}

/// A section or an item at the end of `setlist`, named `name`, else by its kind.
#[must_use]
pub fn add_else(setlist: &Setlist, kind: Option<ItemKind>, name: &str) -> SetlistAction {
    let title = named(name).unwrap_or_else(|| else_words(kind).to_owned());
    SetlistAction::AddEntry {
        setlist: setlist.id.clone(),
        piece: match kind {
            Some(item) => Piece::Item { item, title, length: None },
            None => Piece::Section { name: title },
        },
        at: None,
    }
}

/// `entry` moved to just before `before` (none: to the end); none where it
/// is already.
#[must_use]
pub fn move_before(setlist: &Setlist, entry: EntryId, before: Option<EntryId>) -> Option<SetlistAction> {
    let place = |id: EntryId| setlist.entries.iter().position(|each| each.id == id);
    let from = place(entry)?;
    let to = match before {
        Some(before) => place(before)?,
        None => setlist.entries.len(),
    };
    // Its own place is given up first.
    moved(setlist, entry, if to > from { to - 1 } else { to })
}

/// `entry` moved `by` places (−1: up); none at either end.
#[must_use]
pub fn move_by(setlist: &Setlist, entry: EntryId, by: isize) -> Option<SetlistAction> {
    let from = setlist.entries.iter().position(|each| each.id == entry)?;
    let to = from.checked_add_signed(by)?;
    (to < setlist.entries.len()).then(|| moved(setlist, entry, to)).flatten()
}

fn moved(setlist: &Setlist, entry: EntryId, to: usize) -> Option<SetlistAction> {
    let from = setlist.entries.iter().position(|each| each.id == entry)?;
    (to != from).then(|| SetlistAction::MoveEntry {
        setlist: setlist.id.clone(),
        entry,
        to,
    })
}

/// The row a dragged one goes before when it's held at `y`: the first of
/// `rows` (each its entry, top and height, in order) whose middle is below
/// it; none: the end.
#[must_use]
pub fn drop_before(rows: &[(EntryId, f64, f64)], y: f64) -> Option<EntryId> {
    rows.iter()
        .find(|(_, top, height)| y < top + height / 2.0)
        .map(|(entry, ..)| *entry)
}

/// What a new set is made from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewSet {
    pub name: String,
    pub kind: Kind,
    pub date: Option<Date>,
    /// The event it's for: a recurring one's meeting on `date`, a night.
    pub event: Option<EventId>,
    /// The set it starts as a copy of.
    pub from: Option<SetlistId>,
}

/// The actions that make `new`, and the id it gets; none while it has no
/// name of its own or its event's. A meeting that has its set already is
/// that set, with nothing made; empty, it's given the songs of `from`.
#[must_use]
pub fn make(setlists: &Setlists, new: &NewSet) -> Option<(SetlistId, Vec<SetlistAction>)> {
    let event = new.event.as_ref().and_then(|id| setlists.event(id));
    let name = named(&new.name).or_else(|| event.map(|event| event.name.clone()))?;
    let date = new.date.filter(|_| new.kind != Kind::Template);
    let id = match (event.filter(|event| event.is_recurring()), date) {
        (Some(event), Some(date)) => SetlistId(event.occurrence(date)),
        _ => free_id(setlists, &name, date),
    };
    if let Some(there) = setlists.get(&id) {
        let from = new.from.as_ref().and_then(|from| setlists.get(from));
        let songs = from.filter(|_| there.entries.is_empty()).into_iter().flat_map(|from| &from.entries);
        let actions = songs.map(|entry| SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: entry.piece.clone(),
            at: None,
        });
        return Some((id.clone(), actions.collect()));
    }
    let details = Details {
        kind: new.kind,
        date,
        event: new.event.clone(),
        ..Details::default()
    };
    let Some(source) = new.from.as_ref().and_then(|from| setlists.get(from)) else {
        return Some((id.clone(), vec![SetlistAction::CreateSetlist { id, name, details }]));
    };
    let copy = SetlistAction::DuplicateSetlist {
        setlist: source.id.clone(),
        id: id.clone(),
        name,
    };
    // What it says about another day stays there.
    let details = Details {
        notes: String::new(),
        lineup: lineup_for(source, new.kind),
        published: None,
        kind: details.kind,
        date: details.date,
        event: details.event,
        from: Some(source.id.clone()),
        ..source.details.clone()
    };
    Some((id.clone(), vec![copy, SetlistAction::SetDetails { setlist: id, details }]))
}

/// Who's on a copy of `source`: the same people, but none on a template.
fn lineup_for(source: &Setlist, kind: Kind) -> setlist::Lineup {
    if kind == Kind::Template {
        setlist::Lineup::default()
    } else {
        source.details.lineup.clone()
    }
}

/// A copy of `source` on the same day, named as nothing else is, and its id.
#[must_use]
pub fn duplicate(setlists: &Setlists, source: &Setlist) -> (SetlistId, Vec<SetlistAction>) {
    let name = free_name(setlists, &format!("{} copy", source.name));
    let id = free_id(setlists, &name, None);
    let copy = SetlistAction::DuplicateSetlist {
        setlist: source.id.clone(),
        id: id.clone(),
        name,
    };
    (id, vec![copy])
}

/// `source` kept as a template: its running order, with no day and no band.
#[must_use]
pub fn template(setlists: &Setlists, source: &Setlist) -> Option<(SetlistId, Vec<SetlistAction>)> {
    make(
        setlists,
        &NewSet {
            name: free_name(setlists, &format!("{} (template)", source.name)),
            kind: Kind::Template,
            from: Some(source.id.clone()),
            ..NewSet::default()
        },
    )
}

/// The recurring events, by name.
#[must_use]
pub fn recurring(setlists: &Setlists) -> Vec<&Event> {
    let mut found: Vec<&Event> = setlists.events().filter(|event| event.is_recurring()).collect();
    found.sort_by_key(|event| event.name.to_lowercase());
    found
}

/// How far ahead a meeting to plan is looked for, days.
const AHEAD: i64 = 60;

/// `event`'s next meeting from `today` that has no songs planned.
#[must_use]
pub fn next_unplanned(setlists: &Setlists, event: &Event, today: Date) -> Option<Date> {
    let days = &event.recurs.as_ref()?.days;
    (0..AHEAD)
        .map(|ahead| crate::date_of(crate::days_of(today) + ahead))
        .filter(|date| u8::try_from((crate::days_of(*date) + 4).rem_euclid(7)).is_ok_and(|day| days.contains(&day)))
        .find(|date| {
            setlists
                .get(&SetlistId(event.occurrence(*date)))
                .is_none_or(|set| set.songs().next().is_none())
        })
}

/// `event`'s last set with songs before `date`: "last time's".
#[must_use]
pub fn last_time<'s>(setlists: &'s Setlists, event: &EventId, date: Date) -> Option<&'s Setlist> {
    let (_, meetings) = setlists.occurrences(event);
    let day = |set: &Setlist| set.details.date.map(crate::days_of);
    meetings
        .into_iter()
        .filter(|set| set.songs().next().is_some() && day(set).is_some_and(|day| day < crate::days_of(date)))
        .max_by_key(|set| day(set))
}

/// `setlist` named `name`; none when that changes nothing or names nothing.
#[must_use]
pub fn rename(setlist: &Setlist, name: &str) -> Option<SetlistAction> {
    let name = named(name)?;
    (name != setlist.name).then(|| SetlistAction::RenameSetlist {
        setlist: setlist.id.clone(),
        name,
    })
}

/// `setlist`'s details after `change`, and only what it changed: the rest
/// stays as another device left it. None when that changes nothing.
#[must_use]
pub fn details(setlist: &Setlist, change: impl FnOnce(&mut Details)) -> Option<SetlistAction> {
    let mut details = setlist.details.clone();
    change(&mut details);
    (details != setlist.details).then(|| SetlistAction::ChangeDetails {
        setlist: setlist.id.clone(),
        from: setlist.details.clone(),
        to: details,
    })
}

/// `2026-12-20` as a date.
#[must_use]
pub fn parse_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let date = Date {
        year: parts.next()?.parse().ok()?,
        month: parts.next()?.parse().ok()?,
        day: parts.next()?.parse().ok()?,
    };
    date.is_valid().then_some(date)
}

/// `date` as a date field has it.
#[must_use]
pub fn date_text(date: Option<Date>) -> String {
    date.map_or_else(String::new, |date| format!("{:04}-{:02}-{:02}", date.year, date.month, date.day))
}

/// `18:30`, `6:30 PM` or `6pm` as a time of day.
#[must_use]
pub fn parse_time(text: &str) -> Option<TimeOfDay> {
    let text = text.trim().to_ascii_lowercase().replace('.', "");
    let half = |half: &str| text.strip_suffix(half).map(str::trim_end);
    let (said, after_noon) = match (half("am"), half("pm")) {
        (Some(said), _) => (said, Some(false)),
        (_, Some(said)) => (said, Some(true)),
        _ => (text.as_str(), None),
    };
    // An hour alone is a time only with its half of the day.
    let (hour, minute) = said.split_once(':').or_else(|| after_noon.map(|_| (said, "0")))?;
    let hour: u8 = hour.trim().parse().ok()?;
    let hour = match after_noon {
        None => hour,
        Some(after_noon) if (1..=12).contains(&hour) => hour % 12 + if after_noon { 12 } else { 0 },
        Some(_) => return None,
    };
    let time = TimeOfDay {
        hour,
        minute: minute.trim().parse().ok()?,
    };
    time.is_valid().then_some(time)
}

/// `time` as a time field has it.
#[must_use]
pub fn time_text(time: Option<TimeOfDay>) -> String {
    time.map_or_else(String::new, |time| format!("{}:{:02}", time.hour, time.minute))
}

/// Whether `set`, or a song in it, is what `query` looks for.
#[must_use]
pub fn finds(set: &Setlist, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    set.name.to_lowercase().contains(&query) || set.songs().any(|entry| entry.piece.title().to_lowercase().contains(&query))
}

fn named(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// `name`, else numbered from 2, as no set is named.
fn free_name(setlists: &Setlists, name: &str) -> String {
    let taken = |name: &str| setlists.setlists().any(|set| set.name == name);
    std::iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name} {n}")))
        .find(|name| !taken(name))
        .unwrap_or_else(|| name.to_owned())
}

/// An id for a set named `name` on `date` that no set has.
fn free_id(setlists: &Setlists, name: &str, date: Option<Date>) -> SetlistId {
    // Room for the day and a number under the longest an id can be.
    let slug: String = song::slug(name).unwrap_or_else(|| "setlist".to_owned()).chars().take(48).collect();
    let base = match date {
        Some(date) => format!("{slug}_{}", date_text(Some(date))),
        None => slug,
    };
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .map(SetlistId)
        .find(|id| setlists.get(id).is_none())
        .unwrap_or(SetlistId(base))
}
