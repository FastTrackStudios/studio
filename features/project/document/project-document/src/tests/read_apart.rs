//! A copy that reads apart (a window's): `latest` answers at once, with the
//! last read while the reader makes the next; once made, it's the project
//! as a copy reading in place has it, and taken as the copy's own read.

use crate::ProjectDocument;
use mixer::MixerAction;
use project::{Latest, ProjectState};
use sync::{SharedDocument, Version};
use track::{Track, TrackId};

const VERB: TrackId = TrackId(1);

fn song() -> ProjectState {
    ProjectState::from_parts([Track::new(VERB, "Verb"), Track::new(TrackId(2), "Hall")], [])
}

/// `copy`'s latest, asked until it's of now (the reader is a thread: it's
/// given a few seconds, though it takes microseconds).
fn caught_up(copy: &ProjectDocument) -> Latest {
    let from = std::time::Instant::now();
    loop {
        let latest = copy.latest();
        if latest.current || from.elapsed() > std::time::Duration::from_secs(5) {
            return latest;
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_copy_reading_apart_answers_at_once_and_catches_up_to_a_read_in_place() {
    let elsewhere = ProjectDocument::new(1);
    elsewhere.execute_all(&song().building_actions()).expect("written");
    let window = ProjectDocument::new(2);
    window.read_apart(2);
    let everything = elsewhere.updates_since(Version::NOTHING).expect("a version").expect("something");
    window.receive(vec![everything]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current, "the reader read what arrived");
    assert_eq!(latest.project, elsewhere.state(), "the reader's read is the project");

    // A change from elsewhere: the latest is the last read until the
    // reader has read it, then the change.
    elsewhere
        .execute_all(&[MixerAction::SetVolume {
            id: VERB.into(),
            gain: 0.5,
        }
        .into()])
        .expect("a volume");
    let update = elsewhere
        .updates_since(SharedDocument::version(&window))
        .expect("a version")
        .expect("the volume");
    window.receive(vec![update]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current);
    assert_eq!(latest.project.mixer.strip(VERB).gain, 0.5);
    assert_eq!(window.state(), latest.project, "taken as the copy's own read");

    // An edit of its own is read at once (what the rules made of it), and
    // the reader is sent it: the next change from elsewhere reads on it.
    window
        .execute_all(&[MixerAction::SetVolume {
            id: VERB.into(),
            gain: 0.25,
        }
        .into()])
        .expect("a volume");
    assert_eq!(window.latest(), Latest::now(window.state()));
    assert_eq!(window.latest().project.mixer.strip(VERB).gain, 0.25);
    let back = window
        .updates_since(SharedDocument::version(&elsewhere))
        .expect("a version")
        .expect("ours");
    elsewhere.receive(vec![back]).expect("taken in");
    elsewhere
        .execute_all(&[MixerAction::SetMute {
            id: VERB.into(),
            muted: true,
        }
        .into()])
        .expect("a mute");
    let update = elsewhere
        .updates_since(SharedDocument::version(&window))
        .expect("a version")
        .expect("the mute");
    window.receive(vec![update]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current);
    assert_eq!(latest.project, elsewhere.state(), "both edits, read apart");
}

/// A copy reading apart (a window's) takes a large first arrival (a
/// session joined) in on a thread of its own: it answers at once
/// meanwhile, what arrives meanwhile is kept, and once taken in it's the
/// copy a copy taking it in place makes.
#[test]
fn a_large_first_arrival_is_taken_in_apart_with_what_comes_after() {
    let elsewhere = ProjectDocument::new(1);
    // Enough tracks, with long enough names, for a first arrival past what's taken in in place.
    let tracks: Vec<Track> = (1..=3_000).map(|n| Track::new(TrackId(n), format!("{n:0>120}"))).collect();
    elsewhere
        .execute_all(&ProjectState::from_parts(tracks, []).building_actions())
        .expect("written");
    let everything = elsewhere.updates_since(Version::NOTHING).expect("a version").expect("something");
    assert!(everything.0.len() > 256 * 1024, "large: {} bytes", everything.0.len());

    let window = ProjectDocument::new(2);
    window.read_apart(2);
    window.receive(vec![everything]).expect("taken in");
    // At once, whatever's done meanwhile: then a change made after it.
    let _ = window.latest();
    elsewhere
        .execute_all(&[MixerAction::SetVolume {
            id: VERB.into(),
            gain: 0.5,
        }
        .into()])
        .expect("a volume");
    let since = elsewhere
        .updates_since(Version(vec![]))
        .expect("a version")
        .expect("all of it again");
    window.receive(vec![since]).expect("taken in");

    let latest = caught_up_to(&window, |project| project.mixer.strip(VERB).gain == 0.5);
    assert!(latest.current, "read");
    assert_eq!(latest.project, elsewhere.state(), "the whole session and the volume after it");
}

/// `copy`'s latest, asked until it's of now and `done` says so.
fn caught_up_to(copy: &ProjectDocument, done: impl Fn(&ProjectState) -> bool) -> Latest {
    let from = std::time::Instant::now();
    loop {
        let latest = copy.latest();
        if (latest.current && done(&latest.project)) || from.elapsed() > std::time::Duration::from_secs(20) {
            return latest;
        }
        std::thread::yield_now();
    }
}

/// A song whose history was compacted opens shallow, and is sent to a
/// window as its shallow snapshot. The window's copy took it as nothing (it
/// had exported itself, empty, to start its reader), and its reader, sent
/// changes that carry none of a shallow song, never reached it. The window
/// takes it, its reader catches up, and it stays current: changes after
/// are read apart too.
#[test]
fn a_window_sent_a_shallow_song_catches_up_and_stays_current() {
    let mut full = loro_project::LoroProject::new(1);
    full.execute_all(&song().building_actions()).expect("written");
    let engine = ProjectDocument::new(3);
    engine.import_all(&[full.shallow_snapshot()]);
    let window = ProjectDocument::new(2);
    window.read_apart(2);
    let everything = engine.updates_since(Version::NOTHING).expect("a version").expect("the song");
    window.receive(vec![everything]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current, "the reader reached the shallow song");
    assert_eq!(latest.project, engine.state());
    assert!(window.latest().current, "and stays current, nothing changing");

    engine
        .execute_all(&[MixerAction::SetVolume {
            id: VERB.into(),
            gain: 0.5,
        }
        .into()])
        .expect("a volume");
    let update = engine
        .updates_since(SharedDocument::version(&window))
        .expect("a version")
        .expect("the volume");
    window.receive(vec![update]).expect("taken in");
    let latest = caught_up(&window);
    assert!(latest.current);
    assert_eq!(latest.project.mixer.strip(VERB).gain, 0.5);
}

#[test]
fn local_window_starts_current_and_undo_keeps_the_edit_between_fork_and_join() {
    for apart in [false, true] {
        let mut engine = crate::LoroProject::new(1);
        assert!(engine.for_window(2).is_none());
        engine.execute_all(&song().building_actions()).unwrap();
        let first = engine.state();
        let copy = engine.for_window(2).unwrap();
        assert!(copy.is_read());
        let window = ProjectDocument::local(copy, 2, apart);
        assert_eq!(window.latest(), Latest::now(first));
        assert!(window.updates_since(Version(engine.version())).unwrap().is_none());
        let gain = |gain| MixerAction::SetVolume { id: VERB.into(), gain }.into();
        engine.execute_all(&[gain(0.5)]).unwrap();
        window.receive(vec![sync::Update(engine.missing_from(&window.version()))]).unwrap();
        assert_eq!(caught_up(&window), Latest::now(engine.state()));
        window.execute_all(&[gain(0.25)]).unwrap();
        assert_eq!(engine.state().mixer.strip(VERB).gain, 0.5);
        window
            .execute_all(&[project::ProjectAction::History(project::HistoryAction::Undo)])
            .unwrap();
        assert_eq!(window.state(), engine.state());
        assert_eq!(engine.undo_count(), 2);
    }
}

#[test]
fn a_hundred_current_reads_queue_one_item_index_and_no_edits() {
    use crate::{Fed, Reader};
    use item::{Item, ItemId};
    use std::sync::{Arc, Mutex, mpsc};

    let mut original = crate::LoroProject::new(1);
    let song = ProjectState::from_parts(
        [Track::new(VERB, "Kit")],
        (1..=513).map(|i| Item::new(ItemId(i), VERB, "audio", i as f64, 1.0)),
    );
    original.execute_all(&song.building_actions()).unwrap();
    let window = ProjectDocument::local(original.for_window(2).unwrap(), 2, false);
    let before = window.version();
    let (feed, received) = mpsc::channel();
    let reader = Reader {
        items: std::sync::Once::new(),
        feed: Some(feed),
        read: Arc::default(),
        sent: Mutex::new(before.clone()),
        thread: None,
    };
    assert!(window.reader.set(Arc::new(reader)).is_ok());
    for _ in 0..100 {
        assert!(window.latest().current);
    }
    let Fed::PrepareItems(prepare) = received.try_recv().unwrap() else {
        panic!("expected the item index");
    };
    assert_eq!(prepare(), 513);
    assert!(received.try_recv().is_err());
    assert_eq!(window.version(), before);
    assert_eq!(window.copy().undo_count(), 0);
}

#[test]
fn author_undo_after_restart_of_a_large_song() {
    let owner = 301;
    let mut original = crate::LoroProject::new(1);
    let song = ProjectState::from_parts(
        [Track::new(VERB, "Kit")],
        (1..=25_000).map(|i| item::Item::new(item::ItemId(i), VERB, "audio", i as f64, 1.)),
    );
    original.execute_all(&song.building_actions()).unwrap();
    let mut window = original.for_window(2).unwrap();
    window.remember_as(owner);
    let gain = |gain| MixerAction::SetVolume { id: VERB.into(), gain }.into();
    window.execute_all(&[gain(0.25)]).unwrap();
    let changes = [window.snapshot()];
    let mut baseline = Vec::new();
    let mut opening = Vec::new();
    let mut restoring = Vec::new();
    for n in 0..40 {
        let start = std::time::Instant::now();
        let engine = crate::LoroProject::restore(123, &changes).unwrap();
        let mut local = engine.for_window(1000 + n).unwrap();
        let resumed = matches!(n % 4, 1 | 2);
        if resumed {
            local.remember_as(owner);
        }
        let window = ProjectDocument::local(local, 1000 + n, false);
        assert_eq!(window.state().mixer.strip(VERB).gain, 0.25);
        if !resumed {
            baseline.push(start.elapsed());
            continue;
        }
        opening.push(start.elapsed());
        let start = std::time::Instant::now();
        window
            .execute_all(&[project::ProjectAction::History(project::HistoryAction::Undo)])
            .unwrap();
        assert_eq!(window.state().mixer.strip(VERB).gain, 1.);
        restoring.push(start.elapsed());
        window
            .execute_all(&[project::ProjectAction::History(project::HistoryAction::Redo)])
            .unwrap();
        assert_eq!(window.state().mixer.strip(VERB).gain, 0.25);
    }
    baseline.sort();
    opening.sort();
    restoring.sort();
    eprintln!(
        "25k baseline p50 {:?} p95 {:?}, open p50 {:?} p95 {:?}, first Undo p50 {:?} p95 {:?}",
        baseline[9], baseline[18], opening[9], opening[18], restoring[9], restoring[18]
    );
}
