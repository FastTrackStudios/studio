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
use keyflow_pages::setlists::{Projects, Setlists, start};
use keyflow_pages::state::Entry;
use launcher_model::editing::{self, Open, Shelf};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RunningOrder};
use launcher_view::editing::Change;
use setlist::{Date, SetlistAction, SetlistId, SetlistStore as _};
use setlist_drive::{Library, Saved, doc_path};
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

/// `org`'s setlists on `drive`.
pub fn reads<D: DriveAccess + Clone + 'static>(drive: D, org: OrgId) -> Reads {
    Reads(Rc::new(move || {
        let (drive, org) = (drive.clone(), org.clone());
        Box::pin(async move {
            let opened = open(drive, org).await.map_err(|why| format!("Your setlists couldn't be read: {why}"))?;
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
            .try_for_each(|action| self.store.execute(action).map_err(|why| why.to_string()))
    }

    fn keep(&self, told: Box<dyn Fn(Option<Wrong>)>) {
        setlist_drive::save_soon(self, move |saved| told(wrong(saved)));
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
    let mut away = use_signal(|| false);
    let told = use_callback(move |wrong: Option<Wrong>| {
        // Said once, not at every try.
        let again = wrong.as_ref().is_some_and(|wrong| wrong.again);
        let was = away.replace(again);
        let Some(wrong) = wrong else { return };
        refresh(());
        if !(again && was) {
            said.call(wrong.why);
        }
        if again {
            dioxus::prelude::spawn(async move {
                web_page::sleep(AGAIN_AFTER_MS).await;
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
                        heard.set(read.watch(Box::new(move || refresh(()))));
                        sets.set(Some(read));
                        refresh(());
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
