//! A panel in a window of its own: the mixer on another display, the editor
//! under it, the performance meter in a corner.
//!
//! A panel's key goes round three ways ([`dock_model::own_window::next`]):
//! in the main window, in a window of its own, closed. Which are open is
//! kept a screenset, with where each was on every display and desktop, in
//! this computer's own file: a screenset recalled opens its windows where
//! they were, and one whose display is gone opens on one that's there.
//!
//! | Window | Each frame |
//! |---|---|
//! | the main one | opens and closes the others as its screenset says, notes one shut by hand |
//! | a panel's own | says where it stands, once a second |
//! | both | what one selected is selected in the others |
//!
//! A panel's window is a window of the same person on the same engine, as the
//! stage desk's are ([`crate::stage`]): it plays and edits the same song.
//! What opens real windows is the host's ([`WindowHost`], `launch::native`);
//! where a system has it, [`placing`] puts them on their display.

pub mod placing;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use dock_model::dockspace::Dockspace;
use dock_model::own_window::{Display, Next, Opens, OwnWindows, WindowPlace, next};

use crate::screen::{EDITOR, Platform, Screen};
use crate::studio::Studio;

/// The panel with the performance meter.
pub const PERFORMANCE: &str = key_bindings::command::PERFORMANCE;

/// The panels that can have a window of their own, and what it's titled.
const PANELS: [(&str, &str); 4] = [
    ("mixer", "Mixer"),
    (EDITOR, "Editor"),
    ("fx-row", "FX"),
    (PERFORMANCE, "Performance"),
];

/// What `kind`'s window is titled.
pub(crate) fn title(kind: &str) -> String {
    PANELS
        .iter()
        .find(|(each, _)| *each == kind)
        .map_or(kind, |(_, title)| title)
        .to_owned()
}

/// Where this computer keeps them, if it names a folder.
#[cfg(feature = "window")]
pub(crate) fn file() -> Option<PathBuf> {
    Some(crate::kept_view::folder()?.with_file_name("windows.json"))
}

/// How often a panel's window says where it stands.
const PLACE_EVERY_MS: f64 = 1_000.0;

/// What opens the windows.
pub trait WindowHost {
    fn open(&self, kind: &str, title: &str, opens: &Opens);
    fn close(&self, kind: &str);
    fn is_open(&self, kind: &str) -> bool;
    fn displays(&self) -> Vec<Display>;
}

/// A window asked for, until it's shut.
struct Asked {
    kind: String,
    /// It has been there: gone since, a hand shut it.
    was_there: bool,
    /// Whose hands and copy of the song it is, once it's made.
    studio: Option<Rc<RefCell<Studio>>>,
}

/// The panels' own windows, as the main window keeps them.
pub struct OwnPanels {
    host: Box<dyn WindowHost>,
    kept: RefCell<OwnWindows>,
    file: Option<PathBuf>,
    /// The screenset the windows open now are beside.
    set: RefCell<Option<String>>,
    open: RefCell<Vec<Asked>>,
    /// The selection as whichever window changed it last has it, and how
    /// many times it was changed.
    selected: RefCell<(u64, timeline::Presence)>,
    /// Panels whose keys were pressed in a window of their own.
    pressed: RefCell<Vec<String>>,
    /// Items double-clicked in the main window, for the editor in its own.
    edited: RefCell<Option<(Vec<item::ItemId>, Option<track::TrackId>)>>,
}

