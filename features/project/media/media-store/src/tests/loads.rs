//! Loading in the background: `load_later` answers at once, the load ends
//! on the store's loading threads, whoever asked is woken, and a failure is
//! said once.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use media::{Loading, MediaError, MediaId, MediaStore};
use time::SampleRate;

use crate::FileStore;

fn write(path: &Path, rate: u32, frames: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        writer.write_sample((n % 3_000) as i16).unwrap();
    }
    writer.finalize().unwrap();
}

fn store(folder: &Path) -> FileStore {
    let store = FileStore::new(SampleRate::constant(48_000));
    store.set_folder(folder.display().to_string());
    store
}

#[test]
fn a_file_asked_for_later_loads_off_the_callers_thread_and_wakes_whoever_asked() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("short.wav"), 44_100, 44_100);
    let store = store(folder.path());
    let woken = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&woken);
    store.on_loaded(Arc::new(move || {
        counting.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(store.load_later("short.wav".into()), Loading::Pending, "asked: on its way");
    assert_eq!(store.load_later("short.wav".into()), Loading::Pending, "asked again: the same load");
    assert!(store.wait_loaded(Duration::from_secs(30)), "it ends");
    assert_eq!(store.loads_pending(), 0);
    assert_eq!(woken.load(Ordering::SeqCst), 1, "woken once, for the one load");
    assert_eq!(store.load_later("short.wav".into()), Loading::Ready);
    // What it holds is what loading it on the spot holds.
    let held = store.audio("short.wav".into()).expect("held");
    let other = FileStore::new(SampleRate::constant(48_000));
    other.set_folder(folder.path().display().to_string());
    other.load("short.wav".into()).unwrap();
    assert_eq!(held.info, other.audio("short.wav".into()).unwrap().info);
    assert_eq!(held.channel(0), other.audio("short.wav".into()).unwrap().channel(0));
}

#[test]
fn a_missing_file_fails_at_once_and_an_unreadable_one_once_then_is_tried_again() {
    let folder = tempfile::tempdir().unwrap();
    let store = store(folder.path());
    assert_eq!(
        store.load_later("gone.wav".into()),
        Loading::Failed {
            why: MediaError::NotFound {
                id: MediaId("gone.wav".into())
            }
        },
        "nothing to load"
    );
    assert_eq!(store.loads_pending(), 0);
    std::fs::write(folder.path().join("noise.wav"), b"not a wave file").unwrap();
    assert_eq!(store.load_later("noise.wav".into()), Loading::Pending);
    assert!(store.wait_loaded(Duration::from_secs(30)));
    assert!(
        matches!(
            store.load_later("noise.wav".into()),
            Loading::Failed {
                why: MediaError::Unreadable { .. }
            }
        ),
        "said once"
    );
    // Written properly since: asked again, it's tried again.
    write(&folder.path().join("noise.wav"), 48_000, 4_800);
    assert_eq!(store.load_later("noise.wav".into()), Loading::Pending);
    assert!(store.wait_loaded(Duration::from_secs(30)));
    assert_eq!(store.load_later("noise.wav".into()), Loading::Ready);
}

#[test]
fn many_files_load_at_once_and_all_arrive() {
    let folder = tempfile::tempdir().unwrap();
    for n in 0..12 {
        write(
            &folder.path().join(format!("f{n}.wav")),
            if n % 2 == 0 { 44_100 } else { 48_000 },
            20_000,
        );
    }
    let store = store(folder.path());
    for n in 0..12 {
        assert_eq!(store.load_later(MediaId(format!("f{n}.wav"))), Loading::Pending);
    }
    assert!(store.wait_loaded(Duration::from_secs(60)));
    for n in 0..12 {
        assert_eq!(store.load_later(MediaId(format!("f{n}.wav"))), Loading::Ready, "f{n}");
    }
}
