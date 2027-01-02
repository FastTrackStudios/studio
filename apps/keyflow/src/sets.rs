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
use setlist::{SetlistAction, SetlistId, SetlistStore as _, SetlistStoreRef};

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
    let path = Path::new(&entry.from);
    let song = crate::desktop::song(path, &text)?;
    crate::desktop::SAVER.opened(path, session_text::to_text(&song), text);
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

/// `text`, a chart called `title`, made a project of its own in `songs`:
/// its folder there. The chart it's copied from is left as it is.
///
/// # Errors
///
/// It doesn't lay out, or can't be written, in words.
pub fn project_from(songs: &Path, title: &str, text: &str) -> Result<PathBuf, String> {
    let project = library_bundle::charted(text, title)?;
    let wanted = song::folder_for(title);
    let folder = launcher_home::new_project_folder(songs, wanted.as_ref().map(song::RelativePath::as_str));
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let file = folder.join(format!("{name}.session"));
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&file, session_text::to_text(&project)))
        .map_err(|why| format!("{title}'s project couldn't be made: {why}"))?;
    Ok(folder)
}

/// What puts the chart `entry` in `set`, once it's a song of the library's.
fn chart_into(store: &SetlistStoreRef, songs: &Path, set: &SetlistId, entry: &Entry) -> Result<SetlistAction, String> {
    let gone = || "That setlist is gone".to_owned();
    store.setlists().get(set).ok_or_else(gone)?;
    let text = std::fs::read_to_string(&entry.from).map_err(|why| format!("{} couldn't be read: {why}", entry.title))?;
    let folder = project_from(songs, &entry.title, &text)?;
    let made = folder
        .file_name()
        .and_then(|name| song::RelativePath::new(&name.to_string_lossy()).ok());
    let library = store.library();
    let song = made.and_then(|made| library.in_folder(&made));
    let song = song.ok_or_else(|| format!("{} isn't in the library yet: add it from there", entry.title))?;
    Ok(editing::add_song(store.setlists().get(set).ok_or_else(gone)?, &song.song))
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
    let (up, coming) = (use_signal(|| None), use_signal(|| None));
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
            made: Rc::new(std::sync::mpsc::channel()),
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
    let add_chart = use_callback({
        let desk = sets.clone();
        move |(set, entry): (SetlistId, Entry)| {
            if let Some(desk) = &desk {
                desk.add_chart(set, entry);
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
    let projects = use_hook(|| {
        let folders = sets.as_ref()?.folders.clone();
        Some(Projects(Rc::new(move |open| folders.project(open))))
    });
    let reader = use_hook(|| {
        Reader(Rc::new(|entry: &Entry| {
            let entry = entry.clone();
            let (tell, told) = futures_channel::oneshot::channel();
            std::thread::spawn(move || tell.send(read(&entry)));
            Box::pin(async move { told.await.unwrap_or_else(|_| Err("the reading stopped".to_owned())) })
        }))
    });
    let found = projects.map(|projects| Setlists {
        sign_in: None,
        only_here: None,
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
        read: Some(reader),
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
    /// Charts made projects, each to be put in its set.
    made: Rc<Made>,
}

type Made = (
    std::sync::mpsc::Sender<Result<SetlistAction, String>>,
    std::sync::mpsc::Receiver<Result<SetlistAction, String>>,
);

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

    /// `entry`'s copy made a project, away from the window, and put in `set`.
    fn add_chart(&self, set: SetlistId, entry: Entry) {
        let (store, songs, tell) = (self.store.clone(), self.folders.songs.clone(), self.made.0.clone());
        std::thread::spawn(move || tell.send(chart_into(&store, &songs, &set, &entry)));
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
        for made in self.made.1.try_iter() {
            match made {
                Ok(action) => self.keep(vec![action], None),
                Err(why) => said.call(why),
            }
        }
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
    use everywhere::Person as _;
    use setlist_conformance::everywhere;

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

    thread_local! {
        static FOLDERS: std::cell::RefCell<Option<Folders>> = const { std::cell::RefCell::new(None) };
        static OPENED: std::cell::Cell<Option<keyflow_pages::state::Keyflow>> = const { std::cell::Cell::new(None) };
    }

    /// Keyflow's window over the setlists in `FOLDERS`, as `desktop` has it.
    #[component]
    fn Root() -> Element {
        let refused = use_callback(|why: String| panic!("refused: {why}"));
        let sets = use_setlists(FOLDERS.with_borrow(Clone::clone), refused);
        let supply = use_hook(|| keyflow_pages::supply::Supply {
            sets,
            home_first: true,
            ..Default::default()
        });
        rsx! {
            keyflow_pages::window::KeyflowWindow {
                title: "Keyflow",
                library: vec![],
                open: None,
                supply,
                ready: move |keyflow| OPENED.set(Some(keyflow)),
            }
        }
    }

    struct Person {
        window: headless_window::Headless,
        started: std::time::Instant,
    }

    impl Person {
        fn at(root: &Path) -> Person {
            let at = library_bundle::Folders::in_root(root);
            FOLDERS.set(Some(Folders {
                songs: at.songs,
                setlists: at.setlists,
            }));
            let window = headless_window::Headless::new(VirtualDom::new(Root), (1280, 800), 0.0);
            Person {
                window,
                started: std::time::Instant::now(),
            }
        }

        fn frame(&mut self) -> f64 {
            let now = self.started.elapsed().as_secs_f64() * 1000.0;
            self.window.settle(now);
            now
        }

        fn until(&mut self, what: &str, done: impl Fn(&mut Person) -> bool) {
            let started = std::time::Instant::now();
            while !done(self) {
                assert!(started.elapsed() < Duration::from_secs(30), "{what} never came");
                self.frame();
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }

    impl everywhere::Person for Person {
        fn press(&mut self, selector: &str) {
            self.until(selector, |person| person.window.middle(selector).is_some());
            // Where it rests.
            for _ in 0..4 {
                self.frame();
            }
            let spot = self.window.middle(selector).expect("still there");
            let now = self.frame();
            self.window.down(spot, now);
            self.window.up(spot, now + 16.0);
            self.frame();
        }

        fn press_song(&mut self, title: &str) {
            let row = |person: &Person| {
                let tree = person.window.tree();
                let named = |(name, value): &(String, String)| name == "data-home-song" && value == title;
                let shown = |element: &&headless_window::Element| element.shown.3 > 0.0 && element.attrs.iter().any(named);
                let row = tree.elements.iter().find(shown).map(|element| element.shown);
                row.map(|(x, y, _, height)| (x + 110.0, y + height / 2.0))
            };
            self.until(title, |person| row(person).is_some());
            let spot = row(self).expect("still there");
            let now = self.frame();
            self.window.down(spot, now);
            self.window.up(spot, now + 16.0);
            self.frame();
        }

        fn key(&mut self, name: &str) {
            let now = self.frame();
            self.window.key(name, now);
        }

        fn has(&self, selector: &str) -> bool {
            self.window.find(selector).is_some()
        }
    }

    fn library(root: &Path) -> library_bundle::Folders {
        let folders = library_bundle::Folders::in_root(root);
        let store = keyflow_desktop_assembly::setlists(folders.songs.clone(), folders.setlists.clone());
        library_bundle::give_made_up(&folders, 20_000, &store).expect("the made-up library");
        folders
    }

    #[test]
    fn a_setlist_made_here_is_the_file_every_app_writes() {
        let root = tempfile::tempdir().unwrap();
        let folders = library(root.path());
        let mut person = Person::at(root.path());
        person.press("[data-tab=Setlists]");
        person.press("[data-home-press=new-set]");
        everywhere::name_it(&mut person);
        everywhere::fill_it(&mut person);
        let text = || std::fs::read_to_string(folders.setlists.join(everywhere::FILE)).unwrap_or_default();
        person.until("the key, kept", |_| text().contains("key D"));
        everywhere::is_it(&text());
    }

    #[test]
    fn a_setlist_another_app_made_opens_here_and_its_song_is_a_chart() {
        let root = tempfile::tempdir().unwrap();
        let folders = library(root.path());
        std::fs::write(folders.setlists.join(everywhere::FILE), everywhere::TEXT).unwrap();
        let mut person = Person::at(root.path());
        person.press("[data-tab=Setlists]");
        person.press(&format!("[data-home-setlist={}]", everywhere::NAME));
        person.press("[data-set-edit=\"2\"]");
        assert!(person.has("[data-set-editor=\"2\"]"));
        let (_, second) = everywhere::SONGS[1];
        person.press_song(second);
        let charts = |person: &mut Person| {
            let keyflow = OPENED.get().expect("the window told its state");
            person.window.in_runtime(|| {
                let titles: Vec<String> = keyflow.open_tabs().into_iter().map(|tab| tab.title).collect();
                (titles, keyflow.in_set().map(|here| (here.place, here.songs)))
            })
        };
        person.until("its chart", |person| charts(person) == (vec![second.to_owned()], Some((2, 2))));
    }

    /// A chart in a folder of its own, put in a set.
    #[test]
    fn a_chart_added_to_a_set_is_a_project_made_from_a_copy() {
        let at = tempfile::tempdir().unwrap();
        let folders = Folders::within(at.path()).unwrap();
        let store = keyflow_desktop_assembly::setlists(folders.songs.clone(), folders.setlists.clone());
        let (id, actions) = editing::make(
            &store.setlists(),
            &editing::NewSet {
                name: "Evening".to_owned(),
                ..editing::NewSet::default()
            },
        )
        .unwrap();
        for action in actions {
            store.execute(action).unwrap();
        }
        let file = at.path().join("Loose Ends.kf");
        let text = "Loose Ends\n#C 120bpm 4/4\n\nVS 4\nC | Am | F | G\n";
        std::fs::write(&file, text).unwrap();
        let entry = Entry {
            title: "Loose Ends".to_owned(),
            from: file.display().to_string(),
            text: String::new(),
            song: None,
            snippet: false,
            unread: false,
        };
        store.execute(chart_into(&store, &folders.songs, &id, &entry).unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the chart is as it was");
        // Pressed in the set, it's the project, and the chart is in it.
        let shelf = Shelf {
            setlists: store.setlists(),
            library: store.library(),
        };
        let added = shelf.setlists.get(&id).unwrap().entries[0].id;
        let open = editing::open_entry(&shelf, &editing::Playing { setlist: id, entry: added }).unwrap();
        let opened = read(&folders.project(&open).unwrap()).unwrap();
        assert!(opened.from.ends_with("Songs/Loose Ends/Loose Ends.session"), "{}", opened.from);
        assert!(opened.text.contains("Am"), "{}", opened.text);
        // Another of the name doesn't go over it.
        let another = project_from(&folders.songs, "Loose Ends", text).unwrap();
        assert!(another.ends_with("Loose Ends 2"), "{}", another.display());
    }
}
