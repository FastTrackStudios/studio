//! The setlists in Keyflow: Studio's own pages (`launcher-view`), the ones
//! every app shows. A song pressed there opens its Session project here, on
//! its chart, and the set's next and previous song go from one project to
//! the next. What a set holds and how it's changed is `launcher-model`'s;
//! reading and keeping it is the app's ([`Setlists`], in its supply).

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::editing::{self, Open, Playing, Shelf};
use launcher_model::navigation::{App, Opened, Place, Where};
use launcher_model::{Does, Launcher, RunningOrder};
use launcher_view::editing::{Change, Editing};
use launcher_view::{I, Icon, LauncherPage};
use setlist::SetlistId;

use crate::actions::{Action, SpaceId};
use crate::parts::ACCENT_TEXT;
use crate::state::{Entry, Keyflow};
use crate::tabs::TabId;

/// The project a song of a set opens, as an entry to open (read then, or
/// already). Refused: why.
pub type Finds = dyn Fn(&Open) -> Result<Entry, String>;

/// Finds a song's project (the app's).
#[derive(Clone)]
pub struct Projects(pub Rc<Finds>);

impl PartialEq for Projects {
    fn eq(&self, other: &Projects) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The set's song open here, and the project it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Up {
    pub playing: Playing,
    /// Where its entry is from.
    pub from: String,
}

/// The setlists as the app has them: it reads and keeps them, the pages
/// show them.
#[derive(Clone, PartialEq)]
pub struct Setlists {
    /// What the setlists' page lists.
    pub home: Signal<Launcher>,
    pub shelf: Signal<Shelf>,
    /// Where in them the window is.
    pub at: Signal<Where>,
    /// The running order of the set shown.
    pub order: Signal<Option<RunningOrder>>,
    /// The song open here from a set.
    pub up: Signal<Option<Up>>,
    /// A tab to close once the set's next song is up in its place.
    pub leaving: Signal<Option<(TabId, String)>>,
    /// Changes the setlists, and keeps them; none: they're only looked at.
    pub act: Option<Callback<Change>>,
    /// Reads this set's running order into `order`.
    pub show: Callback<SetlistId>,
    pub projects: Projects,
    /// Reads a project it found, when the library's own reader doesn't.
    pub read: Option<crate::supply::Reader>,
}

/// Where Keyflow's setlists start: all of them.
#[must_use]
pub fn start() -> Where {
    Where {
        app: App::Keyflow,
        ..Where::at(Place::Setlists)
    }
}

/// Where the open song is in its set: its place among the songs, how many
/// there are, and the set's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InSet {
    pub setlist: SetlistId,
    pub name: String,
    pub place: usize,
    pub songs: usize,
    pub before: bool,
    pub after: bool,
}

/// `playing` in `shelf`; none when it was taken out since.
#[must_use]
pub fn in_set(shelf: &Shelf, playing: &Playing) -> Option<InSet> {
    let set = shelf.setlists.get(&playing.setlist)?;
    let songs: Vec<_> = set.entries.iter().filter(|entry| entry.song().is_some()).collect();
    let at = songs.iter().position(|entry| entry.id == playing.entry)?;
    Some(InSet {
        setlist: set.id.clone(),
        name: set.name.clone(),
        place: at + 1,
        songs: songs.len(),
        before: editing::step(shelf, playing, -1).is_some(),
        after: editing::step(shelf, playing, 1).is_some(),
    })
}

impl Keyflow {
    /// The setlists, where the app has any.
    #[must_use]
    pub fn setlists(&self) -> Option<Setlists> {
        self.supply.peek().as_ref().and_then(|supply| supply.sets.clone())
    }

    /// Where the chart shown is in the set it was opened from; none when
    /// another chart is shown.
    #[must_use]
    pub fn in_set(&self) -> Option<InSet> {
        let sets = self.supply.read().as_ref().and_then(|supply| supply.sets.clone())?;
        let up = sets.up.read();
        let up = up.as_ref().filter(|up| up.from == self.chart.read().from)?;
        in_set(&sets.shelf.read(), &up.playing)
    }

    /// The set's song `by` places on opened; what it couldn't do, said.
    pub(crate) fn step_song(self, by: isize) -> Option<String> {
        let Some((sets, up)) = self.setlists().and_then(|sets| Some((sets.clone(), sets.up.peek().clone()?))) else {
            return Some("No setlist is open".to_owned());
        };
        let next = editing::step(&sets.shelf.peek(), &up.playing, by);
        match next {
            Some(open) => self.open_project(&sets, &open).err(),
            None if by > 0 => Some("That's the last song".to_owned()),
            None => Some("That's the first song".to_owned()),
        }
    }

    /// A set's song opened: its project, on its chart. The set's song shown
    /// before it gives up its tab.
    ///
    /// # Errors
    ///
    /// It has no project, or it can't be found, in words.
    pub fn open_project(self, sets: &Setlists, open: &Open) -> Result<(), String> {
        let entry = (sets.projects.0)(open)?;
        let shown = self.shown_tab();
        let left = sets
            .up
            .peek()
            .as_ref()
            .filter(|up| up.from != entry.from && up.from == self.chart.peek().from)
            .and(shown)
            .map(|tab| (tab, entry.from.clone()));
        let (mut leaving, mut up) = (sets.leaving, sets.up);
        leaving.set(left);
        up.set(open.playing.clone().map(|playing| Up {
            playing,
            from: entry.from.clone(),
        }));
        self.open(&entry);
        Ok(())
    }
}

