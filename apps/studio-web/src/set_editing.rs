//! The setlists changed on their pages in a browser: written to the store
//! in memory at once, and to Drive soon after.

use dioxus::prelude::*;
use launcher_model::Launcher;
use launcher_model::editing::Shelf;
use launcher_view::editing::{Change, Editing};
use setlist::{SetlistId, SetlistStore as _};

use crate::library::{self, Library, Saved};
use drive_access::DriveError;

/// How what [`wrong`] says of a save that failed begins.
const NOT_SAVED: &str = "Not saved to Drive";
const NO_CONNECTION: &str = "No connection";
const SIGNED_OUT: &str = "Your sign-in ran out";

/// Whether `said` is of a save that failed: untrue once one gets through.
pub fn says_unsaved(said: &str) -> bool {
    [NOT_SAVED, NO_CONNECTION, SIGNED_OUT].iter().any(|start| said.starts_with(start))
}

/// What to say of a save that didn't go through as asked; none when it did.
/// `kept`: what waits is on this device ([`Library::is_kept`]).
pub fn wrong(saved: Result<Saved, DriveError>, kept: bool) -> Option<String> {
    match saved {
        Ok(saved) if saved.lost > 0 => Some("Changed elsewhere first, and part of what you changed is no longer in the set.".to_owned()),
        Ok(saved) if !saved.copies.is_empty() => {
            let copies: Vec<&str> = saved.copies.iter().map(|copy| copy.as_str()).collect();
            Some(format!(
                "Changed elsewhere in the same place: yours is saved, and theirs is kept as {}.",
                copies.join(", ")
            ))
        }
        Ok(saved) if saved.conflicts.is_empty() => None,
        Ok(_) => Some("Changed elsewhere first: read again from Drive. Make the edit again.".to_owned()),
        Err(DriveError::Unreachable { .. }) if kept => Some(format!("{NO_CONNECTION}: what you changed is saved once it is back.")),
        Err(DriveError::Unreachable { .. }) => Some(format!(
            "{NO_CONNECTION}: leave this page open until it is back, or what you changed is lost."
        )),
        Err(DriveError::SignedOut) if kept => Some(format!("{SIGNED_OUT}: sign in again and what you changed is saved.")),
        Err(DriveError::SignedOut) => Some(format!(
            "{SIGNED_OUT}: leave this page open and sign in again in another tab, and what you changed is saved."
        )),
        Err(why) => Some(format!("{NOT_SAVED}: {why}")),
    }
}

/// The songs and setlists `store` has.
pub fn shelf(store: &studio_web_assembly::Store) -> Shelf {
    Shelf {
        setlists: store.setlists(),
        library: store.library(),
    }
}

/// The pages under this one can change the setlists, where `writes`.
/// `listed`: what's shown of them, set anew whenever they change. `told`:
/// they changed, or why they didn't. `made`: show this set, just made.
pub fn use_editing(
    library: &Library,
    writes: bool,
    listed: Signal<Launcher>,
    told: impl Fn(Option<String>) + Clone + 'static,
    mut made: impl FnMut(SetlistId) + 'static,
) {
    let now = use_memo({
        let store = library.store.clone();
        move || {
            let _changed = listed.read();
            shelf(&store)
        }
    });
    let library = library.clone();
    // Shown again too: another device's change may be under this one now.
    let save = {
        let (library, told) = (library.clone(), told.clone());
        move || {
            let (kept, after) = (library.clone(), told.clone());
            library::save_soon(&library, move |saved| after(wrong(saved, kept.is_kept())));
        }
    };
    // What a page closed too soon left.
    use_hook(|| {
        if writes && library.waits() {
            save();
        }
    });
    let act = use_callback(move |change: Change| {
        for action in change.actions {
            if let Err(why) = library.change(action) {
                told(Some(why.to_string()));
                return;
            }
        }
        told(None);
        save();
        if let Some(set) = change.then {
            made(set);
        }
    });
    if writes {
        use_context_provider(|| Editing { shelf: now.into(), act });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixture, library::Progress};
    use launcher_model::editing::{NewSet, add_song, make, move_by};
    use setlist::SetlistAction;
    use std::rc::Rc;
    use studio_web_assembly::AnyDrive;

    fn opened(drive: &AnyDrive) -> Library {
        let quiet: Progress = Rc::new(|_| {});
        pollster::block_on(library::open(drive.clone(), fixture::org(), quiet)).unwrap()
    }

    #[test]
    fn a_set_made_in_a_browser_is_on_drive_for_the_next_device() {
        let drive = AnyDrive::Fake(fixture::drive(20_000).unwrap());
        let here = opened(&drive);
        let mut now = shelf(&here.store);
        let new = NewSet {
            name: "Tuesday".into(),
            ..NewSet::default()
        };
        let (set, mut actions) = make(&now.setlists, &new).unwrap();
        now = now.after(&actions).unwrap();
        let songs: Vec<_> = now.library.songs().take(2).map(|placed| placed.song.clone()).collect();
        for song in &songs {
            let add = add_song(now.setlists.get(&set).unwrap(), song);
            now = now.after(std::slice::from_ref(&add)).unwrap();
            actions.push(add);
        }
        let last = now.setlists.get(&set).unwrap().entries.last().unwrap().id;
        actions.extend(move_by(now.setlists.get(&set).unwrap(), last, -1));
        let meant = now.after(&actions[actions.len() - 1..]).unwrap();
        assert_ne!(meant, now, "the last went up one");
        for action in actions {
            here.change(action).unwrap();
        }
        let saved = pollster::block_on(library::save(&here));
        assert_eq!(wrong(saved, false), None);

        let there = opened(&drive);
        let read = there.store.setlists();
        assert_eq!(read.get(&set), here.store.setlists().get(&set), "as it was made");
        let order = |all: &setlist::Setlists| -> Vec<_> { all.get(&set).unwrap().entries.iter().map(|entry| entry.id).collect() };
        assert_eq!(order(&read), order(&meant.setlists), "in the order it was put in");
    }

    #[test]
    fn a_set_changed_on_two_devices_has_what_both_did() {
        let drive = AnyDrive::Fake(fixture::drive(20_000).unwrap());
        let (here, there) = (opened(&drive), opened(&drive));
        let first = here.store.setlists().setlists().next().unwrap().clone();
        let set = first.id.clone();
        let named = |name: &str| launcher_model::editing::rename(&first, name).unwrap();
        let entries = first.entries.len();
        let last = first.entries.last().unwrap().id;
        here.change(named("First")).unwrap();
        there
            .change(SetlistAction::RemoveEntry {
                setlist: set.clone(),
                entry: last,
            })
            .unwrap();
        assert_eq!(wrong(pollster::block_on(library::save(&here)), false), None);
        assert_eq!(wrong(pollster::block_on(library::save(&there)), false), None);
        for library in [&there, &opened(&drive)] {
            let sets = library.store.setlists();
            let now = sets.get(&set).unwrap();
            assert_eq!((now.name.as_str(), now.entries.len()), ("First", entries - 1));
        }
    }

    #[test]
    fn with_no_network_it_says_whether_the_page_may_be_closed() {
        let unreached = || {
            Err(DriveError::Unreachable {
                why: "no network".to_owned(),
            })
        };
        assert!(wrong(unreached(), true).unwrap().contains("saved once it is back"));
        assert!(wrong(unreached(), false).unwrap().contains("leave this page open"));
    }
}
