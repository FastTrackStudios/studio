//! The account's setlists, on Studio's own pages in Keyflow's window: read
//! from Drive the first time they're looked at, changed in memory at once
//! and on Drive soon after (`setlist-drive`, the same rules Studio's pages
//! keep them by).

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::*;
use drive_access::device::Device;
use drive_access::{DocPath, DriveAccess, DriveError, OrgId, Subscription};
use keyflow_pages::setlists::{Projects, Setlists, start};
use keyflow_pages::state::Entry;
use keyflow_pages::supply::Offer;
use launcher_model::editing::{self, Open, Shelf};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RunningOrder};
use launcher_view::editing::{Change, OnlyHere};
use setlist::{Date, SetlistAction, SetlistId, SetlistStore as _};
use setlist_drive::{Library, Saved, doc_path};
use setlist_files::FolderStore;
use text_files::{Files as _, InMemory as _, MemoryFiles};

use crate::own::{How, OpenSets, Own};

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
    /// Drive has, or may have, something newer than what is here.
    fn is_behind(&self) -> bool;
    /// That asked for again, then `changed`.
    fn catch_up(&self, changed: Box<dyn Fn()>) -> Pin<Box<dyn Future<Output = ()>>>;
    /// `chart`, one of this device's own, put in `set`.
    ///
    /// # Errors
    ///
    /// Why it was refused, in words.
    fn add_chart(&self, set: &SetlistId, chart: &Entry) -> Result<(), String>;
    /// # Errors
    ///
    /// The song has no project, or Drive has none for it.
    fn project(&self, open: &Open) -> Result<Entry, String>;
    /// What's only on this device.
    fn waiting(&self) -> Option<setlist_drive::Waiting>;
    /// The library itself, for who knows which it is.
    fn library(&self) -> &dyn Any;
}

/// The setlists being read.
pub type Reading = Pin<Box<dyn Future<Output = Result<Rc<dyn Sets>, String>>>>;

/// Reads the account's setlists: when they're first looked at, or at once
/// when an earlier page left changes to be written.
#[derive(Clone)]
pub struct Reads {
    read: Rc<dyn Fn() -> Reading>,
    left: Rc<dyn Fn() -> Pin<Box<dyn Future<Output = bool>>>>,
    /// Sets made here with nobody signed in taken into them; none: they
    /// aren't an account's.
    take: Option<Rc<Takes>>,
    /// The pages that have them.
    page: Rc<RefCell<Option<Page>>>,
    /// They play this device's charts: nobody is signed in.
    own_charts: bool,
}

/// Takes the sets made here into those read, their charts these: where each
/// chart's song is, by its key.
type Takes = dyn Fn(Rc<dyn Sets>, Vec<Entry>) -> Pin<Box<dyn Future<Output = Result<Vec<(String, DocPath)>, String>>>>;

/// The pages that show the setlists, for what's done to them elsewhere.
#[derive(Clone, Copy)]
struct Page {
    held: Signal<Option<Rc<dyn Sets>>>,
    /// Reads them now, looked at or not.
    look: Callback<()>,
    /// They changed: shown, and written.
    changed: Callback<()>,
}

/// How long the account's setlists are waited for.
const READ_WITHIN_MS: u32 = 20_000;

impl Reads {
    /// The sets made here with nobody signed in taken into the account's,
    /// their charts among `charts`, because the person said so: where the
    /// song of each chart is now, by its key.
    ///
    /// # Errors
    ///
    /// The account's couldn't be read, or this device keeps nothing: the sets are where they were.
    pub async fn take(&self, charts: Vec<Entry>) -> Result<Vec<(String, DocPath)>, String> {
        let unread = || "your account's setlists couldn't be read".to_owned();
        let take = self.take.clone().ok_or_else(unread)?;
        let page = (*self.page.borrow()).ok_or_else(unread)?;
        let mut waited = 0;
        let sets = loop {
            if let Some(sets) = page.held.peek().clone() {
                break sets;
            }
            if waited == 0 {
                page.look.call(());
            }
            if waited >= READ_WITHIN_MS {
                return Err(unread());
            }
            web_page::sleep(SENT_STEP_MS).await;
            waited += SENT_STEP_MS;
        };
        let went = take(sets, charts).await;
        page.changed.call(());
        went
    }
}

impl PartialEq for Reads {
    fn eq(&self, other: &Reads) -> bool {
        Rc::ptr_eq(&self.read, &other.read)
    }
}

/// `org`'s setlists on `drive`; what isn't written there yet is kept on
/// `device`, for `who`. Sets made here with nobody signed in stay here until
/// the person moves them ([`Reads::take`]).
pub fn reads<D, S>(drive: D, org: OrgId, device: S, who: Option<&str>) -> Reads
where
    D: DriveAccess + Clone + 'static,
    S: Device + Clone + 'static,
{
    let key = setlist_drive::on_device::key(&org, who);
    let waits = {
        let (device, key) = (device.clone(), key.clone());
        move || -> Pin<Box<dyn Future<Output = bool>>> {
            let (device, key) = (device.clone(), key.clone());
            Box::pin(async move { setlist_drive::on_device::left_something(&device, &key).await })
        }
    };
    let take = {
        let device = device.clone();
        move |sets: Rc<dyn Sets>, charts: Vec<Entry>| -> Pin<Box<dyn Future<Output = Result<Vec<(String, DocPath)>, String>>>> {
            let device = device.clone();
            Box::pin(async move {
                let library = sets
                    .library()
                    .downcast_ref::<Over<D>>()
                    .ok_or("these aren't the account's setlists")?;
                let went = setlist_drive::on_device::take_up(library, device, &|key| project_of(&charts, key)).await;
                let went = went.ok_or("there is no room on this device to move them safely")?;
                Ok(went.into_iter().filter_map(|(key, path)| Some((key, doc_path(&path)?))).collect())
            })
        }
    };
    let read = move || -> Reading {
        let (drive, org, device, key) = (drive.clone(), org.clone(), device.clone(), key.clone());
        Box::pin(async move {
            let opened = open(drive, org)
                .await
                .map_err(|why| format!("Your setlists couldn't be read: {why}"))?;
            setlist_drive::on_device::keep(&opened, device, &key).await;
            Ok(Rc::new(opened) as Rc<dyn Sets>)
        })
    };
    Reads {
        read: Rc::new(read),
        left: Rc::new(waits),
        take: Some(Rc::new(take)),
        page: Rc::default(),
        own_charts: false,
    }
}

