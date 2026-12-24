//! The account's setlists, on Studio's own pages in Keyflow's window: read
//! from Drive the first time they're looked at, changed in memory at once
//! and on Drive soon after (`setlist-drive`, the same rules Studio's pages
//! keep them by).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use kept_drive_access::Device;
use keyflow_pages::setlists::{Projects, Setlists, start};
use keyflow_pages::state::Entry;
use launcher_model::editing::{self, Open, Shelf};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RunningOrder};
use launcher_view::editing::Change;
use setlist::{Date, SetlistAction, SetlistId, SetlistStore as _};
use setlist_drive::{Library, PutAway, Saved, doc_path};
use setlist_files::FolderStore;
use text_files::{InMemory as _, MemoryFiles};

/// The setlists over `D`, in memory.
type Over<D> = Library<D, FolderStore<MemoryFiles>>;

/// Why what was changed isn't on Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub why: String,
    /// Drive couldn't be reached: kept here, to be tried again.
    pub again: bool,
}

/// The setlists once they're read.
pub trait Sets {
    fn shelf(&self) -> Shelf;
    fn order(&self, set: &SetlistId) -> Option<RunningOrder>;
    /// # Errors
    ///
    /// Why it was refused, in words.
    fn change(&self, actions: Vec<SetlistAction>) -> Result<(), String>;
    /// What's changed written soon; `told` why it wasn't, or nothing.
    fn keep(&self, told: Box<dyn Fn(Option<Wrong>)>);
    /// Something changed here isn't on Drive yet.
    fn waits(&self) -> bool;
    fn watch(&self, changed: Box<dyn Fn()>) -> Vec<Subscription>;
    /// # Errors
    ///
    /// The song has no project, or Drive has none for it.
    fn project(&self, open: &Open) -> Result<Entry, String>;
}

/// The setlists being read.
pub type Reading = Pin<Box<dyn Future<Output = Result<Rc<dyn Sets>, String>>>>;

/// Reads the account's setlists, when they're first looked at.
#[derive(Clone)]
pub struct Reads(pub Rc<dyn Fn() -> Reading>);

impl PartialEq for Reads {
    fn eq(&self, other: &Reads) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// `org`'s setlists on `drive`; what isn't written there yet is kept on
/// `device`, for `who`.
pub fn reads<D, S>(drive: D, org: OrgId, device: S, who: Option<&str>) -> Reads
where
    D: DriveAccess + Clone + 'static,
    S: Device + Clone + 'static,
{
    let key = format!("setlists/{}/{}", org.0, who.unwrap_or_default());
    Reads(Rc::new(move || {
        let (drive, org, device, key) = (drive.clone(), org.clone(), device.clone(), key.clone());
        Box::pin(async move {
            let opened = open(drive, org)
                .await
                .map_err(|why| format!("Your setlists couldn't be read: {why}"))?;
            let kept = device.get(&key).await;
            opened.resume(kept.as_deref(), put_away(device, key));
            Ok(Rc::new(opened) as Rc<dyn Sets>)
        })
    }))
}

/// # Errors
///
/// Drive refused, or couldn't be reached.
pub async fn open<D: DriveAccess + Clone + 'static>(drive: D, org: OrgId) -> Result<Over<D>, DriveError> {
    setlist_drive::open(drive, org, Rc::new(|_| {}), spawn, |folders, files| {
        let setlist_drive::Folders { songs, setlists } = folders;
        FolderStore::over(setlist_files::Folders { songs, setlists }, files)
    })
    .await
}

/// What waits put away on `device` under `key`, one at a time, the newest last.
fn put_away<S: Device + Clone + 'static>(device: S, key: String) -> PutAway {
    let next: Rc<RefCell<Option<Vec<u8>>>> = Rc::default();
    let putting = Rc::new(Cell::new(false));
    Rc::new(move |json| {
        *next.borrow_mut() = Some(json);
        if putting.replace(true) {
            return;
        }
        let (device, key, next, putting) = (device.clone(), key.clone(), next.clone(), putting.clone());
        spawn(Box::pin(async move {
            loop {
                let Some(json) = next.take() else { break };
                if json.is_empty() {
                    device.remove(&key).await;
                } else {
                    device.put(&key, json).await;
                }
            }
            putting.set(false);
        }));
    })
}

