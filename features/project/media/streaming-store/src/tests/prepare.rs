//! Preparing songs to share, on disk: each media file's Ogg Vorbis proxy
//! made beside it and its peaks built, both kept once current; a folder of
//! songs prepared song by song; a reference mix said to need the engine.

use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
};

use crate::StreamingStore;
use media::{Built, FakeMediaStore, FakePeakStore, Planar};
use media_streaming::{Prepare, Streaming};

/// A song folder: its `.session` and two media files (their bytes don't
/// matter: the fake media store reads them as a second of a tone).
fn song(folder: &Path, name: &str) {
    let song = folder.join(name);
    std::fs::create_dir_all(song.join("Media/Drums")).unwrap();
    std::fs::write(song.join(format!("{name}.session")), b"{}").unwrap();
    std::fs::write(song.join("Media/Bass.wav"), b"wav").unwrap();
    std::fs::write(song.join("Media/Drums/Kick.flac"), b"flac").unwrap();
}

fn store(base: &Path) -> StreamingStore {
    let built = Mutex::new(HashSet::new());
    store_with(base, move |id| {
        let path = format!("{}.sessionpeaks", id.0);
        if built.lock().unwrap().insert(id) {
            Built::File { path: Some(path) }
        } else {
            Built::Cache { path }
        }
    })
}

/// A store whose peaks, asked for beside a file, come to what `beside` says.
fn store_with(base: &Path, beside: impl Fn(media::MediaId) -> Built + Send + Sync + 'static) -> StreamingStore {
    let media = FakeMediaStore::new();
    media.on_read(|_| {
        let tone: Vec<f32> = (0..48_000).map(|n| (n as f32 * 0.0576).sin() * 0.5).collect();
        Ok(Box::new(Planar {
            rate: 48_000,
            channels: vec![tone.clone(), tone],
        }))
    });
    let peaks = FakePeakStore::new();
    peaks.on_build_beside(move |id| Ok(beside(id)));
    StreamingStore::new(base, Arc::new(media), Arc::new(peaks))
}

fn prepare(path: &str, reference: bool) -> Prepare {
    Prepare {
        path: path.into(),
        reference,
    }
}

#[test]
fn a_songs_media_gets_its_proxies_and_peaks_then_keeps_them() {
    let base = tempfile::tempdir().unwrap();
    song(base.path(), "Same God");
    let store = store(base.path());
    let prepared = store.prepare(prepare("Same God", false)).unwrap();
    let [one] = &prepared[..] else { panic!("{prepared:?}") };
    assert_eq!((one.title.as_str(), one.folder.as_str()), ("Same God", "Same God"));
    assert_eq!(
        (one.proxies_made, one.proxies_current, one.peaks_made, one.peaks_current),
        (2, 0, 2, 0),
        "{:?}",
        one.failed
    );
    for proxy in ["Same God/Media/Proxies/Bass.ogg", "Same God/Media/Drums/Proxies/Kick.ogg"] {
        let bytes = std::fs::read(base.path().join(proxy)).unwrap_or_else(|why| panic!("{proxy}: {why}"));
        assert!(
            bytes.starts_with(b"OggS") && bytes.windows(6).any(|six| six == b"vorbis"),
            "{proxy} is Ogg Vorbis"
        );
        assert!(
            bytes.len() < 48_000 * 2 * 2 / 4,
            "{proxy}: {} bytes, a fraction of the audio",
            bytes.len()
        );
    }
    assert!(!base.path().join("Same God/Media/Proxies/Bass.ogg.partial").exists());
    let again = store.prepare(prepare("Same God", false)).unwrap();
    assert_eq!(
        (
            again[0].proxies_made,
            again[0].proxies_current,
            again[0].peaks_made,
            again[0].peaks_current
        ),
        (0, 2, 0, 2)
    );
}

