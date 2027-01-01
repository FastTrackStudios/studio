//! The account's charts in Keyflow's window: its songs as the entries Home
//! lists (read when opened), where a new chart goes (a song), and how the
//! open chart is kept (soon after the last change, said in the status line).
//! The rules are `keyflow-drive`'s; this is what hands them to the window.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, DriveError};
use futures_util::lock::Mutex;
use keyflow_drive::{Account, Debounce, Listed, Looked, ReadError, Saved};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::state::{Entry, Keyflow, new_chart_text};
use keyflow_pages::supply::{Banner, Brought, Placer, Reader, Saving, Supply, Taken, Taker};
use project::Project as _;

use crate::rooms::Rooms;
use crate::unwritten::Unwritten;

/// How long after the last change the song is written.
pub const SAVE_AFTER_MS: u32 = 800;
/// How long after a write that failed it is tried again.
pub const AGAIN_AFTER_MS: u32 = 10_000;

/// How often, and how many times, it's looked at who is to write a shared chart.
const SHARED_LOOK_MS: u32 = 100;
const SHARED_LOOKS: usize = 50;
/// How often opening a song looks whether its last change is written yet.
const LOOK_AGAIN_MS: u32 = 50;

/// What of the open charts isn't written yet, by song: the keeper's to write,
/// and what opening a song again gives before what Drive has.
pub type Unsaved = Rc<Debounce<OpenChart>>;

/// `songs` as Home lists them: by name, not read.
#[must_use]
pub fn entries(songs: &[Listed]) -> Vec<Entry> {
    songs
        .iter()
        .map(|song| Entry {
            title: song.title.clone(),
            from: song.path.as_str().to_owned(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        })
        .collect()
}

/// A song as an entry once read (or made).
fn entry_of(title: &str, from: &DocPath, song: project::ProjectState) -> Entry {
    let text = session_chart::open(&song)
        .map(|document| session_chart::text_of(&song, &document))
        .unwrap_or_default();
    Entry {
        title: title.to_owned(),
        from: from.as_str().to_owned(),
        text,
        song: Some(Box::new(song)),
        snippet: false,
        unread: false,
    }
}

/// The charts filed before they were named, listed by the title they have
/// been given since: the folder a song is in keeps its first name. Each is
/// read to know; one that can't be stays listed as it's filed.
pub async fn name_the_unnamed<D: DriveAccess>(account: Account<D>, keyflow: Keyflow) {
    let mut library = keyflow.library;
    let unnamed: Vec<String> = library
        .peek()
        .iter()
        .filter(|entry| entry.unread && keyflow_pages::naming::is_unnamed(&entry.title))
        .map(|entry| entry.from.clone())
        .collect();
    for from in unnamed {
        let Some(path) = DocPath::new(&from) else { continue };
        let Some(title) = account.title(&path).await else { continue };
        // Named here meanwhile: that is newer.
        let listed = |entry: &&mut Entry| entry.from == from && keyflow_pages::naming::is_unnamed(&entry.title);
        if let Some(entry) = library.write().iter_mut().find(listed) {
            entry.title = title;
        }
    }
}

/// What the window is given of the account: how a listed song is read, where a
/// new chart goes, and what Home says above the library.
pub fn supply<D: DriveAccess + Clone + 'static>(account: &Account<D>, unsaved: &Unsaved, banner: Banner) -> Supply {
    let (reading, unsaved) = (account.clone(), unsaved.clone());
    let read = Reader(Rc::new(move |entry: &Entry| {
        let (account, unsaved, entry) = (reading.clone(), unsaved.clone(), entry.clone());
        Box::pin(async move {
            let path = DocPath::new(&entry.from).ok_or_else(|| format!("{} is no place on Drive", entry.from))?;
            let changed_here = || unsaved.waiting(&entry.from).and_then(|chart| chart.song);
            loop {
                // A write under way may merge someone's change in: what it leaves is what's opened.
                while unsaved.writing(&entry.from) {
                    web_page::sleep(LOOK_AGAIN_MS).await;
                }
                if let Some(song) = changed_here() {
                    return Ok(entry_of(&entry.title, &path, *song));
                }
                let song = account.open(&path).await.map_err(|why| why.to_string())?;
                // Changed here while it was read: that is newer than what was read.
                if !unsaved.writing(&entry.from) && changed_here().is_none() {
                    return Ok(entry_of(&entry.title, &path, song));
                }
            }
        })
    }));
    let making = account.clone();
    let place = Placer(Rc::new(move |library: &[Entry], name: &str| {
        let taken = |path: &DocPath| library.iter().any(|entry| entry.from == path.as_str());
        // Filed under the next free name; the chart itself has no title until it's given one.
        let created = making.create(name, |_| new_chart_text(), taken).map_err(|why| why.to_string())?;
        Ok(entry_of(&created.title, &created.held.path, created.held.state))
    }));
    let taking = account.clone();
    let take = Taker(Rc::new(move |library: &[Entry], brought: &Brought| {
        let taken = |path: &DocPath| library.iter().any(|entry| entry.from == path.as_str());
        let created = taking
            .create(&brought.title, |_| brought.text.clone(), taken)
            .map_err(|why| why.to_string())?;
        // The song is checked against the file: what the typed document doesn't hold is said.
        let changes = keyflow_drive::what_changed(&brought.text, &created.held.state, &created.title);
        Ok(Taken {
            entry: entry_of(&created.title, &created.held.path, created.held.state),
            lost: changes.lost,
            notes: changes.notes,
        })
    }));
    Supply {
        read: Some(read),
        place: Some(place),
        banner: Some(banner),
        take: Some(take),
        ..Supply::default()
    }
}

