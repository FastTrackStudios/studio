//! The account's setlists, on Studio's own pages in Keyflow's window: read
//! from Drive the first time they're looked at, changed in memory at once
//! and on Drive soon after (`setlist-drive`, the same rules Studio's pages
//! keep them by).

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use kept_drive_access::{Claim, Device};
use keyflow_pages::setlists::{Projects, Setlists, start};
use keyflow_pages::state::Entry;
use launcher_model::editing::{self, Open, Shelf};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RunningOrder};
use launcher_view::editing::Change;
use setlist::{Date, SetlistAction, SetlistId, SetlistStore as _};
use setlist_drive::{Library, PutAway, Saved, Waiting, doc_path};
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

/// Reads the account's setlists: when they're first looked at, or at once
/// when an earlier page left changes to be written.
#[derive(Clone)]
pub struct Reads {
    read: Rc<dyn Fn() -> Reading>,
    left: Rc<dyn Fn() -> Pin<Box<dyn Future<Output = bool>>>>,
}

impl PartialEq for Reads {
    fn eq(&self, other: &Reads) -> bool {
        Rc::ptr_eq(&self.read, &other.read)
    }
}

/// How many pages on one device each keep what waits in a place of their own.
const PLACES: usize = 8;

/// The places under `key`, the first where it always was.
fn places(key: &str) -> impl Iterator<Item = String> {
    (0..PLACES).map(move |n| match n {
        0 => key.to_owned(),
        n => format!("{key}/{n}"),
    })
}

/// What's kept that this build can't read, beside its place: never thrown away.
fn unread(place: &str) -> String {
    format!("{place}/unread")
}

/// What waits on this device and no open page has.
struct Left {
    /// This page's own place; none when as many pages as there are places are open.
    own: Option<(String, Claim)>,
    /// Those of closed pages.
    others: Vec<(String, Claim)>,
    waiting: Vec<Waiting>,
}

async fn left<S: Device>(device: &S, key: &str) -> Left {
    let mut left = Left {
        own: None,
        others: Vec::new(),
        waiting: Vec::new(),
    };
    for place in places(key) {
        let Some(claim) = device.claim(&place).await else { continue };
        let kept = device.get(&place).await;
        let had = kept.is_some();
        if let Some(kept) = kept {
            match Waiting::from_json(&kept) {
                Some(waiting) => left.waiting.push(waiting),
                None if device.put(&unread(&place), kept).await => {
                    tracing::warn!(
                        keyflow.place = place,
                        "setlist changes put away don't read, and are kept as they are"
                    );
                }
                // Left where it is, and the place with it.
                None => continue,
            }
        }
        match had {
            _ if left.own.is_none() => left.own = Some((place, claim)),
            true => left.others.push((place, claim)),
            false => {}
        }
    }
    left
}

/// `org`'s setlists on `drive`; what isn't written there yet is kept on
/// `device`, for `who`.
pub fn reads<D, S>(drive: D, org: OrgId, device: S, who: Option<&str>) -> Reads
where
    D: DriveAccess + Clone + 'static,
    S: Device + Clone + 'static,
{
    let key = format!("setlists/{}/{}", org.0, who.unwrap_or_default());
    let waits = {
        let (device, key) = (device.clone(), key.clone());
        move || -> Pin<Box<dyn Future<Output = bool>>> {
            let (device, key) = (device.clone(), key.clone());
            Box::pin(async move {
                for place in places(&key) {
                    if device.get(&place).await.is_some() {
                        return true;
                    }
                }
                false
            })
        }
    };
    let read = move || -> Reading {
        let (drive, org, device, key) = (drive.clone(), org.clone(), device.clone(), key.clone());
        Box::pin(async move {
            let opened = open(drive, org)
                .await
                .map_err(|why| format!("Your setlists couldn't be read: {why}"))?;
            resume(&opened, device, &key).await;
            Ok(Rc::new(opened) as Rc<dyn Sets>)
        })
    };
    Reads {
        read: Rc::new(read),
        left: Rc::new(waits),
    }
}

/// What closed pages left on `device` done here again, and from now on kept
/// there in this page's own place.
async fn resume<D: DriveAccess, S: Device + Clone + 'static>(sets: &Over<D>, device: S, key: &str) {
    let Left { own, others, waiting } = left(&device, key).await;
    sets.resume(waiting, put_away(device.clone(), own));
    // Theirs goes once it's in this page's.
    if sets.kept().await {
        for (place, _claim) in others {
            device.remove(&place).await;
        }
    }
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