/// Nobody's setlists, kept on `device` alone until somebody signs in;
/// `drive` isn't asked for anything. They're `open`'s once they're read.
pub fn reads_here<D, S>(drive: D, device: S, open: OpenSets) -> Reads
where
    D: DriveAccess + Clone + 'static,
    S: Device + Clone + 'static,
{
    let read = move || -> Reading {
        let (drive, device, open) = (drive.clone(), device.clone(), open.clone());
        Box::pin(async move {
            let empty = nobodys(drive);
            setlist_drive::on_device::stay(&empty, device).await;
            let sets = Rc::new(empty) as Rc<dyn Sets>;
            *open.borrow_mut() = Some(sets.clone());
            Ok(sets)
        })
    };
    Reads {
        read: Rc::new(read),
        left: Rc::new(|| Box::pin(async { false })),
        take: None,
        page: Rc::default(),
        own_charts: true,
    }
}

/// Setlists of no account's, none yet.
fn nobodys<D: DriveAccess + Clone + 'static>(drive: D) -> Over<D> {
    let setlist_drive::Folders { songs, setlists } = setlist_drive::folders();
    let store = FolderStore::over(setlist_files::Folders { songs, setlists }, MemoryFiles::new([]));
    setlist_drive::empty(drive, OrgId("nobody".to_owned()), spawn, store)
}

/// The setlists made on `device` with nobody signed in (`open`: the page's
/// own), as the files an account would have of them. `charts`: what they play.
pub async fn copied<S: Device>(device: S, open: Option<setlist_drive::Waiting>, charts: &[Entry]) -> Vec<(String, Vec<u8>)> {
    // No Drive is asked: only the store is used.
    let into = nobodys(web_drive_access::WebDrive::new("", None));
    setlist_drive::on_device::copy(&into, open, &device, &|key| project_of(charts, key)).await;
    let files = into.store.in_memory();
    let listed = files.listed().into_iter().filter(|(_, here)| *here);
    let mut copied: Vec<(String, Vec<u8>)> = listed
        .filter_map(|(path, _)| Some((doc_path(&path)?.as_str().to_owned(), files.read(&path).ok()?.into_bytes())))
        .collect();
    let unread = setlist_drive::on_device::unread_here(&device).await;
    copied.extend((1..).zip(unread).map(|(n, bytes)| (format!("Unread/Setlists {n}.json"), bytes)));
    copied
}

/// The sets on a device made with nobody signed in.
pub struct MadeHere {
    pub sets: usize,
    /// The charts of this device in them, by their keys.
    pub plays: BTreeSet<String>,
}

/// The setlists made on `device` with nobody signed in, those no open page has written down left out.
pub async fn made_here<S: Device>(device: &S) -> MadeHere {
    // No Drive is asked: only the store is used.
    let into = nobodys(web_drive_access::WebDrive::new("", None));
    let plays = setlist_drive::on_device::copy(&into, None, device, &|_| String::new()).await;
    let sets = into.store.setlists();
    MadeHere {
        // A show with no set in it yet is something made here too.
        sets: sets.setlists().count().max(usize::from(sets.events().count() > 0)),
        plays: plays.into_iter().map(|(key, _)| key).collect(),
    }
}