/// The charts kept on Drive as they change.
pub struct Keeper<D, S> {
    account: Account<D>,
    /// Where each is put away until it is written.
    unwritten: Unwritten<S>,
    /// Held while the device is told, so what it keeps last is what is true last.
    telling: Mutex<()>,
    keyflow: Keyflow,
    unsaved: Unsaved,
    rooms: Option<Rooms>,
    /// Whether a failed write is waiting to be tried again.
    again: Cell<bool>,
    /// Songs Drive refused a write to: not tried again (they are not this person's to change).
    refused: RefCell<BTreeSet<String>>,
    /// What a merge or a copy said, until a plain write follows: what the merge did to the window
    /// is itself a change, written as nothing, and must not wipe the notice.
    said: RefCell<Option<Saving>>,
}

/// Why a chart wasn't written.
enum NotKept {
    /// It can be tried again as it is (Drive wasn't reached, the sign-in ran out).
    Yet(Saving),
    /// It can't: it stays in this page only.
    Ever(Saving),
    /// Drive takes no write to it from this person: it stays on this device
    /// until they decide what becomes of it.
    Refused,
}

impl<D: DriveAccess + Clone + 'static, S: Device + 'static> Keeper<D, S> {
    #[must_use]
    pub fn new(account: Account<D>, keyflow: Keyflow, unsaved: Unsaved, unwritten: Unwritten<S>, rooms: Option<Rooms>) -> Rc<Keeper<D, S>> {
        Rc::new(Keeper {
            account,
            unwritten,
            telling: Mutex::default(),
            keyflow,
            unsaved,
            rooms,
            again: Cell::new(false),
            refused: RefCell::default(),
            said: RefCell::default(),
        })
    }

    /// The chart changed: written when no more changes follow for a moment.
    pub fn changed(self: &Rc<Self>, chart: OpenChart) {
        let mut saving = self.keyflow.saving;
        // A merge or a copy stays said until a plain write follows.
        if self.said.borrow().is_none() {
            saving.set(Saving::Saving);
        }
        let song = chart.from.clone();
        let ticket = self.unsaved.changed(&song, chart);
        let this = self.clone();
        dioxus::core::spawn_forever(async move {
            web_page::sleep(SAVE_AFTER_MS).await;
            if this.unsaved.due(ticket) {
                // Before the write: one still under way may take long, or never end.
                this.put_away(&song).await;
                this.flush().await;
            }
        });
    }

    /// The device keeps the song at `at` as it is here while that isn't
    /// written, and nothing of it once it is. Whether it could.
    pub async fn put_away(&self, at: &str) -> bool {
        let _telling = self.telling.lock().await;
        match self.unsaved.latest(at) {
            Some(chart) => self.unwritten.put(&self.account, at, &chart).await,
            None => {
                self.unwritten.done(at).await;
                true
            }
        }
    }

    /// What an earlier page put away, if anything, written now.
    pub fn resume(self: &Rc<Self>) {
        if self.unsaved.settled() {
            return;
        }
        let this = self.clone();
        dioxus::core::spawn_forever(async move {
            let mut saving = this.keyflow.saving;
            saving.set(Saving::Saving);
            this.flush().await;
        });
    }

