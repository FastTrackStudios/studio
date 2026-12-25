//! What was changed here and isn't on Drive yet, action by action: kept on
//! the device ([`Waiting::to_json`]) so a page closed with no connection
//! loses none, and done again on top when another device's change to the
//! same file came first ([`Waiting::again`]): a set changed on two devices
//! has both, entry by entry.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use setlist::{Details, EntryId, EventId, Piece, SetlistAction, SetlistError, SetlistId, SetlistStore, Setlists, Slot, SlotItem};
use song::SongId;
use text_files::{Files as _, InMemory};

/// One action done here, and what it did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Made {
    action: SetlistAction,
    /// The entry it added: another device may have given its number to another.
    added: Option<EntryId>,
    /// The files it changed and that aren't written yet, each as it was
    /// after ([`mark`]).
    files: BTreeMap<PathBuf, u64>,
    /// What the entry it's about was: another device may have taken that one
    /// out and given its number to another.
    #[serde(default)]
    about: Option<String>,
    /// What it wrote over whole ([`over`]).
    #[serde(default)]
    over: Option<Value>,
}

/// A chart of this device's that sets made here with nobody signed in play,
/// as a song called `title`: a project of the account's once somebody is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OwnChart {
    /// Which it is, to the app.
    pub(crate) key: String,
    pub(crate) title: String,
    /// The song's id, as the sets have it.
    pub(crate) song: SongId,
}

/// The actions not on Drive yet, in the order they were done.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    made: Vec<Made>,
    #[serde(default)]
    pub(crate) charts: Vec<OwnChart>,
    /// Projects made here of those charts, by file, not on Drive yet.
    #[serde(default)]
    projects: BTreeMap<PathBuf, String>,
}

