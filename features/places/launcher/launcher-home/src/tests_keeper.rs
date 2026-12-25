//! Changes kept off the window's thread, on a store in memory.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use launcher_model::RunningOrder;
use launcher_model::editing::{self, NewSet};
use setlist::{EntryId, Setlist, SetlistAction, SetlistId, SetlistStore as _, SetlistStoreRef};
use setlist_fake::MemoryStore;
use song::{LibraryAction, Song};

use crate::files::Disk;
use crate::keeper::{Keeper, Kept, On};

/// Three songs and an empty set, Sunday.
fn store() -> SetlistStoreRef {
    let store = MemoryStore::new();
    for title in ["One", "Two", "Three"] {
        let song = Song::titled(title);
        store.change_library(LibraryAction::PutSong { song, folder: None }).expect("a song");
    }
    let (_, actions) = editing::make(&store.setlists(), &named("Sunday")).expect("a name");
    actions.into_iter().for_each(|action| store.execute(action).expect("made"));
    Arc::new(store)
}

fn named(name: &str) -> NewSet {
    NewSet {
        name: name.into(),
        ..NewSet::default()
    }
}

fn sunday(store: &SetlistStoreRef) -> Setlist {
    store.setlists().get(&SetlistId("sunday".into())).expect("the set").clone()
}

fn add(store: &SetlistStoreRef, title: &str) -> SetlistAction {
    let library = store.library();
    editing::add_song(&sunday(store), &library.by_title(title).expect("a song").song)
}

fn on(store: &SetlistStoreRef) -> On {
    On {
        store: store.clone(),
        showing: Some(SetlistId("sunday".into())),
        lights: false,
    }
}

/// Everything asked, back.
fn done(keeper: &Keeper) -> Vec<Kept> {
    let started = Instant::now();
    let mut kept = Vec::new();
    while keeper.busy() {
        assert!(started.elapsed() < Duration::from_secs(20), "it comes back");
        kept.extend(keeper.arrived());
        std::thread::yield_now();
    }
    kept
}

#[test]
fn changes_are_kept_in_order_and_the_set_comes_back_as_it_is_after_each() {
    let store = store();
    let keeper = Keeper::start(Arc::new(Disk), None);
    for title in ["One", "Two"] {
        keeper.keep(on(&store), vec![add(&store, title)], None);
    }
    let kept = done(&keeper);
    let songs: Vec<usize> = kept
        .iter()
        .map(|kept| kept.order.as_ref().map_or(0, |order| order.songs().len()))
        .collect();
    assert_eq!(songs, [1, 2]);
    assert!(kept.iter().all(|kept| kept.wrote && kept.refused.is_none()));
    assert_eq!(kept[1].shelf.setlists, store.setlists());
}

#[test]
fn a_new_set_comes_back_as_the_one_to_show_and_a_refused_one_doesnt() {
    let store = store();
    let keeper = Keeper::start(Arc::new(Disk), None);
    let (id, actions) = editing::make(&store.setlists(), &named("Friday")).expect("a name");
    // Twice: the second finds the id taken.
    for _ in 0..2 {
        keeper.keep(on(&store), actions.clone(), Some(id.clone()));
    }
    let kept = done(&keeper);
    assert_eq!(
        (kept[0].then.as_ref(), kept[0].order.as_ref().map(|order| &order.id)),
        (Some(&id), Some(&id))
    );
    assert_eq!((kept[1].then.as_ref(), kept[1].wrote), (None, false));
    assert!(kept[1].refused.as_deref().is_some_and(|why| why.contains("friday")));
}

#[test]
fn what_was_read_goes_with_its_song_and_one_changed_is_read_again() {
    let store = store();
    for title in ["One", "Two", "Three"] {
        store.execute(add(&store, title)).expect("added");
    }
    let order = || -> RunningOrder { crate::running_order(&Disk, &*store, &SetlistId("sunday".into()), None, false).expect("reads") };
    let was = order();
    let reads: HashMap<usize, &str> = [(0, "one"), (1, "two"), (2, "three")].into();
    let moved = editing::move_before(&sunday(&store), EntryId(1), None).expect("moves");
    let keyed = editing::in_key(&sunday(&store), &store.library(), EntryId(2), Some("D"), None).expect("a key");
    for action in [moved, keyed] {
        store.execute(action).expect("changed");
    }
    let (kept, song) = crate::carried(&was, &order(), reads, 0);
    assert_eq!(
        (kept, song),
        ([(2, "one"), (1, "three")].into(), 2),
        "the song shown is still shown"
    );
    let out = SetlistAction::RemoveEntry {
        setlist: was.id.clone(),
        entry: EntryId(1),
    };
    store.execute(out).expect("out");
    assert_eq!(
        crate::carried(&was, &order(), HashMap::<usize, ()>::new(), 0).1,
        0,
        "gone: the first"
    );
}

#[test]
fn a_set_amended_at_once_is_as_it_will_be_read() {
    let store = store();
    for title in ["One", "Two", "Three"] {
        store.execute(add(&store, title)).expect("added");
    }
    let read = || crate::running_order(&Disk, &*store, &SetlistId("sunday".into()), None, false).expect("reads");
    let was = read();
    let actions = [
        editing::move_before(&sunday(&store), EntryId(3), Some(EntryId(1))).expect("moves"),
        editing::in_key(&sunday(&store), &store.library(), EntryId(2), Some("Eb"), None).expect("a key"),
    ];
    let shelf = editing::Shelf {
        setlists: store.setlists(),
        library: store.library(),
    };
    let amended = editing::amended(&was, &shelf.after(&actions).expect("taken")).expect("the set");
    actions.into_iter().for_each(|action| store.execute(action).expect("changed"));
    assert_eq!(amended.rows, read().rows);
}