/// `work` on the page's own executor: Drive tells of changes from outside Dioxus.
fn spawn(work: Pin<Box<dyn Future<Output = ()>>>) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(work);
    #[cfg(not(target_arch = "wasm32"))]
    dioxus::core::spawn_forever(work);
}

/// What to say of a save that didn't go through as asked; none when it did.
fn wrong(saved: Result<Saved, DriveError>) -> Option<Wrong> {
    let (why, again) = match saved {
        Ok(saved) if saved.lost > 0 => (
            "Changed elsewhere first, and part of what you changed is no longer in the set".to_owned(),
            false,
        ),
        Ok(saved) if saved.conflicts.is_empty() => return None,
        Ok(_) => (
            "Changed elsewhere first: the set is as it was left there. Make the edit again.".to_owned(),
            false,
        ),
        Err(DriveError::Unreachable { .. }) => ("No connection: the setlist is saved once it is back".to_owned(), true),
        Err(why) => (format!("The setlist isn't saved: {why}"), false),
    };
    Some(Wrong { why, again })
}

impl<D: DriveAccess + Clone + 'static> Sets for Over<D> {
    fn shelf(&self) -> Shelf {
        Shelf {
            setlists: self.store.setlists(),
            library: self.store.library(),
        }
    }

    fn order(&self, set: &SetlistId) -> Option<RunningOrder> {
        let shelf = self.shelf();
        let order = launcher_model::running_order(&self.store.resolve(set.clone()).ok()?, &shelf.library);
        // Each song's own key and tempo, where the set says none.
        editing::amended(&order, &shelf)
    }

    fn change(&self, actions: Vec<SetlistAction>) -> Result<(), String> {
        actions
            .into_iter()
            .try_for_each(|action| Library::change(self, action).map_err(|why| why.to_string()))
    }

    fn keep(&self, told: Box<dyn Fn(Option<Wrong>)>) {
        setlist_drive::save_soon(self, move |saved| told(wrong(saved)));
    }

    fn waits(&self) -> bool {
        Library::waits(self)
    }

    fn watch(&self, changed: Box<dyn Fn()>) -> Vec<Subscription> {
        setlist_drive::watch(self, || false, changed)
    }

    fn project(&self, open: &Open) -> Result<Entry, String> {
        let session = open.session.as_ref().ok_or_else(|| format!("{} has no project yet", open.title))?;
        let folder = setlist_drive::folders().songs.join(session.as_str());
        let named = |path: &Path| path.file_stem().is_some_and(|stem| Some(stem) == folder.file_name());
        let mut sessions: Vec<_> = self
            .store
            .in_memory()
            .listed()
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| path.parent() == Some(&*folder) && path.extension().is_some_and(|kind| kind == "session"))
            .collect();
        sessions.sort_by_key(|path| !named(path));
        let from: DocPath = sessions
            .first()
            .and_then(|path| doc_path(path))
            .ok_or_else(|| format!("{}'s project isn't on Drive", open.title))?;
        Ok(Entry {
            title: open.title.clone(),
            from: from.as_str().to_owned(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        })
    }
}

/// Today where the page is.
#[must_use]
pub fn today() -> Date {
    let now = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX));
    #[cfg(target_arch = "wasm32")]
    let west = js_sys::Date::new_0().get_timezone_offset() as i64;
    #[cfg(not(target_arch = "wasm32"))]
    let west = 0;
    launcher_model::date_of((now - west * 60).div_euclid(86_400))
}