impl Waiting {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.made.is_empty() && self.charts.is_empty() && self.projects.is_empty()
    }

    /// `action` done on `store`, to wait until its files are written.
    ///
    /// # Errors
    ///
    /// The store refused it: nothing changed.
    pub(crate) fn act<S: InMemory + SetlistStore>(&mut self, store: &S, action: SetlistAction) -> Result<(), SetlistError> {
        let made = done(store, parted(store, action))?;
        self.made.extend((!made.files.is_empty()).then_some(made));
        Ok(())
    }

    /// `other`'s after these.
    pub(crate) fn join(&mut self, other: Waiting) {
        self.made.extend(other.made);
        self.charts.extend(other.charts);
        self.projects.extend(other.projects);
    }

    /// `path` is on Drive with `text`: what was done up to it no longer waits.
    pub(crate) fn written(&mut self, path: &Path, text: &str) {
        if self.projects.get(path).is_some_and(|project| project == text) {
            self.projects.remove(path);
        }
        let mark = mark(text);
        let Some(last) = self.made.iter().rposition(|made| made.files.get(path) == Some(&mark)) else {
            return;
        };
        for made in &mut self.made[..=last] {
            made.files.remove(path);
        }
        self.made.retain(|made| !made.files.is_empty());
    }

    /// `path` was read again from Drive into `store` (none: all of it was):
    /// what waited to be written to it done again on top. Those that can't be any more (the
    /// entry was taken out there) are let go, and how many said.
    pub(crate) fn again<S: InMemory + SetlistStore>(&mut self, store: &S, path: Option<&Path>) -> usize {
        // The songs first: the sets play them. One there already is there.
        let waited = std::mem::take(&mut self.projects);
        for (at, text) in waited {
            let ours = || put(store, &at, &text) || store.in_memory().read(&at).is_ok_and(|there| there == text);
            if path.map_or_else(ours, |path| path != at) {
                self.projects.insert(at, text);
            }
        }
        for chart in &self.charts {
            // Only its place: the chart is the app's until somebody signs in.
            put(store, &project_file(&chart.title), "");
        }
        let (again, rest): (Vec<Made>, Vec<Made>) = std::mem::take(&mut self.made)
            .into_iter()
            .partition(|made| path.is_none_or(|path| made.files.contains_key(path)));
        self.made = rest;
        // An entry added here may get another number on top of theirs.
        let mut called: BTreeMap<(SetlistId, EntryId), EntryId> = BTreeMap::new();
        let mut lost = 0;
        for was in again {
            let action = renumbered(was.action, &called);
            if was.about.is_some() && about(store, &action) != was.about {
                lost += 1;
                continue;
            }
            let set = subject(&action).map(|(set, _)| set);
            let (action, is_whole) = on_top(store, action, was.over.as_ref());
            lost += usize::from(!is_whole);
            match done(store, action) {
                Ok(now) => {
                    if let (Some(set), Some(was), Some(new)) = (set, was.added, now.added) {
                        called.insert((set, was), new);
                    }
                    self.made.extend((!now.files.is_empty()).then_some(now));
                }
                // Made there too: what was put in it follows.
                Err(SetlistError::SetlistTaken { .. }) => {}
                Err(_) => lost += 1,
            }
        }
        lost
    }

    /// Made beside what `store` has, for [`Waiting::again`]: a set or a show
    /// whose id is taken there gets one of its own, and people and teams
    /// there already stay as they are there.
    /// Each chart is a song of its own with the project `project` makes of it:
    /// where that is, by the chart's key.
    pub(crate) fn beside<S: InMemory + SetlistStore>(&mut self, store: &S, project: &dyn Fn(&str) -> String) -> Vec<(String, PathBuf)> {
        let there = store.setlists();
        let mut ids = Ids::default();
        let mut went = Vec::new();
        for chart in std::mem::take(&mut self.charts) {
            let title = free_title(store, &chart.title);
            let text = project(&chart.key);
            let file = project_file(&title);
            put(store, &file, &text);
            went.push((chart.key, file.clone()));
            self.projects.insert(file, text);
            if let Some(song) = song_called(store, &title) {
                ids.songs.insert(chart.song.0, song.0);
            }
        }
        self.made.retain_mut(|made| {
            // The song its entry plays is called as the entry has it.
            made.about.iter_mut().for_each(|about| *about = called(&ids.songs, about));
            ids.renamed(&there, &mut made.action)
        });
        went
    }

    /// Every file something waits to be written to.
    pub(crate) fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.made.iter().flat_map(|made| made.files.keys().cloned()).collect();
        files.extend(self.projects.keys().cloned());
        files.sort();
        files.dedup();
        files
    }

    /// As the device keeps it.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// What a device kept; none when it doesn't read.
    #[must_use]
    pub fn from_json(json: &[u8]) -> Option<Waiting> {
        serde_json::from_slice(json).ok()
    }
}

/// `action` done on `store`, and what it changed.
fn done<S: InMemory + SetlistStore>(store: &S, action: SetlistAction) -> Result<Made, SetlistError> {
    let texts = || -> BTreeMap<PathBuf, u64> {
        let files = store.in_memory();
        let listed = files.listed().into_iter().filter(|(_, known)| *known);
        listed
            .filter_map(|(path, _)| {
                let text = files.read(&path).ok()?;
                Some((path, mark(&text)))
            })
            .collect()
    };
    let last = |set: &SetlistId| {
        let sets = store.setlists();
        sets.get(set).and_then(|set| set.entries.iter().map(|entry| entry.id).max())
    };
    let adds = match &action {
        SetlistAction::AddEntry { setlist, .. } | SetlistAction::AddReferenceSong { setlist, .. } => Some(setlist.clone()),
        _ => None,
    };
    let (before, about, over) = (texts(), about(store, &action), over(store, &action));
    store.execute(action.clone())?;
    let files = texts().into_iter().filter(|(path, now)| before.get(path) != Some(now)).collect();
    Ok(Made {
        action,
        added: adds.and_then(|set| last(&set)),
        files,
        about,
        over,
    })
}

/// What `action` writes over whole: an entry's notes, or a person (`false`:
/// there's none yet).
fn over<S: SetlistStore>(store: &S, action: &SetlistAction) -> Option<Value> {
    let sets = store.setlists();
    match action {
        SetlistAction::SetEntryNotes { setlist, entry, .. } => Some(Value::String(sets.get(setlist)?.entry(*entry)?.notes.clone())),
        SetlistAction::PutPerson { person } => match sets.person(&person.key) {
            Some(there) => serde_json::to_value(there).ok(),
            None => Some(Value::Bool(false)),
        },
        _ => None,
    }
}