    /// What's waiting written, one song at a time, then what changed meanwhile.
    pub async fn flush(self: &Rc<Self>) {
        let mut saving = self.keyflow.saving;
        let mut next = self.unsaved.begin();
        while let Some((song, chart)) = next {
            let kept = self.put_away(&song).await;
            let mut refused = false;
            let said = match self.write(&song, &chart, kept).await {
                // Nothing to write (what a merge made the window read again): what was said stands.
                Ok(None) => self.said.borrow().clone().unwrap_or(Saving::Saved),
                Ok(Some(said)) => {
                    *self.said.borrow_mut() = matches!(said, Saving::Merged | Saving::KeptAs(_)).then(|| said.clone());
                    said
                }
                Err(NotKept::Ever(said)) => said,
                Err(NotKept::Refused) => {
                    refused = true;
                    read_only(kept)
                }
                Err(NotKept::Yet(said)) => {
                    self.unsaved.failed();
                    saving.set(said);
                    self.try_again_later();
                    return;
                }
            };
            // Changed again while it was written: Saving until that is too.
            if self.unsaved.settled() || matches!(said, Saving::Failed(_) | Saving::Waiting(_)) {
                saving.set(said);
            }
            // Refused, it's here still: opened again it has it, and the device keeps it.
            next = if refused { self.unsaved.refuse() } else { self.unsaved.done() };
            self.put_away(&song).await;
        }
    }

    /// What couldn't be written is tried again in a while, once.
    fn try_again_later(self: &Rc<Self>) {
        if self.again.replace(true) {
            return;
        }
        let this = self.clone();
        dioxus::core::spawn_forever(async move {
            web_page::sleep(AGAIN_AFTER_MS).await;
            this.again.set(false);
            this.flush().await;
        });
    }

