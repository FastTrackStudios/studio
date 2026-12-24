//! The setlists changed on their pages in a browser: written to the store
//! in memory at once, and to Drive soon after.

use dioxus::prelude::*;
use launcher_model::Launcher;
use launcher_model::editing::Shelf;
use launcher_view::editing::{Change, Editing};
use setlist::{SetlistId, SetlistStore as _};

use crate::library::{self, Library, Saved};
use drive_access::DriveError;

/// What to say of a save that didn't go through as asked; none when it did.
pub fn wrong(saved: Result<Saved, DriveError>) -> Option<String> {
    match saved {
        Ok(saved) if saved.conflicts.is_empty() => None,
        Ok(_) => Some("Changed elsewhere first: read again from Drive. Make the edit again.".to_owned()),
        Err(why) => Some(format!("Not saved to Drive: {why}")),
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
    let act = use_callback(move |change: Change| {
        for action in change.actions {
            if let Err(why) = library.store.execute(action) {
                told(Some(why.to_string()));
                return;
            }
        }
        told(None);
        let after = told.clone();
        library::save_soon(&library, move |saved| {
            if let Some(why) = wrong(saved) {
                after(Some(why));
            }
        });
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
            here.store.execute(action).unwrap();
        }
        let saved = pollster::block_on(library::save(&here));
        assert_eq!(wrong(saved), None);

        let there = opened(&drive);
        let read = there.store.setlists();
        assert_eq!(read.get(&set), here.store.setlists().get(&set), "as it was made");
        let order = |all: &setlist::Setlists| -> Vec<_> { all.get(&set).unwrap().entries.iter().map(|entry| entry.id).collect() };
        assert_eq!(order(&read), order(&meant.setlists), "in the order it was put in");
    }

    #[test]
    fn a_set_changed_on_two_devices_says_so_and_keeps_the_first() {
        let drive = AnyDrive::Fake(fixture::drive(20_000).unwrap());
        let (here, there) = (opened(&drive), opened(&drive));
        let first = here.store.setlists().setlists().next().unwrap().clone();
        let set = first.id.clone();
        let named = |name: &str| launcher_model::editing::rename(&first, name).unwrap();
        here.store.execute(named("First")).unwrap();
        there.store.execute(named("Second")).unwrap();
        assert_eq!(wrong(pollster::block_on(library::save(&here))), None);
        assert!(
            wrong(pollster::block_on(library::save(&there)))
                .unwrap()
                .starts_with("Changed elsewhere first")
        );
        for library in [&here, &there, &opened(&drive)] {
            assert_eq!(library.store.setlists().get(&set).unwrap().name, "First");
        }
    }
}
