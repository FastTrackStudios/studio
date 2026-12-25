//! Changing the setlists from their pages, where the app can keep a change:
//! what it gives the pages ([`Editing`]), and which sheet is up
//! ([`Sheets`]). Without [`Editing`] the pages only show.

use dioxus::prelude::*;
use launcher_model::editing::Shelf;
use setlist::{Date, EntryId, EventId, Setlist, SetlistAction, SetlistId};

/// What the app's store has, and where a change goes.
#[derive(Clone, Copy, PartialEq)]
pub struct Editing {
    pub shelf: ReadSignal<Shelf>,
    pub act: Callback<Change>,
}

/// A change to keep: `actions` in order, then `then`'s page shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub actions: Vec<SetlistAction>,
    pub then: Option<SetlistId>,
}

impl Editing {
    /// Keep `action`; nothing for none.
    pub fn act(self, action: impl Into<Option<SetlistAction>>) {
        if let Some(action) = action.into() {
            self.act.call(Change {
                actions: vec![action],
                then: None,
            });
        }
    }

    /// Keep the action `change` makes of the shelf as it is, if any. (The
    /// shelf is let go first: keeping one writes it.)
    pub fn change(self, change: impl FnOnce(&Shelf) -> Option<SetlistAction>) {
        let action = change(&self.shelf.peek());
        self.act(action);
    }

    /// Keep what makes a set, and show it.
    pub fn make(self, make: impl FnOnce(&Shelf) -> Option<(SetlistId, Vec<SetlistAction>)>) {
        let made = make(&self.shelf.peek());
        if let Some((set, actions)) = made {
            self.act.call(Change { actions, then: Some(set) });
        }
    }

    /// Set `id` as it is now.
    #[must_use]
    pub fn set(self, id: &SetlistId) -> Option<Setlist> {
        self.shelf.read().setlists.get(id).cloned()
    }
}

/// The app's way to keep a change, when it has one.
#[must_use]
pub fn use_editing() -> Option<Editing> {
    try_use_context()
}

/// What's up over the pages.
#[derive(Debug, Clone, PartialEq)]
pub enum Sheet {
    /// A new set: for an event's meeting, or a day of its own.
    New {
        event: Option<EventId>,
        date: Option<Date>,
    },
    Details(SetlistId),
    AddSongs(SetlistId),
    /// An entry, and a song's key as its chart says it.
    Entry(SetlistId, EntryId, Option<String>),
    Key(SetlistId, EntryId, Option<String>),
    Arrangement(SetlistId, EntryId),
}

/// The sheet up, shared down the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheets(pub Signal<Option<Sheet>>);

impl Sheets {
    pub fn open(self, sheet: Sheet) {
        let Sheets(mut up) = self;
        up.set(Some(sheet));
    }

    pub fn close(self) {
        let Sheets(mut up) = self;
        up.set(None);
    }
}

/// The sheets over the page; a page drawn on its own has its own.
#[must_use]
pub fn use_sheets() -> Sheets {
    let own = use_signal(|| None);
    try_use_context().unwrap_or(Sheets(own))
}