/// Tried again this long after Drive couldn't be reached.
const AGAIN_AFTER_MS: u32 = 5_000;

/// The setlists' pages over what `reads` reads, once they're `looked` at.
/// `today`, as they say it; `said` tells what couldn't be done.
pub fn use_setlists(reads: Option<Reads>, looked: ReadSignal<bool>, today: Date, said: Callback<String>) -> Option<Setlists> {
    let mut home = use_signal(Launcher::default);
    let mut shelf = use_signal(Shelf::default);
    let (mut at, mut order) = (use_signal(start), use_signal(|| None));
    let (up, leaving) = (use_signal(|| None), use_signal(|| None));
    let mut sets = use_signal(|| None::<Rc<dyn Sets>>);
    // Told, while the page is up, what other devices change.
    let mut heard = use_signal(Vec::<Subscription>::new);
    // What the pages show, as the store has it now.
    let refresh = use_callback(move |()| {
        let Some(sets) = sets.peek().clone() else { return };
        let now = sets.shelf();
        home.set(editing::listed(&now, &setlist_drive::folders().songs.display().to_string(), today));
        shelf.set(now);
        let shown = match at.peek().top() {
            Some(Opened::Setlist(id)) => Some(id.clone()),
            _ => None,
        };
        order.set(shown.and_then(|id| sets.order(&id)));
    });
    // How often it was saved: a change saves, and one Drive wasn't there for is saved again.
    let mut tries = use_signal(|| 0_u32);
    let (mut away, mut due) = (use_signal(|| false), use_signal(|| false));
    let told = use_callback(move |wrong: Option<Wrong>| {
        // Said once, not at every try.
        let again = wrong.as_ref().is_some_and(|wrong| wrong.again);
        let was = away.replace(again);
        refresh(());
        let Some(wrong) = wrong else { return };
        if !(again && was) {
            said.call(wrong.why);
        }
        // One wait, however many changes are made in it.
        if again && !due.replace(true) {
            dioxus::prelude::spawn(async move {
                web_page::sleep(AGAIN_AFTER_MS).await;
                due.set(false);
                tries += 1;
            });
        }
    });
    use_effect(move || {
        if tries() > 0
            && let Some(sets) = sets.peek().clone()
        {
            sets.keep(Box::new(move |wrong| told(wrong)));
        }
    });
    let keep_waiting = use_callback(move |()| {
        if sets.peek().as_ref().is_some_and(|sets| sets.waits()) {
            tries += 1;
        }
    });
    let act = use_callback(move |change: Change| {
        let Some(sets) = sets.peek().clone() else { return };
        if let Err(why) = sets.change(change.actions) {
            said.call(why);
        }
        if let Some(set) = change.then {
            at.set(start().push(Opened::Setlist(set)));
        }
        refresh(());
        tries += 1;
    });
    let show = use_callback(move |_: SetlistId| refresh(()));
    // Read when they're first looked at, and at the next look if that failed.
    let mut reading = use_signal(|| false);
    use_effect({
        let reads = reads.clone();
        move || {
            let Some(reads) = reads.clone().filter(|_| looked()) else { return };
            if sets.peek().is_some() || reading.replace(true) {
                return;
            }
            dioxus::prelude::spawn(async move {
                match (reads.0)().await {
                    Ok(read) => {
                        // Ours is on top of what came: written too.
                        heard.set(read.watch(Box::new(move || {
                            refresh(());
                            keep_waiting(());
                        })));
                        sets.set(Some(read));
                        refresh(());
                        // What a page closed too soon left.
                        keep_waiting(());
                    }
                    Err(why) => said.call(why),
                }
                reading.set(false);
            });
        }
    });
    let projects = use_hook(|| {
        Projects(Rc::new(move |open: &Open| match sets.peek().as_ref() {
            Some(sets) => sets.project(open),
            None => Err("Your setlists aren't read yet".to_owned()),
        }))
    });
    reads.map(|_| Setlists {
        home,
        shelf,
        at,
        order,
        up,
        leaving,
        act: Some(act),
        show,
        projects,
        // A song of a set is on the account's Drive, as the library's are.
        read: None,
    })
}