    /// `chart` written as the song at `at`; what the status line says of it.
    /// `kept`: the device has it until then.
    async fn write(&self, at: &str, chart: &OpenChart, kept: bool) -> Result<Option<Saving>, NotKept> {
        let never = |why: String| NotKept::Ever(Saving::Failed(why));
        let song = chart.song.clone().ok_or_else(|| never("this chart is not a song".to_owned()))?;
        let path = DocPath::new(at).ok_or_else(|| never(format!("{at} is no place on Drive")))?;
        if self.refused.borrow().contains(at) {
            return Err(NotKept::Refused);
        }
        // A change made elsewhere is done to the page's copy, which is then what's written:
        // the document of the tab it's open in, or, when that has been closed since, the song alone.
        let mut closed = (*song).clone();
        let together = self.rooms.as_ref().and_then(|rooms| rooms.of(at));
        if let Some(together) = &together {
            match shared(together).await {
                Shared::Ours => {}
                Shared::Theirs => return Ok(Some(Saving::Saved)),
                Shared::Unsettled => return Err(NotKept::Yet(Saving::Saving)),
            }
        }
        // Another wrote the file since this device read or wrote it: what it says now is read
        // first, so nothing somebody put back is written over, or taken for written.
        let mut overlaps = false;
        if let Some(together) = &together
            && let Some(base) = self.account.base(&path)
            && !together.room().is_filed(&base)
        {
            let room = together.room().clone();
            let (mine, mut merged) = (room.song().state(), crate::rooms::taking_in(together));
            let looked = self.account.look(&path, &mine, &|text| room.includes(text), &mut merged).await;
            overlaps = matches!(looked, Ok(Looked::Overlaps));
            // Anything else (it's gone, it doesn't read) is for the write to meet.
            if let Err(ReadError::Drive(DriveError::Unreachable { .. })) = looked {
                return Err(NotKept::Yet(match kept {
                    true => Saving::Waiting("No connection. Kept on this device until there is one".to_owned()),
                    false => Saving::Failed("no connection, and no room on this device: leave this page open until it is saved".to_owned()),
                }));
            }
        }
        // As it is by now: others' changes with it, and nothing older than what they have.
        let song = match &together {
            Some(together) => {
                let now = together.room().song().state();
                together.room().writes(&now);
                Box::new(now)
            }
            None => song,
        };
        let mut merged = |actions: Vec<project::ProjectAction>, theirs: &project::ProjectState| {
            if let Some(together) = &together {
                let now = crate::rooms::taking_in(together)(actions, theirs)?;
                self.unsaved.amend(at, |later| {
                    if let Some(song) = &mut later.song {
                        **song = now.clone();
                    }
                });
                return Some(now);
            }
            // Changed here since: written next, over what this leaves, so it takes theirs too.
            self.unsaved.amend(at, |later| {
                if let Some(song) = &mut later.song
                    && let Ok(both) = song.apply_all(&actions)
                {
                    **song = both;
                }
            });
            if self.keyflow.is_open(at) {
                let live = self.keyflow.live_of(at)?;
                live.project.execute_all(actions).ok()?;
                Some(live.project.latest().project)
            } else {
                closed = closed.apply_all(&actions).ok()?;
                Some(closed.clone())
            }
        };
        let holds = |text: &str| together.as_ref().is_some_and(|together| together.room().includes(text));
        let written = if overlaps || together.as_ref().is_some_and(|together| together.room().is_apart()) {
            self.account.keep_apart(&path, &song).await
        } else {
            self.account.write_together(&path, *song, &holds, &mut merged).await
        };
        if let (Some(together), Ok(Saved::Unchanged | Saved::Written | Saved::Merged { .. } | Saved::Copied { .. })) = (&together, &written)
            && let Some(now) = self.account.base(match &written {
                Ok(Saved::Copied { path, .. }) => path,
                _ => &path,
            })
        {
            together.room().wrote(&now);
        }
        match written {
            Ok(Saved::Unchanged) => Ok(None),
            Ok(Saved::Written) => Ok(Some(Saving::Saved)),
            Ok(Saved::Merged { .. }) => Ok(Some(Saving::Merged)),
            Ok(Saved::Copied { path: copy, title }) => {
                // The page's version is the copy from here on; the original, opened again, is its own.
                self.unsaved.moved(at, copy.as_str());
                self.keyflow.moved(at, copy.as_str());
                if let Some(rooms) = &self.rooms {
                    rooms.moved(at, copy.as_str());
                }
                let mut library = self.keyflow.library;
                library.write().push(Entry {
                    title: title.clone(),
                    from: copy.as_str().to_owned(),
                    text: String::new(),
                    song: None,
                    snippet: false,
                    unread: true,
                });
                Ok(Some(Saving::KeptAs(title)))
            }
            Err(DriveError::Denied) => {
                self.refused.borrow_mut().insert(at.to_owned());
                // Someone who may writes what is changed together.
                if let Some(together) = &together {
                    together.room().may_only_look();
                }
                Err(NotKept::Refused)
            }
            // Put away on the device meanwhile (`unwritten`).
            Err(DriveError::Unreachable { .. }) => Err(NotKept::Yet(match kept {
                true => Saving::Waiting("No connection. Kept on this device until there is one".to_owned()),
                false => Saving::Failed("no connection, and no room on this device: leave this page open until it is saved".to_owned()),
            })),
            Err(DriveError::SignedOut) => Err(NotKept::Yet(match kept {
                true => Saving::Waiting("You're signed out. Kept on this device: reload the page and sign in to save it".to_owned()),
                false => Saving::Failed(
                    "you're signed out, and there is no room on this device: sign in again in another tab, and leave this one open"
                        .to_owned(),
                ),
            })),
            Err(why) => Err(NotKept::Yet(Saving::Failed(format!(
                "{}: {why}. Trying again shortly",
                chart.title
            )))),
        }
    }
}

/// Whose a shared chart's change is to write.
enum Shared {
    Ours,
    /// Someone else writes the file, and has written all of it.
    Theirs,
    /// Not known yet.
    Unsettled,
}

/// Whose `together`'s file is to write, waited for a moment: who is there has
/// to be heard first, and a change to reach whoever writes it.
async fn shared(together: &keyflow_live_assembly::Together) -> Shared {
    let room = together.room();
    for _ in 0..SHARED_LOOKS {
        if room.is_apart() || (room.is_settled() && room.keeps()) {
            return Shared::Ours;
        }
        if room.is_handed_over() {
            return Shared::Theirs;
        }
        web_page::sleep(SHARED_LOOK_MS).await;
    }
    Shared::Unsettled
}

/// What's said of a song Drive won't take a write to.
/// `kept`: this device has the changes.
fn read_only(kept: bool) -> Saving {
    match kept {
        true => Saving::Waiting("This song is read-only for you. Your changes are kept on this device only".to_owned()),
        false => Saving::Failed("this song is read-only for you, so your changes stay in this page".to_owned()),
    }
}