impl OwnPanels {
    /// The windows `host` opens, with what `file` has kept of them.
    #[must_use]
    pub fn new(host: Box<dyn WindowHost>, file: Option<PathBuf>) -> Rc<OwnPanels> {
        let kept = file
            .as_deref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| OwnWindows::from_json(&text))
            .unwrap_or_default();
        Rc::new(OwnPanels {
            host,
            kept: RefCell::new(kept),
            file,
            set: RefCell::default(),
            open: RefCell::default(),
            selected: RefCell::default(),
            pressed: RefCell::default(),
            edited: RefCell::default(),
        })
    }

    /// `kind`'s window is at `place`, beside the screenset shown.
    pub fn moved(&self, kind: &str, place: WindowPlace) {
        let set = self.set.borrow().clone();
        if let Some(set) = set {
            self.keep(|kept| kept.moved(&set, kind, place));
        }
    }

    /// Changes what's kept, and writes it when that changed anything.
    fn keep(&self, change: impl FnOnce(&mut OwnWindows)) {
        let mut kept = self.kept.borrow_mut();
        let was = kept.clone();
        change(&mut kept);
        if *kept == was {
            return;
        }
        let Some(file) = &self.file else { return };
        let written = kept.to_json().map_err(|why| why.to_string()).and_then(|text| {
            let beside = file.with_extension("json.new");
            file.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&beside, text))
                .and_then(|()| std::fs::rename(&beside, file))
                .map_err(|why| why.to_string())
        });
        if let Err(why) = written {
            tracing::warn!(%why, "where the panels' windows are isn't kept");
        }
    }

    fn open_window(&self, set: &str, kind: &str) {
        let Some((_, title)) = PANELS.iter().find(|(each, _)| *each == kind) else {
            return;
        };
        if self.open.borrow().iter().any(|asked| asked.kind == kind) {
            return;
        }
        let opens = self.kept.borrow().opens(set, kind, &self.host.displays());
        self.host.open(kind, title, &opens);
        self.open.borrow_mut().push(Asked {
            kind: kind.to_owned(),
            was_there: false,
            studio: None,
        });
    }

    /// `kind`'s window shut, and its copy of the song let go of.
    fn close_window(&self, screen: &Screen, kind: &str) {
        self.host.close(kind);
        let mut open = self.open.borrow_mut();
        let Some(at) = open.iter().position(|asked| asked.kind == kind) else {
            return;
        };
        let asked = open.remove(at);
        if let (Some(studio), Some(hub)) = (asked.studio, &screen.platform.hub) {
            hub.borrow_mut().remove_window(&studio);
        }
    }

    /// The windows open are those `set` has: after a screenset is recalled,
    /// and as the program starts.
    fn beside(&self, screen: &Screen, set: Option<String>) {
        if *self.set.borrow() == set {
            return;
        }
        *self.set.borrow_mut() = set.clone();
        let wanted: Vec<String> = set
            .iter()
            .flat_map(|set| self.kept.borrow().open(set).map(str::to_owned).collect::<Vec<_>>())
            .collect();
        let open: Vec<String> = self.open.borrow().iter().map(|asked| asked.kind.clone()).collect();
        for kind in open.iter().filter(|kind| !wanted.contains(kind)) {
            self.close_window(screen, kind);
        }
        for kind in wanted {
            self.open_window(set.as_deref().unwrap_or_default(), &kind);
        }
    }

    /// The windows a hand has shut stay shut.
    fn see_shut(&self, screen: &Screen) {
        let shut: Vec<String> = {
            let mut open = self.open.borrow_mut();
            open.iter_mut()
                .filter_map(|asked| {
                    let is_there = self.host.is_open(&asked.kind);
                    let is_shut = asked.was_there && !is_there;
                    asked.was_there |= is_there;
                    is_shut.then(|| asked.kind.clone())
                })
                .collect()
        };
        let set = self.set.borrow().clone();
        for kind in shut {
            self.close_window(screen, &kind);
            if let Some(set) = &set {
                self.keep(|kept| kept.set_open(set, &kind, false));
            }
        }
    }

    /// A window of `main`'s person for `kind`, on the same engine.
    ///
    /// # Errors
    /// No engine is in this process, or the window couldn't join it.
    pub fn platform(self: &Rc<Self>, main: &Platform, kind: &str) -> Result<Platform, String> {
        let hub = main.hub.clone().ok_or("no engine in this window")?;
        let studio = hub.borrow_mut().another_window(&main.studio.borrow(), (main.now_ms)())?;
        if let Some(asked) = self.open.borrow_mut().iter_mut().find(|asked| asked.kind == kind) {
            asked.studio = Some(studio.clone());
        }
        Ok(Platform {
            studio,
            screen: Rc::default(),
            screenset: crate::studio::MIXER_ALONE.into(),
            presents: false,
            keeps_time: false,
            control: None,
            home: None,
            ..main.clone()
        })
    }
}

/// How far a window has followed the selection.
#[derive(Default)]
pub struct Followed {
    /// Changes of its own it has told ([`Studio::picks`]).
    told: Cell<u64>,
    /// The others' it has taken.
    taken: Cell<u64>,
}

/// What a window has to do with the panels' own windows.
pub enum Own {
    /// It opens them.
    Main(Rc<OwnPanels>, Followed),
    /// It is one.
    Panel {
        kind: String,
        all: Rc<OwnPanels>,
        followed: Followed,
        /// Where it stands now, asked of the system.
        place: Box<dyn Fn() -> Option<WindowPlace>>,
        placed_ms: Cell<f64>,
    },
}

/// A [`Screen`]'s part in it; none in a window that has none.
pub type Slot = Rc<RefCell<Option<Rc<Own>>>>;

impl Own {
    #[must_use]
    pub fn main(all: Rc<OwnPanels>) -> Rc<Own> {
        Rc::new(Own::Main(all, Followed::default()))
    }

    #[must_use]
    pub fn panel(all: Rc<OwnPanels>, kind: &str, place: Box<dyn Fn() -> Option<WindowPlace>>) -> Rc<Own> {
        Rc::new(Own::Panel {
            kind: kind.to_owned(),
            all,
            followed: Followed::default(),
            place,
            placed_ms: Cell::new(f64::NEG_INFINITY),
        })
    }

