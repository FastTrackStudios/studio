//! A song left, or the app ending: every edit in its file, in the song open
//! and in those beside it; and when they can't be written, why.

use std::{path::Path, sync::atomic::Ordering, task::Poll};

use project::{Project as _, ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use crate::{HISTORY, SessionHistory, store::StoreError};

fn add(session: &SessionHistory, id: u64, name: &str) {
    session
        .execute(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }))
        .unwrap();
}

fn names(state: &ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// The song in `folder`, as another start of the app reads it.
fn read(folder: &Path) -> Vec<String> {
    let session = SessionHistory::new(9);
    session.open(folder).unwrap();
    names(&session.state())
}

/// An append the disk refuses, as `Folder::keep` queues it: the document has
/// everything done in it, the file nothing.
fn refuse(session: &SessionHistory) {
    session.flush();
    let inner = session.inner();
    let folder = inner.folder.as_ref().unwrap();
    *folder.confirmed.lock().unwrap() = crate::Upto {
        append: 0,
        version: SessionHistory::new(2).inner().doc.version(),
    };
    let refused = folder.append_failed.clone();
    folder.store.write("a change", move |_| {
        refused.store(true, Ordering::Release);
        Err(StoreError::Unwritten("the disk is full".into()))
    });
    folder.store.flush();
}

/// The drive of the song open in `session` busy, until told or let go of.
fn busy(session: &SessionHistory) -> std::sync::mpsc::Sender<()> {
    let (release, busy) = std::sync::mpsc::channel::<()>();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        // Told, or the test is over: either way it goes on.
        let _ = busy.recv();
    });
    release
}

/// Two songs with nothing in them, the first open.
fn two_songs(root: &Path) -> (SessionHistory, std::path::PathBuf, std::path::PathBuf) {
    let (a, b) = (root.join("A"), root.join("B"));
    let session = SessionHistory::new(1);
    for folder in [&b, &a] {
        session.create(folder).unwrap();
        session.save().unwrap();
    }
    (session, a, b)
}

/// The app quit as the next song has just come in: the last edits of the one
/// before are on their way to its file, and in neither song kept here.
#[test]
fn closing_waits_for_a_song_that_is_just_being_left() {
    let root = tempfile::tempdir().unwrap();
    let (session, a, b) = two_songs(root.path());
    let release = busy(&session);
    add(&session, 1, "Late");
    let opening = {
        let (session, b) = (session.clone(), b.clone());
        std::thread::spawn(move || session.open(&b).map(drop))
    };
    while session.folder().as_deref() != Some(&b) {
        std::thread::yield_now();
    }
    assert!(!session.safe_to_close(), "A lacks its last edit");
    let finishing = {
        let (session, a) = (session.clone(), a.clone());
        std::thread::spawn(move || {
            session.finish();
            read(&a)
        })
    };
    // It waits, or it's done too early.
    while !finishing.is_finished() && session.shared.switching.try_lock().is_ok() {
        std::thread::yield_now();
    }
    release.send(()).unwrap();
    assert_eq!(finishing.join().unwrap(), ["Late"]);
    opening.join().unwrap().unwrap();
    assert!(session.safe_to_close());
}

/// One swapped out for a song made ready is waited for as the open one is.
#[test]
fn closing_waits_for_the_songs_kept_ready_too() {
    let root = tempfile::tempdir().unwrap();
    let (session, a, b) = two_songs(root.path());
    session.prepare(&b).unwrap();
    let release = busy(&session);
    add(&session, 1, "Late");
    session.open(&b).unwrap();
    assert!(!session.safe_to_close(), "A lacks its last edit");
    release.send(()).unwrap();
    session.finish();
    assert!(session.safe_to_close());
    assert_eq!(read(&a), ["Late"]);
}

