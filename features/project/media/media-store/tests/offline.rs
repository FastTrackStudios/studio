//! A file that isn't here: played from its proxy when that is (as old
//! Studio played a song whose originals hadn't arrived), offline when not.

use media::{Availability, MediaError, MediaStore};
use media_store::FileStore;
use time::SampleRate;

#[test]
fn a_missing_file_plays_its_proxy_and_without_one_is_offline() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join("Media/Proxies")).unwrap();
    // The tone fixture as Kick.wav's proxy (tests/fixtures/README.md).
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.ogg");
    std::fs::copy(fixture, folder.path().join("Media/Proxies/Kick.ogg")).unwrap();
    let store = FileStore::new(SampleRate::constant(48_000));
    store.set_folder(folder.path().display().to_string());

    assert_eq!(
        store.availability("Media/Kick.wav".into()),
        Availability::Proxy {
            path: "Media/Proxies/Kick.ogg".into()
        }
    );
    let info = store.load("Media/Kick.wav".into()).expect("its proxy loads in its place");
    assert_eq!((info.frames, info.channels), (24_000, 2));
    let left = store.audio("Media/Kick.wav".into()).unwrap().channel(0)[4_000..20_000]
        .iter()
        .fold(0.0_f32, |loudest, sample| loudest.max(sample.abs()));
    assert!((left - 0.5).abs() < 0.05, "the tone: {left}");

    assert_eq!(store.availability("Media/Snare.wav".into()), Availability::Offline);
    assert!(matches!(store.load("Media/Snare.wav".into()), Err(MediaError::NotFound { .. })));
    // Found again: here.
    std::fs::copy(folder.path().join("Media/Proxies/Kick.ogg"), folder.path().join("Media/Snare.ogg")).unwrap();
    assert_eq!(store.availability("Media/Snare.ogg".into()), Availability::Here);
}