#[cfg(test)]
mod tests {
    use drive_access_fake::{FakeDrive, Network};
    use launcher_model::editing::{NewSet, Playing, add_song, make, open_entry};

    use super::*;

    fn org() -> OrgId {
        OrgId("band".to_owned())
    }

    fn read(drive: &FakeDrive) -> Over<FakeDrive> {
        pollster::block_on(open(drive.clone(), org())).unwrap()
    }

    /// Two songs on Drive as Studio has them, the second with no project; the first's folder holds a copy too.
    fn drive() -> FakeDrive {
        let drive = FakeDrive::new();
        drive.add_org(org());
        for (path, text) in [
            ("Harbor/Harbor.song", "version 1\nid harbor\ntitle Harbor\nsession \".\"\n"),
            ("Harbor/A copy.session", "a session"),
            ("Harbor/Harbor.session", "a session"),
            ("Tide/Tide.song", "version 1\nid tide\ntitle Tide\nsession @none\n"),
        ] {
            let path = DocPath::new(&format!("Studio/Songs/{path}")).unwrap();
            drive.put(&org(), &path, text.as_bytes().to_vec());
        }
        drive
    }

    /// "Tuesday" made in `sets` with every song, as the pages make it.
    fn made(sets: &dyn Sets) -> SetlistId {
        let new = NewSet {
            name: "Tuesday".to_owned(),
            ..NewSet::default()
        };
        let (id, actions) = make(&sets.shelf().setlists, &new).unwrap();
        sets.change(actions).unwrap();
        let shelf = sets.shelf();
        for placed in shelf.library.songs() {
            let add = add_song(sets.shelf().setlists.get(&id).unwrap(), &placed.song);
            sets.change(vec![add]).unwrap();
        }
        id
    }

    #[test]
    fn a_set_made_here_is_on_drive_and_its_song_is_the_accounts_own_project() {
        let drive = drive();
        let here = read(&drive);
        let id = made(&here);
        assert_eq!(wrong(pollster::block_on(setlist_drive::save(&here))), None);

        let there = read(&drive);
        let shelf = Sets::shelf(&there);
        let set = shelf.setlists.get(&id).expect("it is on Drive");
        assert_eq!((set.name.as_str(), set.entries.len()), ("Tuesday", 2));
        let order = there.order(&id).expect("its page");
        assert_eq!(
            order.songs().iter().map(|row| row.title.clone()).collect::<Vec<_>>(),
            ["Harbor", "Tide"]
        );
        let opened = |n: usize| {
            let playing = Playing {
                setlist: id.clone(),
                entry: set.entries[n].id,
            };
            there.project(&open_entry(&shelf, &playing).unwrap())
        };
        assert_eq!(
            opened(0).unwrap().from,
            "Studio/Songs/Harbor/Harbor.session",
            "the one it is named for"
        );
        assert!(opened(1).is_err(), "it has no project");
    }

    #[test]
    fn a_save_with_no_network_is_tried_again() {
        let drive = drive();
        let here = read(&drive);
        made(&here);
        drive.network(Network::Down);
        assert!(wrong(pollster::block_on(setlist_drive::save(&here))).unwrap().again);
        drive.network(Network::Up);
        assert_eq!(wrong(pollster::block_on(setlist_drive::save(&here))), None);
    }

    /// `name`'s song put in `set`, as the pages do it.
    fn add(sets: &dyn Sets, set: &SetlistId, name: &str) {
        let shelf = sets.shelf();
        let song = shelf.library.songs().find(|placed| placed.song.title == name).unwrap();
        sets.change(vec![add_song(shelf.setlists.get(set).unwrap(), &song.song)]).unwrap();
    }