/// The last edits of the song that's left still going to a busy drive: the
/// next one is read meanwhile, and they're in their file once it's open.
#[test]
fn the_next_song_is_read_while_the_last_edits_are_written() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    for folder in [&b, &a] {
        session.create(folder).unwrap();
        session.save().unwrap();
    }
    let (release, busy) = std::sync::mpsc::channel::<()>();
    let gave_up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let gave_up = gave_up.clone();
        session.inner().folder.as_ref().unwrap().store.after(move || {
            let waited = busy.recv_timeout(std::time::Duration::from_secs(10));
            gave_up.store(waited.is_err(), Ordering::Release);
        });
    }
    add(&session, 1, "Late");
    let opening = {
        let (session, b) = (session.clone(), b.clone());
        std::thread::spawn(move || session.open(&b).map(drop))
    };
    while session.folder().as_deref() != Some(&b) {
        std::thread::yield_now();
    }
    assert!(
        !gave_up.load(Ordering::Acquire),
        "read only once the drive was done with the last song"
    );
    release.send(()).unwrap();
    opening.join().unwrap().unwrap();
    assert_eq!(read(&a), ["Late"]);
}

/// Edits its disk refused are only in the copy held here: that one comes
/// back, whatever is in its folder by now.
#[test]
fn a_song_with_refused_edits_isnt_let_go_for_another_in_its_folder() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    for folder in [&a, &b] {
        session.create(folder).unwrap();
        session.save().unwrap();
    }
    session.open(&a).unwrap();
    session.prepare(&b).unwrap();
    add(&session, 1, "Only here");
    session.open(&b).unwrap();
    let held = session.prepared().values().next().expect("A is kept ready").doc.clone();
    refuse(&held);
    std::fs::rename(&a, root.path().join("A put away")).unwrap();
    SessionHistory::new(2).create(&a).unwrap();
    session.open(&a).unwrap();
    assert_eq!(names(&session.state()), ["Only here"]);
}

#[test]
fn finishing_writes_the_open_song_and_those_kept_ready_beside_it() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    for folder in [&a, &b] {
        session.create(folder).unwrap();
        session.save().unwrap();
    }
    session.open(&a).unwrap();
    session.prepare(&b).unwrap();
    add(&session, 1, "A1");
    // A is kept ready as B comes in, its writes its own.
    session.open(&b).unwrap();
    add(&session, 1, "B1");
    // The last write of each: done as `finish` returns, so all before it are.
    let last = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let beside = session.prepared().values().next().expect("A is kept ready").doc.clone();
    for song in [&session, &beside] {
        let last = last.clone();
        let inner = song.inner();
        inner.folder.as_ref().unwrap().store.write("the last", move |_| {
            last.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
    }
    session.finish();
    assert_eq!(last.load(Ordering::SeqCst), 2);
    assert_eq!((read(&a), read(&b)), (vec!["A1".to_owned()], vec!["B1".to_owned()]));
}

#[test]
fn a_change_that_isnt_written_is_said_and_written_once_it_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let session = SessionHistory::new(1);
    assert_eq!(session.trouble(), Poll::Ready(None), "no folder: nothing to write");
    session.create(&dir.path().join("Song")).unwrap();
    session.flush();
    assert_eq!(session.trouble(), Poll::Ready(None));
    add(&session, 1, "Drums");
    refuse(&session);
    let Poll::Ready(Some(why)) = session.trouble() else {
        panic!("nothing said");
    };
    assert!(why.contains("the disk is full"), "{why}");
    // Asked for, it was tried again: written, with no edit to bring it on.
    session.flush();
    assert_eq!(session.trouble(), Poll::Ready(None));
}

/// Several edits at once, refused half way for as long as another has the
/// file (a disk that stays full): said each time, never taken for kept, and
/// in the file once each when it's over.
#[test]
fn edits_refused_again_and_again_stay_unsaved_and_are_written_once() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("Song");
    let session = SessionHistory::new(1);
    session.create(&song).unwrap();
    session.flush();
    let updates = session.update_count().unwrap();
    let file = pollster::block_on(turso::Builder::new_local(&song.join(HISTORY).to_string_lossy()).build()).unwrap();
    let other = file.connect().unwrap();
    let sql = |sql: &str| pollster::block_on(other.execute(sql, ())).unwrap();
    sql("BEGIN IMMEDIATE");
    // The writer held up meanwhile: the edits are one batch.
    let (go, wait) = std::sync::mpsc::channel::<()>();
    session.inner().folder.as_ref().unwrap().store.write("held up", move |_| {
        wait.recv().unwrap();
        Ok(())
    });
    for (id, name) in [(1, "Drums"), (2, "Bass"), (3, "Keys")] {
        add(&session, id, name);
    }
    go.send(()).unwrap();
    for _ in 0..3 {
        session.flush();
        assert!(matches!(session.trouble(), Poll::Ready(Some(_))));
        assert!(!session.safe_to_close());
    }
    add(&session, 4, "Voice");
    session.flush();
    assert!(!session.safe_to_close());
    sql("ROLLBACK");
    let _ = session.trouble();
    session.flush();
    assert_eq!(session.trouble(), Poll::Ready(None));
    assert!(session.safe_to_close());
    assert_eq!(session.update_count().unwrap(), updates + 1, "nothing of the tries before is left");
    drop(session);
    assert_eq!(read(&song), ["Drums", "Bass", "Keys", "Voice"]);
}