    const fn shared(&self) -> (&Rc<OwnPanels>, &Followed) {
        match self {
            Own::Main(all, followed) | Own::Panel { all, followed, .. } => (all, followed),
        }
    }
}

fn own(screen: &Screen) -> Option<Rc<Own>> {
    screen.own_windows.borrow().clone()
}

/// What the panel's own window holds: that panel, alone.
pub(crate) fn alone(screen: &Screen) -> Option<Dockspace> {
    let own = own(screen)?;
    let Own::Panel { kind, .. } = &*own else { return None };
    let mut space = Dockspace::empty();
    space.open(kind.as_str(), dock_model::dockspace::Place::Center).ok()?;
    space.center = space.center.map(dock_model::dockspace::Node::bare);
    Some(space)
}

/// Whether a panel of `kind` is in front in `space`: what its key hides.
fn is_docked(space: &Dockspace, kind: &str) -> bool {
    space.of_kind(kind).any(|panel| {
        let in_front = space
            .locate(panel.id)
            .and_then(|(_, stack)| space.stack(stack))
            .is_some_and(|stack| stack.active_tab() == Some(panel.id));
        in_front && space.on_screen(panel.id)
    })
}

/// `kind`'s key, where it has a window of its own to go to; false when
/// it's the dock's alone. `dock` shows or hides it in the main window.
pub(crate) fn press(screen: &Screen, kind: &str, dock: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let Some(own) = own(screen) else { return dock() };
    let all = match &*own {
        Own::Panel { all, .. } => {
            all.pressed.borrow_mut().push(kind.to_owned());
            return Ok(());
        }
        Own::Main(all, _) => all,
    };
    let (Some(set), Some(space)) = (screen.screenset(), screen.dockspace()) else {
        return dock();
    };
    if !PANELS.iter().any(|(each, _)| *each == kind) {
        return dock();
    }
    let has_own = all.kept.borrow().is_open(&set, kind);
    match next(is_docked(&space, kind), has_own, true) {
        Next::Dock => dock(),
        Next::Close => {
            all.close_window(screen, kind);
            all.keep(|kept| kept.set_open(&set, kind, false));
            Ok(())
        }
        Next::OwnWindow => {
            dock()?;
            // Hiding it may have shown another screenset (the mixer was all
            // there was): it's beside that one.
            let set = screen.screenset().unwrap_or(set);
            all.beside(screen, Some(set.clone()));
            all.keep(|kept| kept.set_open(&set, kind, true));
            all.open_window(&set, kind);
            Ok(())
        }
    }
}

/// Whether the editor is in a window of its own: then `items` are shown there.
pub(crate) fn edit_there(screen: &Screen, items: &[item::ItemId], folder: Option<track::TrackId>) -> bool {
    let Some(own) = own(screen) else { return false };
    let Own::Main(all, _) = &*own else { return false };
    let is_there = all.open.borrow().iter().any(|asked| asked.kind == EDITOR);
    if is_there {
        *all.edited.borrow_mut() = Some((items.to_vec(), folder));
    }
    is_there
}

/// Every frame of a window that has a part in it.
pub(crate) fn follow(screen: &Screen, now_ms: f64) {
    let Some(own) = own(screen) else { return };
    match &*own {
        Own::Main(all, _) => {
            all.see_shut(screen);
            all.beside(screen, screen.screenset());
            let pressed = std::mem::take(&mut *all.pressed.borrow_mut());
            for kind in pressed {
                if let Err(why) = screen.toggle_panel(&kind) {
                    tracing::debug!(%why, kind, "a panel's key in its own window");
                }
            }
        }
        Own::Panel {
            kind,
            all,
            place,
            placed_ms,
            ..
        } => {
            if now_ms - placed_ms.get() >= PLACE_EVERY_MS {
                placed_ms.set(now_ms);
                if let Some(place) = place() {
                    all.moved(kind, place);
                }
            }
            if kind == EDITOR
                && let Some((items, folder)) = all.edited.borrow_mut().take()
            {
                screen.open_in_editor(items, folder);
            }
        }
    }
    let (all, followed) = own.shared();
    if share(&all.selected, followed, &mut screen.platform.studio.borrow_mut()) {
        screen.redraw();
    }
}

/// What's selected in one window is in all: `studio`'s told when a hand
/// changed it there, else the others' taken. True when it took theirs.
fn share(selected: &RefCell<(u64, timeline::Presence)>, followed: &Followed, studio: &mut Studio) -> bool {
    let mut selected = selected.borrow_mut();
    if followed.told.replace(studio.picks()) != studio.picks() {
        *selected = (selected.0 + 1, studio.timeline().presence.clone());
        followed.taken.set(selected.0);
        return false;
    }
    // A window just made has none of the song yet: what it took now it would
    // lose again, and never ask for.
    if followed.taken.get() == selected.0 || studio.awaits_song_of(&selected.1) {
        return false;
    }
    followed.taken.set(selected.0);
    studio.take_selection(selected.1.clone())
}