/// What waits put away on `device` in this page's `own` place.
fn put_away<S: Device + Clone + 'static>(device: S, own: Option<(String, Claim)>) -> PutAway {
    let own = Rc::new(own);
    Rc::new(move |json| {
        let (device, own) = (device.clone(), own.clone());
        Box::pin(async move {
            let Some((place, _claim)) = &*own else { return false };
            if json.is_empty() {
                device.remove(place).await;
                return true;
            }
            device.put(place, json).await
        })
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
/// `kept`: what waits is on this device.
fn wrong(saved: Result<Saved, DriveError>, kept: bool) -> Option<Wrong> {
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
        Err(DriveError::Unreachable { .. }) if !kept => (
            "No connection: leave this page open until it is back, or what you changed is lost".to_owned(),
            true,
        ),
        Err(DriveError::SignedOut) if !kept => (
            "You're signed out: sign in again in another tab, and leave this page open, or what you changed is lost".to_owned(),
            true,
        ),
        Err(DriveError::SignedOut) => (
            "You're signed out: the setlist is kept on this device, and saved once you sign in again".to_owned(),
            true,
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
        let sets = self.clone();
        setlist_drive::save_soon(self, move |saved| told(wrong(saved, sets.is_kept())));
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
    let (up, coming) = (use_signal(|| None), use_signal(|| None));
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
    // Read when they're first looked at, and at the next look if that failed;
    // looked at or not, when a page closed too soon left something to write.
    let mut reading = use_signal(|| false);
    let mut left = use_signal(|| false);
    use_future({
        let reads = reads.clone();
        move || {
            let reads = reads.clone();
            async move {
                if let Some(reads) = reads {
                    left.set((reads.left)().await);
                }
            }
        }
    });
    use_effect({
        let reads = reads.clone();
        move || {
            let Some(reads) = reads.clone().filter(|_| looked() || left()) else {
                return;
            };
            if sets.peek().is_some() || reading.replace(true) {
                return;
            }
            dioxus::prelude::spawn(async move {
                match (reads.read)().await {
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
        coming,
        act: Some(act),
        // The account's charts are projects of the library already.
        add_chart: None,
        show,
        projects,
        // A song of a set is on the account's Drive, as the library's are.
        read: None,
    })
}

#[cfg(test)]
mod tests {
    use drive_access_fake::{FakeDrive, Network};
    use kept_drive_access::memory::Memory;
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
        assert_eq!(save(&here), None);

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
        assert!(save(&here).unwrap().again);
        drive.network(Network::Up);
        assert_eq!(save(&here), None);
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

    fn save<D: DriveAccess + Clone + 'static>(sets: &Over<D>) -> Option<Wrong> {
        wrong(pollster::block_on(setlist_drive::save(sets)), sets.is_kept())
    }

    type OnDevice = kept_drive_access::Kept<FakeDrive, Memory>;

    /// A page on `device`, as the site opens one: what was read is on the
    /// device too, and so is what waits.
    fn page(drive: &FakeDrive, device: &Memory) -> Over<OnDevice> {
        pollster::block_on(async {
            let sets = open(OnDevice::new(drive.clone(), device.clone()), org()).await.unwrap();
            resume(&sets, device.clone(), "setlists").await;
            sets
        })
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
        let (drive, device) = (drive(), Memory::default());
        let page = |drive: &FakeDrive| page(drive, &device);
        let first = page(&drive);
        let id = made(&first);
        assert_eq!(save(&first), None);
        drive.network(Network::Down);
        let away = page(&drive);
        add(&away, &id, "Harbor");
        assert!(save(&away).unwrap().again);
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
        assert_eq!(save(&back), None);
        assert!(!back.waits());
        assert_eq!(titles(&read(&drive), &id), ["Harbor", "Tide", "Tide", "Harbor"], "once each");
        // A page after it has nothing left to do again.
        assert!(!page(&drive).waits());
    }

    fn entry(sets: &dyn Sets, set: &SetlistId, n: usize) -> setlist::Entry {
        sets.shelf().setlists.get(set).unwrap().entries[n].clone()
    }

    fn noted(set: &SetlistId, entry: &setlist::Entry, notes: &str) -> SetlistAction {
        SetlistAction::SetEntryNotes {
            setlist: set.clone(),
            entry: entry.id,
            notes: notes.to_owned(),
        }
    }

    /// Drive lists the newer version, and then only this device's older text is to be had.
    #[test]
    fn an_older_text_from_the_device_is_not_taken_for_the_version_drive_lists() {
        let (drive, device) = (drive(), Memory::default());
        let first = page(&drive, &device);
        let id = made(&first);
        assert_eq!(save(&first), None);
        let there = read(&drive);
        add(&there, &id, "Harbor");
        assert_eq!(save(&there), None);
        let goes = drive.clone();
        let progress = Rc::new(move |doing: String| {
            if doing.starts_with("Reading") {
                goes.network(Network::Down);
            }
        });
        let on = OnDevice::new(drive.clone(), device);
        let here = pollster::block_on(setlist_drive::open(on, org(), progress, spawn, |folders, files| {
            let setlist_drive::Folders { songs, setlists } = folders;
            FolderStore::over(setlist_files::Folders { songs, setlists }, files)
        }))
        .unwrap();
        drive.network(Network::Up);
        assert_eq!(titles(&here, &id), ["Harbor", "Tide"], "as this device had it");
        add(&here, &id, "Tide");
        assert_eq!(save(&here), None);
        assert_eq!(titles(&read(&drive), &id), ["Harbor", "Tide", "Harbor", "Tide"]);
    }

    #[test]
    fn a_change_that_got_to_drive_unheard_is_not_made_twice() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        save(&first);
        let (here, there) = (read(&drive), read(&drive));
        add(&here, &id, "Harbor");
        add(&there, &id, "Harbor");
        assert_eq!(save(&here), None);
        there.change(noted(&id, &entry(&there, &id, 0), "slower")).unwrap();
        assert_eq!(save(&there), None);
        let last = read(&drive);
        assert_eq!(titles(&last, &id), ["Harbor", "Tide", "Harbor"]);
        assert_eq!(entry(&last, &id, 0).notes, "slower");
    }

    #[test]
    fn two_pages_on_one_device_each_keep_their_own_changes() {
        let (drive, device) = (drive(), Memory::default());
        let first = page(&drive, &device);
        let id = made(&first);
        assert_eq!(save(&first), None);
        drop(first);
        drive.network(Network::Down);
        let (one, two) = (page(&drive, &device), page(&drive, &device));
        add(&one, &id, "Harbor");
        add(&two, &id, "Tide");
        // Opened beside them: what an open page has waiting is that page's.
        assert!(!page(&drive, &device).waits());
        drop((one, two));
        let next = page(&drive, &device);
        assert_eq!(titles(&next, &id), ["Harbor", "Tide", "Harbor", "Tide"]);
        drive.network(Network::Up);
        assert_eq!(save(&next), None);
        assert!(!page(&drive, &device).waits());
        assert_eq!(titles(&read(&drive), &id), ["Harbor", "Tide", "Harbor", "Tide"]);
        let left = device.things.borrow().keys().filter(|key| key.starts_with("setlists")).count();
        assert_eq!(left, 0, "nothing is left to be done again");
    }

    #[test]
    fn a_note_on_an_entry_is_never_put_on_another_song_given_its_number() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        save(&first);
        let (here, there) = (read(&drive), read(&drive));
        let last = entry(&here, &id, 1);
        here.change(SetlistAction::RemoveEntry {
            setlist: id.clone(),
            entry: last.id,
        })
        .unwrap();
        add(&here, &id, "Harbor");
        assert_eq!(entry(&here, &id, 1).id, last.id, "its number is given again");
        save(&here);
        there.change(noted(&id, &last, "slower")).unwrap();
        assert!(save(&there).unwrap().why.contains("no longer in the set"));
        assert_eq!(entry(&read(&drive), &id, 1).notes, "");
    }

    #[test]
    fn a_change_changed_back_waits_for_nothing() {
        let drive = drive();
        let here = read(&drive);
        let id = made(&here);
        save(&here);
        here.change(noted(&id, &entry(&here, &id, 0), "slower")).unwrap();
        here.change(noted(&id, &entry(&here, &id, 0), "")).unwrap();
        assert!(here.waits());
        assert_eq!(save(&here), None);
        assert!(!here.waits());
    }

    #[test]
    fn two_details_changed_whole_on_two_devices_are_both_kept() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        save(&first);
        let (here, there) = (read(&drive), read(&drive));
        let details = |sets: &Over<FakeDrive>| sets.shelf().setlists.get(&id).unwrap().details.clone();
        let set = |sets: &Over<FakeDrive>, details| {
            let setlist = id.clone();
            sets.change(SetlistAction::SetDetails { setlist, details }).unwrap();
        };
        set(
            &here,
            setlist::Details {
                notes: "doors at six".to_owned(),
                ..details(&here)
            },
        );
        set(
            &there,
            setlist::Details {
                colour: Some(0x0044_5566),
                ..details(&there)
            },
        );
        assert_eq!((save(&here), save(&there)), (None, None));
        let both = details(&read(&drive));
        assert_eq!((both.notes.as_str(), both.colour), ("doors at six", Some(0x0044_5566)));
    }

    #[test]
    fn a_device_with_no_room_says_to_leave_the_page_open() {
        let (drive, device) = (drive(), Memory::default());
        let here = page(&drive, &device);
        device.full.set(true);
        made(&here);
        drive.network(Network::Down);
        assert!(save(&here).unwrap().why.contains("leave this page open"));
        device.full.set(false);
        assert!(save(&here).unwrap().why.contains("saved once it is back"));
    }

    #[test]
    fn what_waits_and_does_not_read_is_kept_as_it_is() {
        let (drive, device) = (drive(), Memory::default());
        let bytes = b"from another version".to_vec();
        device.things.borrow_mut().insert("setlists".to_owned(), bytes.clone());
        let here = page(&drive, &device);
        made(&here);
        assert_eq!(save(&here), None);
        assert_eq!(device.things.borrow().get("setlists/unread"), Some(&bytes));
    }
}