    fn titles(sets: &dyn Sets, set: &SetlistId) -> Vec<String> {
        let order = sets.order(set).unwrap();
        order.songs().iter().map(|row| row.title.clone()).collect()
    }

    fn save(sets: &Over<FakeDrive>) -> Option<Wrong> {
        wrong(pollster::block_on(setlist_drive::save(sets)))
    }

    #[test]
    fn a_set_changed_on_two_devices_has_what_both_did() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        assert_eq!(save(&first), None);
        let (here, there) = (read(&drive), read(&drive));
        // Both add one: each device calls its own the third.
        add(&here, &id, "Harbor");
        add(&there, &id, "Tide");
        let mine = there.shelf().setlists.get(&id).unwrap().entries.last().unwrap().id;
        there
            .change(SetlistAction::SetEntryNotes {
                setlist: id.clone(),
                entry: mine,
                notes: "from there".to_owned(),
            })
            .unwrap();
        assert_eq!((save(&here), save(&there)), (None, None));
        assert!(!there.waits());
        let last = read(&drive);
        assert_eq!(titles(&last, &id), ["Harbor", "Tide", "Harbor", "Tide"]);
        let entries = last.shelf().setlists.get(&id).unwrap().entries.clone();
        assert_eq!(
            (entries[2].notes.as_str(), entries[3].notes.as_str()),
            ("", "from there"),
            "its own entry's"
        );
    }

    #[test]
    fn what_was_changed_in_an_entry_taken_out_elsewhere_is_said() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        save(&first);
        let (here, there) = (read(&drive), read(&drive));
        let entry = here.shelf().setlists.get(&id).unwrap().entries[0].id;
        here.change(SetlistAction::RemoveEntry {
            setlist: id.clone(),
            entry,
        })
        .unwrap();
        save(&here);
        let notes = SetlistAction::SetEntryNotes {
            setlist: id.clone(),
            entry,
            notes: "slower".to_owned(),
        };
        there.change(notes).unwrap();
        add(&there, &id, "Harbor");
        assert!(save(&there).unwrap().why.contains("no longer in the set"));
        assert_eq!(titles(&read(&drive), &id), ["Tide", "Harbor"], "the rest is kept");
    }

    #[test]
    fn a_set_changed_with_no_network_is_written_by_the_next_page() {
        use kept_drive_access::{Kept, memory::Memory};
        let drive = drive();
        let device = Memory::default();
        let page = |drive: &FakeDrive| {
            // As the site has it: what was read is on the device too.
            let sets = pollster::block_on(open(Kept::new(drive.clone(), device.clone()), org())).unwrap();
            let kept = pollster::block_on(device.get("setlists"));
            let device = device.clone();
            sets.resume(
                kept.as_deref(),
                Rc::new(move |json| pollster::block_on(device.put("setlists", json))),
            );
            sets
        };
        let first = page(&drive);
        let id = made(&first);
        assert_eq!(wrong(pollster::block_on(setlist_drive::save(&first))), None);
        drive.network(Network::Down);
        let away = page(&drive);
        add(&away, &id, "Harbor");
        assert!(wrong(pollster::block_on(setlist_drive::save(&away))).unwrap().again);
        drop(away);
        // Opened again, still with none: it's there, and waits.
        let still = page(&drive);
        assert_eq!(titles(&still, &id), ["Harbor", "Tide", "Harbor"]);
        assert!(still.waits());
        drop(still);
        // Changed on another device meanwhile.
        drive.network(Network::Up);
        let there = read(&drive);
        add(&there, &id, "Tide");
        assert_eq!(save(&there), None);
        let back = page(&drive);
        assert_eq!(wrong(pollster::block_on(setlist_drive::save(&back))), None);
        assert!(!back.waits());
        assert_eq!(titles(&read(&drive), &id), ["Harbor", "Tide", "Tide", "Harbor"], "once each");
        // A page after it has nothing left to do again.
        assert!(!page(&drive).waits());
    }
}