/// `action`, done over `was`, as it is on top of what another device made of
/// that since: with both. False: something of it had to give way.
fn on_top<S: SetlistStore>(store: &S, action: SetlistAction, was: Option<&Value>) -> (SetlistAction, bool) {
    let (Some(was), Some(there)) = (was, over(store, &action)) else {
        return (action, true);
    };
    if *was == there {
        return (action, true);
    }
    match (action, was, &there) {
        (SetlistAction::SetEntryNotes { setlist, entry, notes }, Value::String(was), Value::String(there)) => {
            let notes = both_notes(was, there, &notes);
            (SetlistAction::SetEntryNotes { setlist, entry, notes }, true)
        }
        (SetlistAction::PutPerson { person }, was, Value::Object(there)) => {
            let Ok(Value::Object(ours)) = serde_json::to_value(&person) else {
                return (SetlistAction::PutPerson { person }, true);
            };
            let is_empty = |value: &Value| value.is_null() || value.as_str() == Some("") || value.as_array().is_some_and(Vec::is_empty);
            let is_same = |one: &Value, other: &Value| one == other || (is_empty(one) && is_empty(other));
            let (mut both, mut is_whole) = (there.clone(), true);
            for (field, ours) in ours {
                let (was, theirs) = (was.get(&field).unwrap_or(&Value::Null), there.get(&field).unwrap_or(&Value::Null));
                if is_same(&ours, was) || is_same(&ours, theirs) {
                    continue;
                }
                if is_same(theirs, was) {
                    both.insert(field, ours);
                } else if let ("notes", Some(theirs), Some(ours)) = (&*field, theirs.as_str(), ours.as_str()) {
                    both.insert(field, both_notes(was.as_str().unwrap_or(""), theirs, ours).into());
                } else {
                    is_whole = false;
                }
            }
            let person = serde_json::from_value(Value::Object(both)).unwrap_or(person);
            (SetlistAction::PutPerson { person }, is_whole)
        }
        (action, ..) => (action, true),
    }
}

/// `ours`, written over `was`, with what another device wrote `there` since:
/// on one line, as the field they're typed in is.
fn both_notes(was: &str, there: &str, ours: &str) -> String {
    const AND: &str = " / ";
    let theirs = there.strip_suffix(was).and_then(|there| there.strip_suffix(AND)).unwrap_or(there);
    let has_ours = theirs.split(AND).any(|part| part == ours);
    match (theirs, ours) {
        ("", ours) => ours.to_owned(),
        (theirs, "") => theirs.to_owned(),
        // Written there already, the answer lost on its way.
        (theirs, _) if has_ours => theirs.to_owned(),
        (theirs, ours) => format!("{theirs}{AND}{ours}"),
    }
}

/// What the entry `action` is about is now: its song, or what it's called.
fn about<S: SetlistStore>(store: &S, action: &SetlistAction) -> Option<String> {
    let (set, entry) = subject(action)?;
    let sets = store.setlists();
    Some(match &sets.get(&set)?.entry(entry?)?.piece {
        Piece::Song { song, .. } => song.0.clone(),
        other => other.title(),
    })
}

/// `action`, said as only what it changes: done again, it leaves what
/// another device changed of the rest.
fn parted<S: SetlistStore>(store: &S, action: SetlistAction) -> SetlistAction {
    let now = |set: &SetlistId| store.setlists().get(set).map(|set| set.details.clone());
    match action {
        SetlistAction::SetDetails { setlist, details } => match now(&setlist) {
            Some(from) => SetlistAction::ChangeDetails {
                setlist,
                from,
                to: details,
            },
            None => SetlistAction::SetDetails { setlist, details },
        },
        SetlistAction::SetLineup { setlist, lineup } => match now(&setlist) {
            Some(from) => {
                let to = Details { lineup, ..from.clone() };
                SetlistAction::ChangeDetails { setlist, from, to }
            }
            None => SetlistAction::SetLineup { setlist, lineup },
        },
        other => other,
    }
}