/// Peaks made but not left in the folder aren't counted as made: what's
/// shared has none, and it says so.
#[test]
fn peaks_that_could_not_be_written_are_a_failure_not_a_count() {
    let base = tempfile::tempdir().unwrap();
    song(base.path(), "Same God");
    let prepared = store_with(base.path(), |_| Built::File { path: None })
        .prepare(prepare("Same God", false))
        .unwrap();
    assert_eq!((prepared[0].peaks_made, prepared[0].peaks_current), (0, 0));
    assert!(
        prepared[0]
            .failed
            .contains(&"Media/Bass.wav: its peaks couldn't be written beside it".to_string()),
        "{:?}",
        prepared[0].failed
    );
    assert_eq!(prepared[0].failed.len(), 2);
}

/// A song's takes, or its peaks folder, linked to another drive: nothing is
/// written there, it says so, and the rest of the song is prepared. The song
/// folder itself may be a link.
#[cfg(unix)]
#[test]
fn nothing_is_written_through_a_link_out_of_the_song() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let drive = tempfile::tempdir().unwrap();
    song(base.path(), "Same God");
    let media = base.path().join("Same God/Media");
    std::fs::write(drive.path().join("Take 1.wav"), b"wav").unwrap();
    symlink(drive.path(), media.join("Takes")).unwrap();
    // Drums' own peaks folder, on the drive too.
    std::fs::create_dir(drive.path().join("Drum peaks")).unwrap();
    symlink(drive.path().join("Drum peaks"), media.join("Drums/Peaks")).unwrap();
    symlink(base.path().join("Same God"), base.path().join("Linked")).unwrap();

    let asked = Arc::new(Mutex::new(Vec::new()));
    let keep = asked.clone();
    let store = store_with(base.path(), move |id| {
        keep.lock()
            .unwrap()
            .push(Path::new(&id.0).file_name().unwrap().to_string_lossy().into_owned());
        Built::File { path: Some(id.0) }
    });
    let prepared = store.prepare(prepare("Linked", false)).unwrap();
    assert_eq!(*asked.lock().unwrap(), ["Bass.wav"], "no peaks asked for on the drive");
    assert_eq!(
        (prepared[0].proxies_made, prepared[0].peaks_made),
        (2, 1),
        "{:?}",
        prepared[0].failed
    );
    let failed: Vec<&str> = prepared[0]
        .failed
        .iter()
        .map(|why| why.split(": its folder").next().unwrap())
        .collect();
    assert_eq!(
        failed,
        [
            "Media/Drums/Kick.flac: its peaks",
            "Media/Takes/Take 1.wav: its proxy",
            "Media/Takes/Take 1.wav: its peaks"
        ]
    );
    let mut left: Vec<String> = std::fs::read_dir(drive.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["Drum peaks", "Take 1.wav"], "the drive as it was");
    assert_eq!(std::fs::read_dir(drive.path().join("Drum peaks")).unwrap().count(), 0);
}

#[test]
fn a_folder_of_songs_is_prepared_song_by_song_and_a_reference_needs_the_engine() {
    let base = tempfile::tempdir().unwrap();
    song(&base.path().join("Set"), "Holy Forever");
    song(&base.path().join("Set"), "Same God");
    std::fs::create_dir_all(base.path().join("Set/Not a song")).unwrap();
    let prepared = store(base.path()).prepare(prepare("Set", true)).unwrap();
    let titles: Vec<&str> = prepared.iter().map(|song| song.title.as_str()).collect();
    assert_eq!(titles, ["Holy Forever", "Same God"]);
    assert!(
        prepared
            .iter()
            .all(|song| song.proxies_made == 2 && song.failed.iter().any(|why| why.contains("reference mix")))
    );
    // A song's own file names its folder.
    let by_file = store(base.path()).prepare(prepare("Set/Same God/Same God.session", false)).unwrap();
    assert_eq!((by_file.len(), by_file[0].proxies_current), (1, 2));
}