/// A mark the disk refused is only in memory, and no edit brings it on:
/// tried again until it's written, in the order it was asked for.
#[test]
fn a_mark_the_disk_refused_is_written_once_it_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let session = SessionHistory::new(1);
    session.create(&dir.path().join("Song")).unwrap();
    session.flush();
    let full = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let done = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    for n in 0..2 {
        let (full, done) = (full.clone(), done.clone());
        let inner = session.inner();
        inner.folder.as_ref().unwrap().store.write_until_done("a mark", move |_| {
            if full.load(Ordering::SeqCst) {
                return Err(StoreError::Unwritten("the disk is full".into()));
            }
            done.lock().unwrap().push(n);
            Ok(())
        });
    }
    session.flush();
    assert!(matches!(session.trouble(), Poll::Ready(Some(_))));
    session.flush();
    assert!(matches!(session.trouble(), Poll::Ready(Some(_))), "still full");
    full.store(false, Ordering::SeqCst);
    let _ = session.trouble();
    session.flush();
    assert_eq!(session.trouble(), Poll::Ready(None));
    assert_eq!(*done.lock().unwrap(), [0, 1], "each once");
}

#[test]
fn asking_what_is_wrong_never_waits_for_the_session() {
    let session = SessionHistory::new(1);
    let changing = session.inner();
    assert_eq!(session.trouble(), Poll::Pending);
    drop(changing);
    assert_eq!(session.trouble(), Poll::Ready(None));
}

#[test]
fn a_blank_document_leaves_the_song_before_it_whole() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("Song");
    let session = SessionHistory::new(1);
    session.create(&song).unwrap();
    add(&session, 1, "Drums");
    let (document, opens) = (session.document(), session.opens());
    session.blank();
    assert_eq!(session.folder(), None);
    assert!(names(&session.state()).is_empty());
    assert_ne!(session.document(), document, "another song, not that one emptied");
    assert_eq!(session.opens(), opens + 1);
    add(&session, 1, "Other");
    assert_eq!(read(&song), ["Drums"]);
}

/// Refused once: the end of the app tries again, whatever song is open.
#[test]
fn finishing_writes_what_the_disk_refused() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    session.create(&a).unwrap();
    session.save().unwrap();
    session.create(&b).unwrap();
    session.prepare(&a).unwrap();
    add(&session, 1, "B1");
    refuse(&session);
    session.open(&a).unwrap();
    add(&session, 1, "A1");
    refuse(&session);
    let Poll::Ready(Some(_)) = session.trouble() else {
        panic!("nothing said");
    };
    session.finish();
    assert_eq!(session.trouble(), Poll::Ready(None));
    assert_eq!((read(&a), read(&b)), (vec!["A1".to_owned()], vec!["B1".to_owned()]));
}

/// The song beside the one open is said too, by its name.
#[test]
fn a_song_left_unwritten_is_said_by_its_name() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    session.create(&a).unwrap();
    session.save().unwrap();
    session.create(&b).unwrap();
    session.prepare(&a).unwrap();
    add(&session, 1, "B1");
    session.open(&a).unwrap();
    let beside = session.prepared().values().next().expect("B is kept ready").doc.clone();
    refuse(&beside);
    let Poll::Ready(Some(why)) = session.trouble() else {
        panic!("nothing said");
    };
    assert!(why.starts_with("B: ") && why.contains("the disk is full"), "{why}");
}