/// The set `action` is about, and the entry.
fn subject(action: &SetlistAction) -> Option<(SetlistId, Option<EntryId>)> {
    #[derive(Deserialize)]
    struct About {
        setlist: SetlistId,
        entry: Option<EntryId>,
    }
    let about: About = serde_json::from_value(serde_json::to_value(action).ok()?).ok()?;
    Some((about.setlist, about.entry))
}

/// `action` on the entry as it is `called` now.
fn renumbered(action: SetlistAction, called: &BTreeMap<(SetlistId, EntryId), EntryId>) -> SetlistAction {
    let new = subject(&action).and_then(|(set, entry)| called.get(&(set, entry?)));
    let changed = new.and_then(|new| {
        let mut value = serde_json::to_value(&action).ok()?;
        *value.get_mut("entry")? = serde_json::to_value(new).ok()?;
        serde_json::from_value(value).ok()
    });
    changed.unwrap_or(action)
}

/// Where the project of a song called `title` is.
fn project_file(title: &str) -> PathBuf {
    let name = song::folder_for(title).map_or_else(|| "Song".to_owned(), |folder| folder.as_str().replace('/', " "));
    crate::folders().songs.join(&name).join(format!("{name}.session"))
}

/// `text` in `store` at `path`, where nothing is. Whether it was put there.
fn put<S: InMemory>(store: &S, path: &Path, text: &str) -> bool {
    let files = store.in_memory();
    !files.exists(path) && files.write(path, text).is_ok()
}

/// A place for the song `title` in `store`, its project not there yet; its id.
pub(crate) fn place_of<S: InMemory + SetlistStore>(store: &S, title: &str) -> Option<SongId> {
    put(store, &project_file(title), "");
    song_called(store, title)
}

/// `title`, numbered when a song there has its folder.
pub(crate) fn free_title<S: InMemory>(store: &S, title: &str) -> String {
    let taken = |title: &String| project_file(title).parent().is_some_and(|folder| store.in_memory().exists(folder));
    std::iter::once(title.to_owned())
        .chain((2..).map(|n| format!("{title} {n}")))
        .find(|title| !taken(title))
        .unwrap_or_else(|| title.to_owned())
}

/// The song whose project [`project_file`] is.
pub(crate) fn song_called<S: SetlistStore>(store: &S, title: &str) -> Option<SongId> {
    let folder = song::folder_for(title)?;
    let library = store.library();
    library
        .songs()
        .find(|placed| placed.folder == folder)
        .map(|placed| placed.song.id.clone())
}

/// The ids of what was made elsewhere, as they are called beside what's there.
#[derive(Default)]
struct Ids {
    songs: BTreeMap<String, String>,
    sets: BTreeMap<String, String>,
    events: BTreeMap<String, String>,
}