/// The text of a project made from a copy of the chart `key`: an empty one
/// when it's gone or doesn't lay out (the chart itself stays as it is).
fn project_of(charts: &[Entry], key: &str) -> String {
    let chart = charts.iter().find(|chart| chart.from == key);
    let made = chart.and_then(|chart| keyflow_drive::new_song("Chart", |_| chart.text.clone(), |_| false).ok());
    session_text::to_text(&made.map(|made| made.held.state).unwrap_or_default())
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
        Ok(_) if !kept => (
            "This browser keeps nothing: save a copy before you sign in or close this page".to_owned(),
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

    fn is_behind(&self) -> bool {
        Library::is_behind(self)
    }

    fn catch_up(&self, changed: Box<dyn Fn()>) -> Pin<Box<dyn Future<Output = ()>>> {
        let sets = self.clone();
        Box::pin(async move {
            // Refused, or still not there: asked again.
            let _ = setlist_drive::catch_up(&sets, changed).await;
        })
    }

    fn add_chart(&self, set: &SetlistId, chart: &Entry) -> Result<(), String> {
        let song = Library::add_chart(self, &chart.from, &chart.title)?;
        let shelf = self.shelf();
        let set = shelf.setlists.get(set).ok_or("That setlist is gone")?;
        let placed = shelf.library.get(&song).ok_or("The chart isn't there")?;
        Sets::change(self, vec![editing::add_song(set, &placed.song)])
    }

    fn waiting(&self) -> Option<setlist_drive::Waiting> {
        Some(Library::waiting(self))
    }

    fn library(&self) -> &dyn Any {
        self
    }

    fn project(&self, open: &Open) -> Result<Entry, String> {
        if let Some(from) = self.chart_of(&open.song) {
            // This device's own: the window has it, as it is now; gone from
            // there, there's nothing to read.
            return Ok(Entry {
                title: open.title.clone(),
                from,
                text: String::new(),
                song: None,
                snippet: false,
                unread: true,
            });
        }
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
/// `today`, as they say it; `said` tells what couldn't be done. With nothing
/// to read they are there all the same, with none in them; `sign_in` is the
/// way to some. `own`: they are in this browser and nowhere else.
pub fn use_setlists(
    reads: Option<Reads>,
    sign_in: Option<Offer>,
    own: Option<Own>,
    looked: ReadSignal<bool>,
    today: Date,
    said: Callback<String>,
) -> Setlists {
    let first = reads.clone();
    let Whose { sets, .. } = use_whose(move || first, own, looked, today, said);
    let sign_in = use_hook(|| sign_in.map(|offer| Callback::new(move |()| (offer.press)())));
    Setlists {
        sign_in,
        act: sets.act.filter(|_| reads.is_some()),
        // An account's charts are projects of the library already.
        add_chart: sets.add_chart.filter(|_| reads.as_ref().is_some_and(|reads| reads.own_charts)),
        ..sets
    }
}

/// The setlists' pages over whoever's setlists there are now: they outlast a
/// sign-in, so what draws them never holds what is gone.
#[derive(Clone)]
pub struct Whose {
    pub sets: Setlists,
    /// Who they are read from; none: nobody, and the pages are empty.
    reads: Signal<Option<Reads>>,
    /// They, once read.
    held: Signal<Option<Rc<dyn Sets>>>,
}

impl Whose {
    /// From now on they are what `reads` reads. The same as before: as they are.
    pub fn read_from(&self, reads: Option<Reads>) {
        let mut now = self.reads;
        if *now.peek() != reads {
            now.set(reads);
            // Nothing more is written for the last ones; what waits is on the device.
            let mut held = self.held;
            held.set(None);
        }
    }

    /// Something changed in them isn't on Drive.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.held.peek().as_ref().is_some_and(|sets| sets.waits())
    }

    /// What waits written now, if it can be: whether nothing does any more.
    /// Not `within` that long: it still waits.
    pub async fn sent(&self, within: u32) -> bool {
        let Some(sets) = self.held.peek().clone().filter(|sets| sets.waits()) else {
            return !self.waits();
        };
        let refused = Rc::new(std::cell::Cell::new(false));
        sets.keep(Box::new({
            let refused = refused.clone();
            move |wrong| refused.set(wrong.is_some())
        }));
        let mut waited = 0;
        while sets.waits() && !refused.get() && waited < within {
            web_page::sleep(SENT_STEP_MS).await;
            waited += SENT_STEP_MS;
        }
        !sets.waits()
    }
}

/// How often it's looked whether what waited is written.
const SENT_STEP_MS: u32 = 50;

/// [`Whose`], read from `first` to begin with, once they're `looked` at.
/// `own`: they are in this browser and nowhere else.
pub fn use_whose(
    first: impl FnOnce() -> Option<Reads>,
    own: Option<Own>,
    looked: ReadSignal<bool>,
    today: Date,
    said: Callback<String>,
) -> Whose {
    let reads = use_signal(first);
    let mut home = use_signal(Launcher::default);
    let mut shelf = use_signal(Shelf::default);
    let (mut at, mut order) = (use_signal(start), use_signal(|| None));
    let (mut up, mut coming) = (use_signal(|| None), use_signal(|| None));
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
    // Whether the browser may clear them, once there are some and it has said.
    let mut for_now = use_signal(|| false);
    let ask = use_callback({
        let own = own.clone();
        move |()| {
            let Some(own) = own.clone().filter(|_| sets.peek().as_ref().is_some_and(|sets| sets.waits())) else {
                return;
            };
            dioxus::prelude::spawn(async move { for_now.set(own.how().await != How::Lasts) });
        }
    });
    let save_copy = use_callback({
        let own = own.clone();
        move |()| {
            let Some(own) = own.clone() else { return };
            dioxus::prelude::spawn(async move {
                if let Some(why) = own.save(&crate::paper::Browser, &crate::own::copy_name()).await {
                    said.call(why);
                }
            });
        }
    });
    // How often it was saved: a change saves, and one Drive wasn't there for is saved again.
    let mut tries = use_signal(|| 0_u32);
    let (mut away, mut due) = (use_signal(|| false), use_signal(|| false));
    let told = use_callback(move |wrong: Option<Wrong>| {
        // Said once, not at every try.
        let again = wrong.as_ref().is_some_and(|wrong| wrong.again);
        let was = away.replace(again);
        refresh(());
        ask(());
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
    // What a slow network kept from coming, asked for until it's there.
    let mut asking = use_signal(|| false);
    let keep_up = use_callback(move |()| {
        let is_behind = move || sets.peek().clone().filter(|sets| sets.is_behind());
        if is_behind().is_none() || asking.replace(true) {
            return;
        }
        dioxus::prelude::spawn(async move {
            while let Some(sets) = is_behind() {
                web_page::sleep(AGAIN_AFTER_MS).await;
                sets.catch_up(Box::new(move || {
                    refresh(());
                    keep_waiting(());
                }))
                .await;
            }
            asking.set(false);
        });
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
    let add_chart = use_callback(move |(set, chart): (SetlistId, Entry)| {
        let Some(sets) = sets.peek().clone() else { return };
        if let Err(why) = sets.add_chart(&set, &chart) {
            said.call(why);
        }
        refresh(());
        tries += 1;
    });
    // Read when they're first looked at, and at the next look if that failed;
    // looked at or not, when a page closed too soon left something to write.
    let mut reading = use_signal(|| false);
    let mut left = use_signal(|| false);
    // Whose are shown: another's, and nothing of the last ones stays.
    let mut of = use_signal(|| reads.peek().clone());
    let mut asked = use_signal(|| false);
    let look = use_callback(move |()| left.set(true));
    let changed = use_callback(move |()| {
        refresh(());
        keep_waiting(());
    });
    use_effect(move || {
        let now = reads();
        if let Some(now) = &now {
            *now.page.borrow_mut() = Some(Page { held: sets, look, changed });
        }
        if *of.peek() != now {
            of.set(now.clone());
            heard.write().clear();
            sets.set(None);
            home.set(Launcher::default());
            shelf.set(Shelf::default());
            at.set(start());
            order.set(None);
            up.set(None);
            coming.set(None);
            reading.set(false);
            left.set(false);
            away.set(false);
        } else if asked.replace(true) {
            return;
        }
        if let Some(now) = now {
            dioxus::prelude::spawn(async move {
                let something = (now.left)().await;
                if something && of.peek().as_ref() == Some(&now) {
                    left.set(true);
                }
            });
        }
    });
    use_effect(move || {
        // Both heard, whichever it is.
        let (looked, left) = (looked(), left());
        let Some(from) = of().filter(|_| looked || left) else {
            return;
        };
        if sets.peek().is_some() || reading.replace(true) {
            return;
        }
        dioxus::prelude::spawn(async move {
            let read = (from.read)().await;
            // Someone else's by now.
            if of.peek().as_ref() != Some(&from) {
                return;
            }
            match read {
                Ok(read) => {
                    // Ours is on top of what came: written too.
                    heard.set(read.watch(Box::new(move || {
                        refresh(());
                        keep_waiting(());
                        keep_up(());
                    })));
                    sets.set(Some(read));
                    refresh(());
                    // What a page closed too soon left.
                    keep_waiting(());
                    keep_up(());
                }
                Err(why) => said.call(why),
            }
            reading.set(false);
        });
    });
    let projects = use_hook(|| {
        Projects(Rc::new(move |open: &Open| match sets.peek().as_ref() {
            Some(sets) => sets.project(open),
            None => Err("Your setlists aren't read yet".to_owned()),
        }))
    });
    let pages = Setlists {
        sign_in: None,
        only_here: own.is_some().then_some(OnlyHere {
            for_now: for_now.into(),
            save_copy,
        }),
        home,
        shelf,
        at,
        order,
        up,
        coming,
        act: Some(act),
        add_chart: Some(add_chart),
        show,
        projects,
        // A song of a set is on the account's Drive, as the library's are.
        read: None,
    };
    Whose {
        sets: pages,
        reads,
        held: sets,
    }
}

#[cfg(test)]
mod tests {
    use crate::here::Here;
    use drive_access_fake::{FakeDrive, Network};
    use kept_drive_access::memory::Memory;
    use launcher_model::editing::{NewSet, Playing, add_song, make, open_entry};

    use std::cell::Cell;

    use headless_window::Headless;
    use keyflow_pages::actions::SpaceId;
    use keyflow_pages::state::Keyflow;
    use keyflow_pages::supply::Supply;
    use keyflow_pages::window::KeyflowWindow;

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
            setlist_drive::on_device::keep(&sets, device.clone(), "setlists").await;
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
    fn notes_and_a_person_written_on_two_devices_have_both() {
        let drive = drive();
        let first = read(&drive);
        let id = made(&first);
        assert_eq!(save(&first), None);
        let entry = first.shelf().setlists.get(&id).unwrap().entries[0].id;
        let (here, there) = (read(&drive), read(&drive));
        let person = |contact: &str, notes: &str| {
            let person = serde_json::json!({"key": "sam-lee", "name": "Sam Lee", "contact": contact, "notes": notes});
            SetlistAction::PutPerson {
                person: serde_json::from_value(person).unwrap(),
            }
        };
        let notes = |notes: &str| SetlistAction::SetEntryNotes {
            setlist: id.clone(),
            entry,
            notes: notes.to_owned(),
        };
        here.change(notes("Slower")).unwrap();
        here.change(person("555 0100", "")).unwrap();
        // Typed on, and added with a name alone.
        there.change(notes("Capo")).unwrap();
        there.change(notes("Capo 2")).unwrap();
        there.change(person("", "Sings too")).unwrap();
        assert_eq!((save(&here), save(&there)), (None, None));
        let last = read(&drive).shelf().setlists;
        assert_eq!(last.get(&id).unwrap().entries[0].notes, "Slower / Capo 2");
        let sam = last.people().find(|person| person.name == "Sam Lee").unwrap();
        assert_eq!((sam.contact.as_str(), sam.notes.as_str()), ("555 0100", "Sings too"));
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

    /// What `reads` reads.
    fn sets(reads: &Reads) -> Rc<dyn Sets> {
        pollster::block_on((reads.read)()).unwrap()
    }

    fn named(sets: &dyn Sets) -> Vec<(String, usize)> {
        let shelf = sets.shelf();
        shelf.setlists.setlists().map(|set| (set.name.clone(), set.entries.len())).collect()
    }

    /// A set called Tuesday that plays this device's chart `title`.
    fn tuesday_of(sets: &dyn Sets, title: &str) {
        let new = NewSet {
            name: "Tuesday".to_owned(),
            ..NewSet::default()
        };
        let (set, actions) = make(&sets.shelf().setlists, &new).unwrap();
        sets.change(actions).unwrap();
        sets.add_chart(&set, &chart(title)).unwrap();
    }

    fn chart(title: &str) -> Entry {
        Entry {
            title: title.to_owned(),
            from: format!("{title}.kf"),
            text: format!("{title}\n#C 90bpm 4/4\n\nVS 4\nC G Am F\n"),
            song: None,
            snippet: false,
            unread: false,
        }
    }

    /// The song `n` of the set called `name`, as pressing it opens it.
    fn pressed(sets: &dyn Sets, name: &str, n: usize) -> Entry {
        let shelf = sets.shelf();
        let set = shelf.setlists.setlists().find(|set| set.name == name).unwrap();
        let playing = Playing {
            setlist: set.id.clone(),
            entry: set.entries[n].id,
        };
        sets.project(&open_entry(&shelf, &playing).unwrap()).unwrap()
    }

    /// A browser that takes a file and keeps it.
    #[derive(Default)]
    struct Taken(std::cell::RefCell<Vec<u8>>);

    impl keyflow_pages::handout::HandOut for Taken {
        fn print(&self, _: &str, _: Vec<String>, _: &str) -> keyflow_pages::handout::Handing {
            unreachable!("a copy is a file")
        }
        fn save(&self, name: &str, _: &str, bytes: &[u8], _: &str) -> keyflow_pages::handout::Handing {
            assert_eq!(name, "Copy.zip");
            *self.0.borrow_mut() = bytes.to_vec();
            Box::pin(std::future::ready(keyflow_pages::handout::Handed::Over))
        }
    }

    /// All of a person's work comes out as files that read again, from a
    /// browser that keeps it and from one that takes nothing.
    #[test]
    fn a_copy_has_every_chart_and_set_made_here_whether_or_not_the_browser_took_them() {
        use std::io::Read as _;
        for refuses in [false, true] {
            let (device, open) = (Memory::default(), OpenSets::default());
            device.full.set(refuses);
            let here = Here::new(device.clone());
            let own = Own::new(
                here.clone(),
                device.clone(),
                open.clone(),
                device.clone(),
                Rc::new(|| Box::pin(std::future::ready(false))),
                false,
            );
            let taken = Taken::default();
            assert!(pollster::block_on(own.save(&taken, "Copy.zip")).is_some(), "nothing yet");
            // Two charts of one name, and a set that plays the first.
            for from in ["Harbor.kf", "Harbor 2.kf"] {
                let mine = keyflow_pages::chart::OpenChart {
                    from: from.to_owned(),
                    ..keyflow_pages::chart::OpenChart::new("Harbor", chart("Harbor").text)
                };
                here.had(&mine);
                assert_eq!(pollster::block_on(here.put(&mine)), !refuses);
            }
            let page = sets(&reads_here(FakeDrive::new(), device.clone(), open));
            tuesday_of(&*page, "Harbor");
            assert_eq!(pollster::block_on(own.save(&taken, "Copy.zip")), None);

            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(taken.0.take())).unwrap();
            let mut files = std::collections::BTreeMap::new();
            for n in 0..zip.len() {
                let mut file = zip.by_index(n).unwrap();
                let mut text = String::new();
                file.read_to_string(&mut text).unwrap();
                files.insert(file.name().to_owned(), text);
            }
            assert_eq!(files["Charts/Harbor.kf"], chart("Harbor").text);
            assert_eq!(files["Charts/Harbor 2.kf"], chart("Harbor").text);
            assert!(files["Studio/Setlists/Tuesday.setlist"].contains("Harbor"), "{files:?}");
            assert!(
                files["Studio/Songs/Harbor/Harbor.session"].contains("Am"),
                "its chart is the song's: {files:?}"
            );
            // Nothing was moved.
            assert_eq!(named(&*page), [("Tuesday".to_owned(), 1)]);
        }
    }

    #[test]
    fn a_set_made_signed_out_stays_on_the_device_until_asked_for_and_then_moves_once() {
        let (drive, device) = (drive(), Memory::default());
        let account = || {
            reads(
                OnDevice::new(drive.clone(), device.clone()),
                org(),
                device.clone(),
                Some("somebody"),
            )
        };
        // The account has a Tuesday of its own, of two songs.
        let there = read(&drive);
        made(&there);
        assert_eq!(save(&there), None);

        let nobody = FakeDrive::new();
        let here = || sets(&reads_here(nobody.clone(), device.clone(), OpenSets::default()));
        let page = here();
        assert!(named(&*page).is_empty());
        // A chart of this device's, called as a song of the account's is.
        let mine = keyflow_pages::chart::OpenChart::new("Harbor", chart("Harbor").text);
        let mine = keyflow_pages::chart::OpenChart {
            from: "Harbor.kf".to_owned(),
            ..mine
        };
        assert!(pollster::block_on(Here::new(device.clone()).put(&mine)));
        tuesday_of(&*page, "Harbor");
        // What's done to its entry comes along, though the song is called otherwise there.
        let (setlist, entry) = {
            let shelf = page.shelf();
            let set = shelf.setlists.setlists().next().unwrap();
            (set.id.clone(), set.entries[0].id)
        };
        let notes = "Slow at the end".to_owned();
        page.change(vec![SetlistAction::SetEntryNotes { setlist, entry, notes }]).unwrap();
        drop(page);
        let again = here();
        assert_eq!(named(&*again), [("Tuesday".to_owned(), 1)], "a page opened again has it");
        assert_eq!(pressed(&*again, "Tuesday", 0).from, "Harbor.kf", "the chart itself, not a copy");
        drop(again);

        // Signed in: here still, and not in the account, until the person says so.
        let theirs = account();
        assert!(!pollster::block_on((theirs.left)()), "nothing of the account's waits");
        let in_account = sets(&theirs);
        assert_eq!(named(&*in_account), [("Tuesday".to_owned(), 2)]);
        let made = pollster::block_on(made_here(&device));
        assert_eq!(
            (made.sets, made.plays.into_iter().collect::<Vec<_>>()),
            (1, vec!["Harbor.kf".to_owned()])
        );
        assert_eq!(named(&*here()), [("Tuesday".to_owned(), 1)]);
        // Moved: beside the account's own, which is as it was.
        let take = theirs.take.clone().unwrap();
        let went = pollster::block_on(take(in_account.clone(), vec![chart("Harbor")])).unwrap();
        let project = DocPath::new("Studio/Songs/Harbor 2/Harbor 2.session").unwrap();
        assert_eq!(went, [("Harbor.kf".to_owned(), project)]);
        let both = [("Tuesday".to_owned(), 2), ("Tuesday 2".to_owned(), 1)];
        assert_eq!(named(&*in_account), both);
        let notes = |sets: &dyn Sets| {
            let shelf = sets.shelf();
            let set = shelf.setlists.setlists().find(|set| set.name == "Tuesday 2").unwrap();
            set.entries[0].notes.clone()
        };
        assert_eq!(notes(&*in_account), "Slow at the end");
        drop(in_account);
        // Closed before it was written, and opened again: once, not twice.
        let opened = pollster::block_on(async {
            let opened = open(OnDevice::new(drive.clone(), device.clone()), org()).await.unwrap();
            let key = setlist_drive::on_device::key(&org(), Some("somebody"));
            setlist_drive::on_device::keep(&opened, device.clone(), &key).await;
            setlist_drive::on_device::take_up(&opened, device.clone(), &|_| unreachable!("taken already")).await;
            opened
        });
        assert_eq!(named(&opened), both);
        assert_eq!(save(&opened), None);
        drop(opened);
        let there = read(&drive);
        assert_eq!(named(&there), both, "on the account's Drive");
        assert_eq!(
            pressed(&there, "Tuesday", 0).from,
            "Studio/Songs/Harbor/Harbor.session",
            "theirs is theirs"
        );
        let project = pressed(&there, "Tuesday 2", 0).from;
        assert_eq!(project, "Studio/Songs/Harbor 2/Harbor 2.session", "mine a project from a copy");
        let text = pollster::block_on(drive.read(&org(), &DocPath::new(&project).unwrap())).unwrap();
        let song = session_text::from_text(&String::from_utf8(text).unwrap()).unwrap();
        assert_ne!(song, project::ProjectState::default(), "with the chart in it");
        assert_eq!(named(&*sets(&account())), both);
        assert!(named(&*here()).is_empty(), "and no more here");
    }

    #[test]
    fn a_show_made_signed_out_never_takes_the_place_of_the_accounts() {
        use setlist::Event;
        let (drive, device) = (drive(), Memory::default());
        let show = |notes: &str| {
            let mut event = Event::named("sunday", "Sunday");
            event.notes = notes.to_owned();
            SetlistAction::PutEvent { event }
        };
        let there = read(&drive);
        there.change(show("theirs")).unwrap();
        assert_eq!(save(&there), None);
        let page = sets(&reads_here(FakeDrive::new(), device.clone(), OpenSets::default()));
        page.change(vec![show("made here")]).unwrap();
        drop(page);
        let reads = reads(OnDevice::new(drive.clone(), device.clone()), org(), device.clone(), None);
        let account = sets(&reads);
        assert_eq!(account.shelf().setlists.events().count(), 1, "until it's asked for");
        pollster::block_on(reads.take.clone().unwrap()(account.clone(), Vec::new())).unwrap();
        let shelf = account.shelf();
        let notes: Vec<&str> = shelf.setlists.events().map(|event| event.notes.as_str()).collect();
        assert_eq!(notes, ["theirs", "made here"], "beside it");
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

    #[test]
    fn what_another_page_set_aside_is_taken_up_by_one_that_reads_it() {
        let (drive, device) = (drive(), Memory::default());
        let here = page(&drive, &device);
        drive.network(Network::Down);
        let id = made(&here);
        assert!(save(&here).is_some() && here.is_kept());
        drop(here);
        device.close_pages();
        let waits = device.things.borrow_mut().remove("setlists").expect("put away");
        device.things.borrow_mut().insert("setlists/unread".to_owned(), waits);
        drive.network(Network::Up);
        let next = page(&drive, &device);
        assert!(next.waits() && next.shelf().setlists.get(&id).is_some());
        assert!(
            !device.things.borrow().contains_key("setlists/unread"),
            "in the page's own place now"
        );
    }

    thread_local! {
        /// The device of the window under test: a page opened again has the same.
        static DEVICE: Memory = Memory::default();
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    /// The window with nobody signed in, as the page opens it.
    #[component]
    fn Nobody() -> Element {
        let mut state = use_signal(|| None::<Keyflow>);
        let looked = use_memo(move || state().is_some_and(|keyflow| keyflow.space() == SpaceId::Setlists));
        let sign_in = Offer {
            label: "Sign in".to_owned(),
            press: Rc::new(|| ASKED.set(ASKED.get() + 1)),
        };
        let reads = use_hook(|| reads_here(FakeDrive::new(), DEVICE.with(Memory::clone), OpenSets::default()));
        let said = use_callback(|why: String| panic!("{why}"));
        let sets = use_setlists(Some(reads), Some(sign_in), None, looked.into(), use_hook(today), said);
        let supply = use_hook(|| Supply {
            sets: Some(sets),
            home_first: true,
            ..Supply::default()
        });
        rsx! {
            KeyflowWindow { title: "Keyflow", library: vec![chart("Loose")], open: None, supply, ready: move |keyflow| state.set(Some(keyflow)) }
        }
    }

    thread_local! {
        /// The Drive of whoever signs in to the window under test.
        static DRIVE: std::cell::RefCell<FakeDrive> = std::cell::RefCell::new(FakeDrive::new());
        static STATE: Cell<Option<Keyflow>> = const { Cell::new(None) };
    }

    /// The window with ann signed in, as the page opens it, over the same device.
    #[component]
    fn Ann() -> Element {
        let mut state = use_signal(|| None::<Keyflow>);
        let looked = use_memo(move || state().is_some_and(|keyflow| keyflow.space() == SpaceId::Setlists));
        let (device, drive) = (DEVICE.with(Memory::clone), DRIVE.with_borrow(FakeDrive::clone));
        let drive = OnDevice::new(drive, device.clone());
        let who = "ann@example.com";
        let reads = use_hook(|| reads(drive.clone(), org(), device.clone(), Some(who)));
        // Out of reach, a change waits, and the page says so; nothing else may be said.
        let said = use_callback(|why: String| assert!(why.starts_with("No connection"), "{why}"));
        let sets = use_setlists(Some(reads.clone()), None, None, looked.into(), use_hook(today), said);
        let from_here = use_hook(|| {
            let account = keyflow_drive::Account::new(drive, org());
            Rc::new(crate::made_here::FromHere {
                marks: crate::marks::kept(device.clone(), Some((account.clone(), who.to_owned()))),
                account,
                org: org(),
                who: who.to_owned(),
                sets: reads,
                here: Here::new(device.clone()),
                marks_here: device.clone(),
                device: device.clone(),
            })
        });
        let supply = use_hook(|| Supply {
            sets: Some(sets),
            home_first: true,
            ..Supply::default()
        });
        let library = use_hook(|| pollster::block_on(Here::new(device).charts()));
        rsx! {
            KeyflowWindow { title: "Keyflow", library, open: None, supply, ready: move |keyflow| {
                state.set(Some(keyflow));
                STATE.set(Some(keyflow));
                dioxus::core::spawn_forever(from_here.clone().offer(keyflow));
            } }
        }
    }

    /// Two charts, one marked and in a set, made with nobody signed in.
    fn made_signed_out(device: &Memory) {
        device.things.borrow_mut().clear();
        device.close_pages();
        let here = Here::new(device.clone());
        for title in ["Harbor", "Loose"] {
            let mine = keyflow_pages::chart::OpenChart {
                from: format!("{title}.kf"),
                ..keyflow_pages::chart::OpenChart::new(title, chart(title).text)
            };
            assert!(pollster::block_on(here.put(&mine)));
        }
        let marks = crate::marks::kept::<FakeDrive, Memory>(device.clone(), None);
        pollster::block_on((marks.0)("Harbor.kf", a_mark())).unwrap();
        tuesday_of(&*sets(&reads_here(FakeDrive::new(), device.clone(), OpenSets::default())), "Harbor");
    }

    fn a_mark() -> annotations::Annotations {
        use annotations::{Anchor, AnnotationAction, Annotations, Colour, Kind, Mark, Point};
        let mark = Mark {
            id: 1,
            on: Anchor {
                section: "Verse".into(),
                bar: 1,
            },
            colour: Colour::Red,
            kind: Kind::Ink {
                points: vec![Point { across: 0.5, down: 0.0 }],
            },
        };
        let drawn = Annotations::default().apply(&AnnotationAction::Draw { mark });
        drawn.expect("drawn").annotations
    }

    fn on_drive(path: &str) -> Option<String> {
        let drive = DRIVE.with_borrow(FakeDrive::clone);
        let bytes = pollster::block_on(drive.read(&org(), &DocPath::new(path)?)).ok()?;
        String::from_utf8(bytes).ok()
    }

    /// Everything on the account's Drive that a person made here.
    fn went_there() -> Vec<bool> {
        [
            "Studio/Songs/Harbor/Harbor.session",
            "Studio/Songs/Loose/Loose.session",
            "Studio/Setlists/Tuesday.setlist",
        ]
        .map(|path| on_drive(path).is_some())
        .to_vec()
    }

    /// On a shared computer the sets and charts may be another's.
    #[test]
    fn what_was_made_signed_out_is_asked_for_once_and_moves_only_when_told_to() {
        for (size, tab) in [((1280, 800), "[data-tab=Setlists]"), ((402, 860), "[data-phone-setlists]")] {
            let drive = FakeDrive::new();
            drive.add_org(org());
            DRIVE.with_borrow_mut(|there| *there = drive);
            let device = DEVICE.with(Memory::clone);
            made_signed_out(&device);

            // Asked, and nobody answers: the window is closed.
            let mut hand = Hand::over(Ann, size);
            assert!(hand.comes("[data-made-here=asks]"));
            hand.picture(&format!("made-here-asks-{}", size.0));
            drop(hand);
            device.close_pages();
            assert_eq!(went_there(), [false; 3]);

            // Not again, but Setlists offers it, and has the account's alone.
            let mut hand = Hand::over(Ann, size);
            assert!(!hand.has("[data-made-here]"), "asked once");
            hand.press(tab);
            assert!(hand.comes("[data-made-here=offers]"));
            assert!(!hand.has("[data-home-setlist=Tuesday]"));
            hand.picture(&format!("made-here-offers-{}", size.0));
            assert_eq!(went_there(), [false; 3]);

            hand.press("[data-action=made-here.move]");
            assert!(hand.comes("[data-home-setlist=Tuesday]"));
            hand.until("all of it there", || went_there() == [true; 3]);
            hand.until("nothing here", || {
                pollster::block_on(Here::new(DEVICE.with(Memory::clone)).charts()).is_empty()
            });
            hand.picture(&format!("made-here-moved-{}", size.0));
            assert_eq!(pollster::block_on(made_here(&device)).sets, 0);
            // One Harbor, the set's, with the marks made over it.
            assert!(on_drive("Studio/Songs/Harbor 2/Harbor 2.session").is_none());
            let account = keyflow_drive::Account::new(DRIVE.with_borrow(FakeDrive::clone), org());
            let song = DocPath::new("Studio/Songs/Harbor/Harbor.session").unwrap();
            let marks = pollster::block_on(account.keep_marks(&song, "ann@example.com", &annotations::Annotations::default())).unwrap();
            assert_eq!(marks, a_mark());
            assert!(!device.things.borrow().contains_key("marks//Harbor.kf"));
            let library = hand.window.in_runtime(|| STATE.get().unwrap().library.peek().clone());
            assert!(library.iter().all(|entry| entry.from.starts_with("Studio/")), "{library:?}");
        }
    }

    #[test]
    fn kept_on_this_device_or_out_of_reach_everything_stays() {
        let drive = FakeDrive::new();
        drive.add_org(org());
        DRIVE.with_borrow_mut(|there| *there = drive.clone());
        let device = DEVICE.with(Memory::clone);
        made_signed_out(&device);
        let all = |device: &Memory| {
            let charts = pollster::block_on(Here::new(device.clone()).charts()).len();
            (charts, pollster::block_on(made_here(device)).sets)
        };
        let mut hand = Hand::over(Ann, (1280, 800));
        hand.press("[data-action=made-here.keep]");
        assert!(!hand.has("[data-made-here]"));
        assert_eq!((went_there(), all(&device)), (vec![false; 3], (2, 1)));

        // The setlists read, and then no network: they wait on this device
        // for the account, and the chart in none stays where it was.
        hand.press("[data-tab=Setlists]");
        hand.settle();
        drive.network(Network::Down);
        hand.press("[data-action=made-here.move]");
        hand.until("told", || {
            let state = STATE.get().unwrap();
            let supply = state.supply.peek();
            let said = supply.as_ref().and_then(|supply| supply.made_here.as_ref()?.said.clone());
            said.is_some_and(|said| said.contains("“Loose” is still on this device"))
        });
        assert_eq!(all(&device), (1, 0));
        drop(hand);
        drive.network(Network::Up);
        device.close_pages();
        let mut hand = Hand::over(Ann, (1280, 800));
        hand.until("sent", || went_there() == [true, false, true]);
    }

    struct Hand {
        window: Headless,
        now: f64,
    }

    impl Hand {
        fn over(root: fn() -> Element, size: (u32, u32)) -> Hand {
            let mut hand = Hand {
                window: Headless::new(VirtualDom::new(root), size, 0.0),
                now: 0.0,
            };
            hand.settle();
            // Drawn once: the window knows its size then.
            let _ = hand.window.pixels();
            hand.settle();
            hand
        }

        /// The window run until `there`.
        fn until(&mut self, what: &str, there: impl Fn() -> bool) {
            let began = std::time::Instant::now();
            while !self.window.in_runtime(&there) {
                assert!(began.elapsed().as_secs() < 15, "never: {what}");
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.settle();
            }
        }

        /// Whether `selector` is drawn, or will be soon.
        fn comes(&mut self, selector: &str) -> bool {
            let began = std::time::Instant::now();
            while !self.has(selector) && began.elapsed().as_secs() < 15 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.settle();
            }
            self.has(selector)
        }

        fn page(size: (u32, u32)) -> Hand {
            let mut hand = Hand::over(Nobody, size);
            hand.picture(&format!("kept-here-home-{}", size.0));
            hand
        }

        fn settle(&mut self) {
            for _ in 0..12 {
                self.now += 50.0;
                self.window.settle(self.now);
            }
        }

        fn has(&self, selector: &str) -> bool {
            self.window.find(selector).is_some()
        }

        fn press(&mut self, selector: &str) {
            // Charts are read off the window's thread: it comes when it comes.
            let began = std::time::Instant::now();
            while !self.has(selector) && began.elapsed().as_secs() < 10 {
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.settle();
            }
            let spot = self.window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
            self.window.down(spot, self.now);
            self.window.up(spot, self.now + 40.0);
            self.settle();
        }

        fn picture(&mut self, name: &str) {
            if let Some(folder) = std::env::var_os("SETLIST_PICTURES") {
                let to = Path::new(&folder).join(format!("{name}.png"));
                headless_window::write_png(&to, &self.window.pixels()).expect("written");
            }
        }
    }

    #[test]
    fn signed_out_a_set_of_this_devices_charts_is_made_opened_and_there_again() {
        for (size, tab) in [((1280, 800), "[data-tab=Setlists]"), ((402, 860), "[data-phone-setlists]")] {
            DEVICE.with(|device| device.things.borrow_mut().clear());
            let mut hand = Hand::page(size);
            hand.press(tab);
            hand.press("[data-home-press=sign-in]");
            assert_eq!(ASKED.take(), 1, "the way to an account is there too");
            hand.press("[data-home-press=new-set]");
            hand.press("[data-set-field=Title]");
            for letter in "Friday".chars() {
                hand.window.key(&letter.to_string(), hand.now);
            }
            hand.settle();
            hand.press("[data-set-press=make]");
            hand.press("[data-set-press=add-songs]");
            hand.press("[data-set-add-chart=Loose]");
            hand.picture(&format!("kept-here-{}", size.0));
            drop(hand);

            // The page closed, and opened again.
            let mut hand = Hand::page(size);
            hand.press(tab);
            hand.picture(&format!("kept-here-again-{}", size.0));
            hand.press("[data-home-setlist=Friday]");
            hand.press("[data-home-song=Loose]");
            assert!(!hand.has("[data-setlists-said]"), "its chart is open");
            assert!(hand.has("[data-set-name]"), "from its set");
        }
    }
}