/// The song a set went on from closed once the next is up: read first, it
/// comes later than it was asked for.
pub(crate) fn use_leaving(keyflow: Keyflow) {
    use_effect(move || {
        let from = keyflow.chart.read().from.clone();
        let Some(sets) = keyflow.setlists() else { return };
        let up = sets.leaving.peek().as_ref().filter(|(_, next)| *next == from).map(|(tab, _)| *tab);
        if let Some(tab) = up {
            let mut leaving = sets.leaving;
            leaving.set(None);
            keyflow.close_tab(tab);
        }
    });
}

/// The setlists' pages, the window's whole centre.
#[component]
pub fn SetlistsPage() -> Element {
    let keyflow: Keyflow = use_context();
    let Some(sets) = keyflow.setlists() else { return rsx! {} };
    rsx! { Pages { sets } }
}

#[component]
fn Pages(sets: Setlists) -> Element {
    let keyflow: Keyflow = use_context();
    let (session, song) = (use_signal(|| None), use_signal(|| None));
    let width = use_memo(move || keyflow.viewport.read().map_or(1280.0, |(width, _)| width));
    let mut said = keyflow.said;
    use_hook(|| {
        if let Some(act) = sets.act {
            provide_context(Editing {
                shelf: sets.shelf.into(),
                act,
            });
        }
    });
    let does = {
        let sets = sets.clone();
        move |does: Does| match does {
            Does::Go(next) => go(&sets, next),
            Does::OpenSong { setlist, entry } => {
                let open = editing::open_entry(&sets.shelf.peek(), &Playing { setlist, entry });
                let opened = match open {
                    Some(open) => keyflow.open_project(&sets, &open),
                    None => Err("That song isn't in the library".to_owned()),
                };
                said.set(opened.err());
            }
            // Session's: its recent projects, its own playing of a set.
            _ => {}
        }
    };
    rsx! {
        div { "data-setlists": "", style: "position:absolute; inset:0; display:flex;",
            // A letter typed in a set's fields is its own, never a note.
            onkeydown: move |event| {
                let held = event.modifiers();
                if !(held.ctrl() || held.meta() || held.alt()) {
                    event.stop_propagation();
                }
            },
            LauncherPage {
                home: sets.home,
                at: sets.at,
                order: sets.order,
                session,
                song,
                width,
                page: rsx! {},
                on_does: does,
                foot: false,
                places: false,
            }
        }
    }
}

/// The setlists' pages gone to `next`, its set read.
pub fn go(sets: &Setlists, next: Where) {
    let shown = |at: &Where| match at.top() {
        Some(Opened::Setlist(id)) => Some(id.clone()),
        _ => None,
    };
    let next = next.within(App::Keyflow);
    let (was, now) = (shown(&sets.at.peek()), shown(&next));
    let (mut at, mut order) = (sets.at, sets.order);
    if was != now {
        order.set(None);
    }
    at.set(next);
    if let Some(id) = now.filter(|id| was.as_ref() != Some(id)) {
        sets.show.call(id);
    }
}

/// Which song of its set the chart is, and the way to the next and the one
/// before; pressed between them, the set. `touch`: a finger's size.
#[component]
pub fn SetStrip(#[props(default)] touch: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let Some(here) = keyflow.in_set() else { return rsx! {} };
    let (side, ink) = if touch { (44.0, "var(--as-text)") } else { (24.0, ACCENT_TEXT) };
    let setlist = here.setlist.clone();
    let to_the_set = move |_| {
        if let Some(sets) = keyflow.setlists() {
            go(&sets, start().push(Opened::Setlist(setlist.clone())));
            keyflow.run(Action::Space(SpaceId::Setlists));
        }
    };
    let step = |action: Action, icon: I, on: bool| {
        let (mark, opacity) = (action.id(), if on { 1.0 } else { 0.3 });
        rsx! {
            div {
                "data-set-step": "{mark}",
                role: "button",
                title: action.tip(&action.label()),
                "aria-label": action.label(),
                "aria-disabled": if on { "false" } else { "true" },
                style: "flex:none; width:{side}px; height:{side}px; display:flex; align-items:center; justify-content:center; color:{ink}; opacity:{opacity}; cursor:pointer; touch-action:manipulation;",
                onclick: move |event| {
                    event.stop_propagation();
                    if on {
                        keyflow.run(action);
                    }
                },
                Icon { name: icon, size: if touch { 20 } else { 14 } }
            }
        }
    };
    let name_size = if touch { 14 } else { 12 };
    rsx! {
        div { "data-set-strip": "{here.place}/{here.songs}", style: "flex:none; display:flex; align-items:center; min-width:0; max-width:100%;",
            {step(Action::PreviousSong, I::ChevLeft, here.before)}
            div {
                "data-set-name": "{here.setlist.0}",
                role: "button",
                style: "flex:1 1 auto; min-width:0; display:flex; align-items:center; justify-content:center; gap:6px; height:{side}px; font-size:{name_size}px; white-space:nowrap; cursor:pointer;",
                onclick: to_the_set,
                span { style: "min-width:0; overflow:hidden; text-overflow:ellipsis; font-weight:600;", "{here.name}" }
                span { style: "opacity:0.65; font-variant-numeric:tabular-nums;", "{here.place} / {here.songs}" }
            }
            {step(Action::NextSong, I::ChevRight, here.after)}
        }
    }
}
