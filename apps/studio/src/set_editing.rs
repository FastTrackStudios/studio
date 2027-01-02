//! The setlists changed on Home (and in Ignition's and Signal's
//! Overview): what the pages show changes at once, the files on a thread
//! of their own ([`launcher_home::keeper`]), and what comes back is shown.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use launcher_home::SongRead;
use launcher_home::keeper::{Keeper, On};
use launcher_home::loader::SongLoader;
use launcher_model::editing::{self, Shelf};
use launcher_model::navigation::{App, Opened, Where};
use launcher_model::{RunningOrder, SongSheet};
use launcher_view::editing::{Change, Editing};
use setlist::EntryId;

use crate::screen::Screen;

/// What Home shows of the set open.
#[derive(Clone, Copy, PartialEq)]
pub struct Shown {
    pub order: Signal<Option<RunningOrder>>,
    pub at: Signal<Where>,
    /// What's read of its songs, by their places.
    pub reads: Signal<HashMap<usize, SongRead>>,
    pub chart: Signal<Option<SongRead>>,
    pub song: Signal<Option<SongSheet>>,
}

impl Shown {
    /// The set as it is now: what was read of each song goes with it, and
    /// the song showing stays the one showing. `changed` are read again.
    fn becomes(mut self, mut now: RunningOrder, changed: &[EntryId]) {
        let Some(was) = self.order.peek().clone() else { return };
        let song = self.at.peek().song;
        let read = self.reads.peek().clone();
        let read = read
            .into_iter()
            .filter(|(_, read)| read.entry.is_none_or(|entry| !changed.contains(&entry)))
            .collect();
        let (reads, at) = launcher_home::carried(&was, &now, read, song);
        for read in reads.values() {
            if let Some(row) = now.rows.iter_mut().find(|row| Some(row.entry) == read.entry) {
                launcher_home::fill_from(row, read);
            }
        }
        // The chart up is that song's still, or is read when it's next shown.
        if self
            .chart
            .peek()
            .as_ref()
            .is_some_and(|chart| reads.get(&at).is_none_or(|read| read.entry != chart.entry))
        {
            self.chart.set(None);
            self.song.set(None);
        }
        self.reads.set(reads);
        self.order.set(Some(now));
        if at != song {
            let here = self.at.peek().clone();
            self.at.set(Where { song: at, ..here });
        }
    }
}

/// The setlists as they can be changed here.
#[derive(Clone)]
pub struct Keeping {
    keeper: Rc<Keeper>,
    screen: Screen,
    shelf: Signal<Shelf>,
    shown: Shown,
    read: Rc<Cell<bool>>,
    wrote: Rc<Cell<bool>>,
}

/// The pages given a way to change the setlists, where the app has a
/// store of them.
pub fn use_keeping(screen: &Screen, shown: Shown) -> Keeping {
    let shelf = use_signal(Shelf::default);
    let keeping = use_hook(|| {
        let folder = screen.platform.home.as_ref().map(|places| places.setlists.clone());
        Keeping {
            keeper: Rc::new(Keeper::start(Arc::new(launcher_home::files::Disk), folder)),
            screen: screen.clone(),
            shelf,
            shown,
            read: Rc::default(),
            wrote: Rc::default(),
        }
    });
    let act = use_callback({
        let keeping = keeping.clone();
        move |change: Change| keeping.act(change)
    });
    use_hook(|| {
        if keeping.on().is_some() {
            provide_context(Editing { shelf: shelf.into(), act });
            // Read at once, on their thread: a window that opens on no page of
            // its own (Ignition over a song, or with nothing open) goes nowhere
            // before a set is looked at from its sheet.
            keeping.read();
        }
    });
    keeping
}

impl Keeping {
    fn on(&self) -> Option<On> {
        let store = self.screen.platform.hub.as_ref()?.borrow().engine().setlist_store()?;
        Some(On {
            store,
            showing: self.shown.order.peek().as_ref().map(|order| order.id.clone()),
            lights: self.shown.at.peek().app == App::Ignition,
        })
    }

    fn refuse(&self, why: String) {
        let mut refused = self.screen.refused;
        refused.set(Some(why));
    }

    /// `change` shown now and kept soon.
    fn act(&self, change: Change) {
        let Some(on) = self.on() else { return };
        let after = self.shelf.peek().after(&change.actions);
        match after {
            Ok(after) => {
                let amended = self.shown.order.peek().as_ref().and_then(|order| editing::amended(order, &after));
                let changed: Vec<EntryId> = change.actions.iter().filter_map(editing::replays).collect();
                if let Some(amended) = amended {
                    self.shown.becomes(amended, &changed);
                }
                let mut shelf = self.shelf;
                shelf.set(after);
                self.keeper.keep(on, change.actions, change.then);
            }
            Err(why) => self.refuse(why),
        }
    }

    /// Whether the setlists haven't been read at all yet.
    pub fn unread(&self) -> bool {
        !self.read.get()
    }

    /// The setlists read again, on their thread.
    pub fn read(&self) {
        if let Some(on) = self.on() {
            self.read.set(true);
            self.keeper.keep(on, Vec::new(), None);
        }
    }

    /// Whether something asked isn't back.
    pub fn busy(&self) -> bool {
        self.keeper.busy()
    }

    /// `was` with the setlists as they are now, what the files say left.
    pub fn relisted(&self, was: launcher_model::Launcher) -> launcher_model::Launcher {
        let person = self.screen.platform.home.as_ref().and_then(|places| places.person.clone());
        launcher_model::editing::relisted(was, &self.shelf.peek(), person.as_deref())
    }

    /// Whether something was written since last asked.
    pub fn wrote(&self) -> bool {
        self.wrote.take()
    }

    /// What's kept by now taken in; where to go when a set was made.
    pub fn arrived(&self, loader: &SongLoader) -> Option<Where> {
        let kept = self.keeper.arrived();
        let mut next = None;
        // One asked since has more in it: what's shown waits for that.
        let settled = !self.keeper.busy();
        for kept in kept {
            if let Some(why) = kept.refused {
                self.refuse(why);
            }
            if kept.wrote {
                self.wrote.set(true);
                if let Some(hub) = &self.screen.platform.hub {
                    hub.borrow_mut().sets_edited();
                }
            }
            let mut shown = self.shown;
            if let Some(made) = kept.then
                && let Some(order) = kept.order
            {
                loader.open(&order, 0);
                shown.reads.set(HashMap::new());
                shown.order.set(Some(order));
                next = Some(shown.at.peek().push(Opened::Setlist(made)));
            } else if settled && let Some(now) = kept.order {
                // Another set opened meanwhile stays.
                let same = shown
                    .order
                    .peek()
                    .as_ref()
                    .is_some_and(|was| was.id == now.id && was.rows != now.rows);
                if same {
                    shown.becomes(now, &[]);
                }
                if kept.wrote
                    && let Some(order) = shown.order.peek().as_ref()
                {
                    loader.open_but(order, shown.at.peek().song, |n| shown.reads.peek().contains_key(&n));
                }
            }
            if settled && *self.shelf.peek() != kept.shelf {
                let mut shelf = self.shelf;
                shelf.set(kept.shelf);
            }
        }
        next
    }
}
