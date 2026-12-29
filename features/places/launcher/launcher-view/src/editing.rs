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

/// Nobody is signed in, and signing in is what this does (a page in a
/// browser): where the setlists would be, the pages say so ([`AskSignIn`]).
#[derive(Clone, Copy, PartialEq)]
pub struct SignIn(pub Callback<()>);

#[must_use]
pub fn use_sign_in() -> Option<SignIn> {
    try_use_context()
}

/// The setlists here are on this device and nowhere else.
#[derive(Clone, Copy, PartialEq)]
pub struct OnlyHere {
    /// The device may clear them (a browser that hasn't agreed not to).
    pub for_now: ReadSignal<bool>,
    /// Saves them, and what they play, as a file to take away.
    pub save_copy: Callback<()>,
}

/// Why there are no setlists here, and the way to them.
#[component]
pub fn AskSignIn(
    sign_in: SignIn,
    /// Under some that are here already: a row.
    #[props(default)]
    slim: bool,
    /// What signing in brings, where it isn't setlists.
    #[props(default)]
    brings: Option<&'static str>,
) -> Element {
    // Made and kept here all the same, where it can be.
    let editing = use_editing().is_some();
    let only_here = try_use_context::<OnlyHere>().filter(|_| slim);
    let said = brings.unwrap_or(match only_here {
        Some(only_here) if (only_here.for_now)() => {
            "These are only in this browser, which may clear them. Save a copy, or sign in to keep them."
        }
        _ if editing => "Setlists made here are kept in this browser only. Sign in to have them everywhere.",
        _ => "Sign in to keep your setlists.",
    });
    rsx! {
        div { class: if slim { "ln-empty slim" } else { "ln-empty" }, "data-sign-in": "",
            p { "{said}" }
            if let Some(only_here) = only_here {
                button { class: "ln-signin quiet", "data-home-press": "save-copy", onclick: move |_| only_here.save_copy.call(()), "Save a copy" }
            }
            button { class: "ln-signin", "data-home-press": "sign-in", onclick: move |_| sign_in.0.call(()), "Sign in" }
        }
    }
}

/// A chart of the app's own that isn't a song of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chart {
    /// Which it is, to the app.
    pub key: String,
    pub title: String,
}

/// The app's own charts, offered with the library's songs. Added to a set,
/// one is a song from then on: `add` makes its project from a copy.
#[derive(Clone, Copy, PartialEq)]
pub struct Charts {
    pub listed: ReadSignal<Vec<Chart>>,
    pub add: Callback<(SetlistId, Chart)>,
}

impl Charts {
    /// Those `query` finds, but the ones the library has a song of.
    #[must_use]
    pub fn found(self, library: &song::Library, query: &str) -> Vec<Chart> {
        let plain = |words: &str| words.trim().to_lowercase();
        let songs: Vec<String> = library.songs().map(|placed| plain(&placed.song.title)).collect();
        let query = plain(query);
        let listed = self.listed.read();
        let found = listed.iter().filter(|chart| {
            let title = plain(&chart.title);
            title.contains(&query) && !songs.contains(&title)
        });
        found.cloned().collect()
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
