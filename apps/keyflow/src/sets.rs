//! The setlists on this computer: the folders every Studio app reads
//! (`studio-config`), shown and changed on Keyflow's Setlists page. What
//! changes shows at once; the files are read and written on a thread of
//! their own ([`launcher_home::keeper`]).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dioxus::prelude::*;
use keyflow_pages::setlists::{Projects, Setlists, go, start};
use keyflow_pages::state::Entry;
use keyflow_pages::supply::Reader;
use launcher_home::files::Disk;
use launcher_home::keeper::{Keeper, On};
use launcher_model::Launcher;
use launcher_model::editing::{self, Open, Shelf};
use launcher_model::navigation::{Opened, Where};
use launcher_view::editing::Change;
use setlist::{SetlistAction, SetlistId, SetlistStoreRef};

/// Where the songs and the setlists are, as the apps' configuration says;
/// none when it says nothing, or can't be read.
#[cfg_attr(feature = "phone", allow(dead_code))]
pub fn folders(
    env: &dyn Fn(&str) -> Option<String>,
    data: Option<PathBuf>,
    config: Option<PathBuf>,
    home: Option<PathBuf>,
) -> Option<Folders> {
    let platform = studio_config::Platform {
        data_dir: data,
        config_dir: config,
        home_dir: home,
        ..studio_config::Platform::default()
    };
    let read = |file: &Path| match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    };
    match studio_config::load(env, &platform, &read) {
        Ok(config) => Some(Folders {
            songs: config.songs,
            setlists: config.setlists,
        })
        .filter(|folders| !folders.setlists.as_os_str().is_empty()),
        Err(why) => {
            tracing::warn!(%why, "keyflow: no setlists, the configuration doesn't read");
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub songs: PathBuf,
    pub setlists: PathBuf,
}

impl Folders {
    /// `Songs` and `Setlists` in `documents`, made when they aren't there: a
    /// phone's, where the Files app shows them and projects are put in them.
    #[cfg_attr(not(feature = "phone"), allow(dead_code))]
    pub fn within(documents: &Path) -> Option<Self> {
        let folders = Self {
            songs: documents.join("Songs"),
            setlists: documents.join("Setlists"),
        };
        for folder in [&folders.songs, &folders.setlists] {
            if let Err(why) = std::fs::create_dir_all(folder) {
                tracing::warn!(keyflow.path = %folder.display(), %why, "keyflow: no folder for setlists");
                return None;
            }
        }
        Some(folders)
    }

    /// Where the setlists are, as a person finds them.
    fn found_in(&self) -> String {
        if cfg!(feature = "phone") {
            "Keyflow's Setlists folder in the Files app".to_owned()
        } else {
            self.setlists.display().to_string()
        }
    }

    /// A song's project as an entry to open, read when it's opened.
    ///
    /// # Errors
    ///
    /// It has no project, or its folder has no session in it.
    pub fn project(&self, open: &Open) -> Result<Entry, String> {
        let session = open.session.as_ref().ok_or_else(|| format!("{} has no project yet", open.title))?;
        let folder = self.songs.join(session.as_str());
        let file = launcher_home::session_file(&Disk, &folder).ok_or_else(|| format!("{}'s project isn't on this computer", open.title))?;
        Ok(Entry {
            title: open.title.clone(),
            from: file.display().to_string(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: true,
        })
    }

    fn listed(&self, shelf: &Shelf) -> Launcher {
        Launcher {
            setlists_folder: self.found_in(),
            ..editing::listed(shelf, &self.songs.display().to_string(), launcher_home::today())
        }
    }
}

/// `entry`'s session read: its song, and the chart in it (none yet: an
/// empty one, to be written).
///
/// # Errors
///
/// It can't be read, in words.
pub fn read(entry: &Entry) -> Result<Entry, String> {
    let text = std::fs::read_to_string(&entry.from).map_err(|why| why.to_string())?;
    let song = session_text::from_text(&text).map_err(|why| why.to_string())?;
    let chart = session_chart::open(&song)
        .map(|document| session_chart::text_of(&song, &document))
        .unwrap_or_default();
    Ok(Entry {
        text: chart,
        song: Some(Box::new(song)),
        unread: false,
        ..entry.clone()
    })
}

/// The setlists read again: what was put in their folder meanwhile.
#[cfg_attr(not(feature = "phone"), allow(dead_code))]
pub fn again(sets: &Setlists) {
    if let Some(act) = sets.act {
        act.call(Change {
            actions: Vec::new(),
            then: None,
        });
    }
}

/// The setlists in `folders`, for the window; `said` tells what couldn't be done.
pub fn use_setlists(folders: Option<Folders>, said: Callback<String>) -> Option<Setlists> {
    let home = use_signal(Launcher::default);
    let shelf = use_signal(Shelf::default);
    let at = use_signal(start);
    let order = use_signal(|| None);
    let (up, leaving) = (use_signal(|| None), use_signal(|| None));
    let sets = use_hook(|| {
        let folders = folders?;
        let keeper = Rc::new(Keeper::start(Arc::new(Disk), Some(folders.setlists.clone())));
        let store = keyflow_desktop_assembly::setlists(folders.songs.clone(), folders.setlists.clone());
        let desk = Desk {
            keeper,
            store,
            folders,
            home,
            shelf,
            at,
            order,
        };
        desk.keep(Vec::new(), None);
        Some(desk)
    });
    let act = use_callback({
        let desk = sets.clone();
        move |change: Change| {
            if let Some(desk) = &desk
                && let Err(why) = desk.act(change)
            {
                said.call(why);
            }
        }
    });
    let show = use_callback({
        let desk = sets.clone();
        move |_: SetlistId| {
            if let Some(desk) = &desk {
                desk.keep(Vec::new(), None);
            }
        }
    });
    let found = sets.as_ref().map(|desk| Setlists {
        home,
        shelf,
        at,
        order,
        up,
        leaving,
        act: Some(act),
        show,
        projects: use_hook(|| {
            let folders = desk.folders.clone();
            Projects(Rc::new(move |open| folders.project(open)))
        }),
        read: Some(use_hook(|| {
            Reader(Rc::new(|entry: &Entry| {
                let entry = entry.clone();
                let (tell, told) = futures_channel::oneshot::channel();
                std::thread::spawn(move || tell.send(read(&entry)));
                Box::pin(async move { told.await.unwrap_or_else(|_| Err("the reading stopped".to_owned())) })
            }))
        })),
    });
    use_future({
        let (desk, found) = (sets, found.clone());
        move || {
            let (desk, found) = (desk.clone(), found.clone());
            async move {
                let (Some(desk), Some(found)) = (desk, found) else { return };
                loop {
                    let wait = if desk.keeper.busy() { 20 } else { 200 };
                    futures_timer::Delay::new(Duration::from_millis(wait)).await;
                    desk.arrived(&found, said);
                }
            }
        }
    });
    found
}

/// The setlists as the window holds them, and the thread that keeps them.
#[derive(Clone)]
struct Desk {
    keeper: Rc<Keeper>,
    store: SetlistStoreRef,
    folders: Folders,
    home: Signal<Launcher>,
    shelf: Signal<Shelf>,
    at: Signal<Where>,
    order: Signal<Option<launcher_model::RunningOrder>>,
}

impl Desk {
    /// `actions` kept (none: only read again), then `then` shown.
    fn keep(&self, actions: Vec<SetlistAction>, then: Option<SetlistId>) {
        let showing = match self.at.peek().top() {
            Some(Opened::Setlist(id)) => Some(id.clone()),
            _ => None,
        };
        let on = On {
            store: self.store.clone(),
            showing,
            lights: false,
        };
        self.keeper.keep(on, actions, then);
    }

    /// `change` shown now, and kept.
    fn act(&self, change: Change) -> Result<(), String> {
        let after = self.shelf.peek().after(&change.actions)?;
        let amended = self.order.peek().as_ref().and_then(|order| editing::amended(order, &after));
        let (mut order, mut shelf) = (self.order, self.shelf);
        if amended.is_some() {
            order.set(amended);
        }
        shelf.set(after);
        self.keep(change.actions, change.then);
        Ok(())
    }

    /// What the thread is done with, shown: once nothing more is asked of
    /// it, for what's asked since has more in it.
    fn arrived(&self, sets: &Setlists, said: Callback<String>) {
        let kept = self.keeper.arrived();
        let settled = !self.keeper.busy();
        for kept in kept {
            if let Some(why) = kept.refused {
                said.call(why);
            }
            let (mut home, mut shelf, mut order) = (self.home, self.shelf, self.order);
            if settled {
                home.set(self.folders.listed(&kept.shelf));
                shelf.set(kept.shelf);
            }
            if let Some(set) = kept.then {
                go(sets, keyflow_pages::setlists::start().push(Opened::Setlist(set)));
            }
            let shown = match self.at.peek().top() {
                Some(Opened::Setlist(id)) => Some(id.clone()),
                _ => None,
            };
            if settled && kept.order.as_ref().map(|order| &order.id) == shown.as_ref() {
                order.set(kept.order);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folders a configuration names, whatever this computer's own say.
    #[test]
    fn the_folders_are_the_ones_every_app_is_configured_with() {
        let at = tempfile::tempdir().unwrap();
        let config = at.path().join("studio.styx");
        std::fs::write(
            &config,
            format!("version 1\nsongs \"{0}/Songs\"\nsetlists \"{0}/Setlists\"\n", at.path().display()),
        )
        .unwrap();
        let env = |name: &str| (name == "STUDIO_CONFIG").then(|| config.display().to_string());
        let found = folders(&env, None, None, None).expect("it says where");
        assert_eq!((found.songs, found.setlists), (at.path().join("Songs"), at.path().join("Setlists")));
        assert_eq!(folders(&|_| None, None, None, None), None, "it says nothing");
    }

    #[test]
    fn a_phones_folders_are_made_in_its_documents() {
        let at = tempfile::tempdir().unwrap();
        let found = Folders::within(at.path()).expect("made");
        assert!(at.path().join("Songs").is_dir() && at.path().join("Setlists").is_dir());
        assert_eq!(Folders::within(at.path()), Some(found.clone()), "and found again");
        assert!(!found.listed(&Shelf::default()).setlists_folder.is_empty(), "the page says where");
    }
}
