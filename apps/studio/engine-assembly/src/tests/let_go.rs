//! An engine closed is let go of, whole: a render makes one of its own for
//! each file it writes (`crate::mixdown`), so one that stayed would hold its
//! song's sound for as long as the app runs.

use std::sync::{Arc, Weak};

use super::studio_parts;
use crate::{Config, Output};

/// Gone, once whatever thread was still using it is done.
fn gone<T: ?Sized>(what: &str, held: &Weak<T>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while let Some(still) = held.upgrade() {
        let holders = Arc::strong_count(&still) - 1;
        drop(still);
        assert!(std::time::Instant::now() < deadline, "{what} is still held {holders} times");
        std::thread::yield_now();
    }
}

#[test]
fn a_closed_engine_is_let_go_of_whole() {
    let root = tempfile::tempdir().expect("a folder");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.new_session(&root.path().join("Song")).expect("a song");
    engine.open_setlists(setlist_files::Folders {
        songs: root.path().into(),
        setlists: root.path().join("Setlists"),
    });
    engine.render_into(512, &mut Vec::new()).expect("it renders");
    let (mix, media, project, tuner, peaks) = (
        Arc::downgrade(&engine.mix),
        Arc::downgrade(&engine.media),
        Arc::downgrade(&engine.project),
        Arc::downgrade(&engine.tuner),
        Arc::downgrade(&engine.peaks),
    );
    drop(engine);
    gone("the project", &project);
    gone("the mix", &mix);
    gone("the media", &media);
    gone("the tuner", &tuner);
    gone("the peaks", &peaks);
}
