//! A file that comes, or is written over, while whoever plays it waits.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use media::{Loading, MediaStore};
use time::SampleRate;

use crate::{FileStore, Streaming};

fn write(path: &Path, frames: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..frames {
        writer.write_sample(1_000_i16).unwrap();
    }
    writer.finalize().unwrap();
}

fn frames(store: &FileStore) -> usize {
    store.audio("Bass.wav".into()).expect("held").frames()
}

#[test]
fn a_file_that_comes_late_or_is_written_over_wakes_whoever_plays_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Bass.wav");
    let store = FileStore::new(SampleRate::constant(48_000));
    store.set_folder(folder.path().display().to_string());
    let woken = Arc::new(AtomicUsize::new(0));
    let count = woken.clone();
    store.on_loaded(Arc::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    let woken = || woken.load(Ordering::SeqCst);
    let look = store.watch();
    assert!(matches!(store.load_later("Bass.wav".into()), Loading::Failed { .. }), "not here");
    assert!(look.look());
    assert_eq!(woken(), 0, "still not here");

    // Half copied, then whole: told once it no longer grows.
    write(&path, 100);
    look.look();
    write(&path, 4_800);
    look.look();
    assert_eq!(woken(), 0, "still being copied");
    look.look();
    assert_eq!(woken(), 1, "here: whoever plays it follows again");
    assert_eq!(store.load_later("Bass.wav".into()), Loading::Pending);
    assert!(store.wait_loaded(Duration::from_secs(30)));
    assert_eq!(frames(&store), 4_800);

    // Bounced again: the old one plays until the new one is read.
    let before = woken();
    write(&path, 9_600);
    look.look();
    assert_eq!(frames(&store), 4_800);
    look.look();
    assert_eq!(frames(&store), 9_600);
    assert!(woken() > before);

    // A drive gone and back: nothing read again, its players told.
    let held = store.audio("Bass.wav".into()).unwrap();
    let away = folder.path().join("away.wav");
    std::fs::rename(&path, &away).unwrap();
    look.look();
    std::fs::rename(&away, &path).unwrap();
    look.look();
    let before = woken();
    look.look();
    assert_eq!(woken(), before + 1);
    assert!(Arc::ptr_eq(&held, &store.audio("Bass.wav".into()).unwrap()));
    look.look();
    assert_eq!(woken(), before + 1, "once");
    drop(store);
    assert!(!look.look(), "gone with the store");
}

/// Long enough to stream: bounced again, the window playing is of the old
/// file, and says so.
#[test]
fn a_streamed_file_written_over_outdates_its_window() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Bass.wav");
    write(&path, 48_000);
    let rate = SampleRate::constant(48_000);
    let store = FileStore::new(rate).streaming(Streaming {
        longer_than: 24_000,
        ..Streaming::at(rate)
    });
    store.set_folder(folder.path().display().to_string());
    // Asked about, so looked at again.
    assert_eq!(store.availability("Bass.wav".into()), media::Availability::Here);
    let look = store.watch();
    let old = store.stream("Bass.wav".into(), 0, media::Way::FORWARD).expect("streamed");
    write(&path, 96_000);
    look.look();
    assert!(!old.is_outdated(), "still being written");
    look.look();
    assert!(old.is_outdated());
    let new = store.stream("Bass.wav".into(), 0, media::Way::FORWARD).expect("streamed");
    assert_eq!((new.is_outdated(), new.info().frames), (false, 96_000));
}