impl Ids {
    /// `action` on the ids as they are called now. False: it's about
    /// something `there` has already, which stays as it is.
    fn renamed(&mut self, there: &Setlists, action: &mut SetlistAction) -> bool {
        match action {
            SetlistAction::CreateSetlist { id, name, .. } => {
                let taken = |id: &str| there.get(&SetlistId(id.to_owned())).is_some();
                self.sets.insert(id.0.clone(), free(&id.0, &self.sets, taken));
                *name = free_name(there, name);
            }
            SetlistAction::DuplicateSetlist { id, name, .. } => {
                let taken = |id: &str| there.get(&SetlistId(id.to_owned())).is_some();
                self.sets.insert(id.0.clone(), free(&id.0, &self.sets, taken));
                *name = free_name(there, name);
            }
            SetlistAction::PutEvent { event } if !self.events.contains_key(&event.id.0) => {
                let taken = |id: &str| there.event(&EventId(id.to_owned())).is_some();
                self.events.insert(event.id.0.clone(), free(&event.id.0, &self.events, taken));
            }
            SetlistAction::PutPerson { person } => return there.person(&person.key).is_none(),
            SetlistAction::RemovePerson { person } => return there.person(person).is_none(),
            SetlistAction::PutTeam { team } => return there.team(&team.id).is_none(),
            SetlistAction::RemoveTeam { team } => return there.team(team).is_none(),
            _ => {}
        }
        match action {
            SetlistAction::CreateSetlist { details, .. } | SetlistAction::SetDetails { details, .. } => self.in_details(details),
            SetlistAction::ChangeDetails { from, to, .. } => {
                self.in_details(from);
                self.in_details(to);
            }
            SetlistAction::PutEvent { event } => {
                self.event(&mut event.id);
                event.of.iter_mut().for_each(|of| self.event(of));
                event.order.iter_mut().for_each(|slot| self.in_slot(slot));
            }
            SetlistAction::AddSlot { slot, .. } => self.in_slot(slot),
            SetlistAction::AddEntry {
                piece: Piece::Song { song, .. },
                ..
            } => song.0 = called(&self.songs, &song.0),
            _ => {}
        }
        // The ids an action names itself, whatever the action.
        let Ok(mut value) = serde_json::to_value(&*action) else {
            return false;
        };
        for (key, ids) in [("setlist", &self.sets), ("id", &self.sets), ("event", &self.events)] {
            if let Some(serde_json::Value::String(id)) = value.get_mut(key) {
                *id = called(ids, id);
            }
        }
        match serde_json::from_value(value) {
            Ok(renamed) => *action = renamed,
            Err(_) => return false,
        }
        true
    }

    fn in_details(&self, details: &mut Details) {
        details.event.iter_mut().for_each(|event| self.event(event));
        details.from.iter_mut().for_each(|from| self.set(from));
    }

    fn in_slot(&self, slot: &mut Slot) {
        for item in &mut slot.items {
            if let SlotItem::Set { setlist } = item {
                self.set(setlist);
            }
        }
    }

    fn set(&self, id: &mut SetlistId) {
        id.0 = called(&self.sets, &id.0);
    }

    fn event(&self, id: &mut EventId) {
        id.0 = called(&self.events, &id.0);
    }
}

fn called(ids: &BTreeMap<String, String>, id: &str) -> String {
    ids.get(id).cloned().unwrap_or_else(|| id.to_owned())
}

/// `id`, or the first of `id-2`, `id-3`… neither `taken` nor given already.
fn free(id: &str, given: &BTreeMap<String, String>, taken: impl Fn(&str) -> bool) -> String {
    // Room for a number under the longest an id can be.
    let short: String = id.chars().take(58).collect();
    std::iter::once(id.to_owned())
        .chain((2..).map(|n| format!("{short}-{n}")))
        .find(|id| !taken(id) && !given.values().any(|given| given == id))
        .unwrap_or_else(|| id.to_owned())
}

/// `name`, numbered when a set there has it.
fn free_name(there: &Setlists, name: &str) -> String {
    std::iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name} {n}")))
        .find(|name| !there.setlists().any(|set| set.name == *name))
        .unwrap_or_else(|| name.to_owned())
}

/// A text's mark (FNV-1a): the same in every build, as the device keeps it.
fn mark(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |mark, byte| {
        (mark ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::both_notes;

    #[test]
    fn notes_written_on_two_devices_have_both_and_each_once() {
        for (was, there, ours, both) in [
            ("", "Slower", "Capo", "Slower / Capo"),
            ("Capo", "Slower / Capo", "Capo 2", "Slower / Capo 2"),
            ("Capo", "No Capo", "Capo 2", "No Capo / Capo 2"),
            ("", "Slower", "", "Slower"),
            ("Capo", "Slower / Capo", "", "Slower"),
            ("Capo", "", "Capo 2", "Capo 2"),
            // Both landed already, and are done again.
            ("", "Capo 2", "Capo", "Capo 2 / Capo"),
            ("Capo", "Capo 2 / Capo", "Capo 2", "Capo 2"),
        ] {
            assert_eq!(both_notes(was, there, ours), both, "{was:?} {there:?} {ours:?}");
        }
    }
}
