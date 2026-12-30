//! Peaks of a known signal: computed from the file as the contract's own
//! `MediaPeaks::of` would (within the cache's 16 bits), cached beside it and
//! read back by the next store without reading the file, made again once
//! the file changes, and REAPER's cache taken as it is. The job a file's
//! peaks make, watched.

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use crate::PeakFiles;
use jobs::{Job, JobError, JobId, Jobs};
use media::{Built, Decoded, FakeMediaStore, MediaPeaks, MediaStoreRef, PeakStore, Planar};

const RATE: u32 = 48_000;
const FRAMES: usize = 3 * RATE as usize;

/// Left: a 440 Hz sine growing from silence to full; right: a quarter, flat.
fn signal() -> Vec<Vec<f32>> {
    let left = (0..FRAMES)
        .map(|n| (n as f32 / FRAMES as f32) * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / RATE as f32).sin())
        .collect();
    vec![left, vec![0.25; FRAMES]]
}

/// A media store whose file reads as [`signal`], counting the reads.
fn media(reads: Arc<AtomicU32>) -> MediaStoreRef {
    let fake = FakeMediaStore::new();
    fake.on_read(move |_| {
        reads.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(Planar {
            rate: RATE,
            channels: signal(),
        }))
    });
    Arc::new(fake)
}

/// The file itself: what the cache is stamped from (its size and time).
fn file(folder: &Path) {
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    std::fs::write(folder.join("Media/Tone.wav"), vec![0u8; 1_000]).unwrap();
}

fn store(folder: &Path, reads: &Arc<AtomicU32>) -> PeakFiles {
    let store = PeakFiles::new(media(reads.clone()));
    store.set_folder(folder.display().to_string());
    store
}

fn close_to(built: &MediaPeaks, expected: &MediaPeaks) {
    assert_eq!(built.rate, expected.rate);
    assert_eq!(built.levels.len(), expected.levels.len());
    for (level, want) in built.levels.iter().zip(&expected.levels) {
        assert_eq!(
            (level.samples_per_peak, level.channels, level.count()),
            (want.samples_per_peak, want.channels, want.count())
        );
        for (k, (got, want)) in level.pairs.iter().zip(want.pairs.iter()).enumerate() {
            let off = (got.0 - want.0).abs().max((got.1 - want.1).abs());
            assert!(
                off <= 1.0 / 32_767.0 + 1e-6,
                "level {}, pair {k}: {got:?} against {want:?}",
                level.samples_per_peak
            );
        }
    }
}

#[test]
fn a_files_peaks_are_its_min_and_max_on_reapers_ladder_and_are_cached_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    file(folder.path());
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(folder.path(), &reads);
    assert!(store.peaks("Media/Tone.wav".into()).is_none());
    let built = store.build("Media/Tone.wav".into()).unwrap();
    let cache = folder.path().join("Media/Peaks/Tone.wav.sessionpeaks");
    assert_eq!(
        built,
        Built::File {
            path: Some(cache.display().to_string())
        }
    );
    assert!(cache.is_file());
    let expected = MediaPeaks::of(&Decoded::new(RATE, RATE, signal()));
    close_to(&store.peaks("Media/Tone.wav".into()).unwrap(), &expected);
    assert_eq!((store.version(), reads.load(Ordering::Relaxed)), (1, 1));
    assert_eq!(store.build("Media/Tone.wav".into()).unwrap(), Built::Held);
    assert_eq!(reads.load(Ordering::Relaxed), 1, "held: not read again");

    // The next store (a session opened again) reads the cache, not the file.
    let again = store_again(folder.path());
    assert_eq!(
        again.build("Media/Tone.wav".into()).unwrap(),
        Built::Cache {
            path: cache.display().to_string()
        }
    );
    close_to(&again.peaks("Media/Tone.wav".into()).unwrap(), &expected);
}

/// A store whose media must not be read.
fn store_again(folder: &Path) -> PeakFiles {
    let fake = FakeMediaStore::new();
    fake.on_read(|_| panic!("the file was read"));
    let store = PeakFiles::new(Arc::new(fake));
    store.set_folder(folder.display().to_string());
    store
}

#[test]
fn a_file_that_changed_is_read_again_and_reapers_cache_is_taken() {
    let folder = tempfile::tempdir().unwrap();
    file(folder.path());
    let reads = Arc::new(AtomicU32::new(0));
    store(folder.path(), &reads).build("Media/Tone.wav".into()).unwrap();
    // A longer file now: the cache's stamp no longer matches.
    std::fs::write(folder.path().join("Media/Tone.wav"), vec![0u8; 2_000]).unwrap();
    let built = store(folder.path(), &reads).build("Media/Tone.wav".into()).unwrap();
    assert!(matches!(built, Built::File { .. }), "{built:?}");
    assert_eq!(reads.load(Ordering::Relaxed), 2);

    // REAPER's cache, in its peaks folder, current: taken as it is.
    let ours = folder.path().join("Media/Peaks/Tone.wav.sessionpeaks");
    let reapers = folder.path().join("Media/peaks/Tone.wav.reapeaks");
    std::fs::create_dir_all(reapers.parent().unwrap()).unwrap();
    std::fs::rename(&ours, &reapers).unwrap();
    assert_eq!(
        store_again(folder.path()).build("Media/Tone.wav".into()).unwrap(),
        Built::Cache {
            path: reapers.display().to_string()
        }
    );
}

/// A media store whose files are flat: a half in a folder called `first`, a
/// quarter anywhere else.
fn flat(id: &media::MediaId) -> Box<dyn media::Frames> {
    let level = if id.0.contains("first") { 0.5 } else { 0.25 };
    Box::new(Planar {
        rate: RATE,
        channels: vec![vec![level; FRAMES]],
    })
}

/// The loudest `Media/Tone.wav` is where `store` finds it now, if it's held.
fn loudest(store: &PeakFiles) -> Option<f32> {
    let peaks = store.peaks("Media/Tone.wav".into())?;
    Some(peaks.levels[0].pair(0, 0).0)
}

/// Held by the name alone, a second song drew the first one's waveform.
#[test]
fn two_songs_with_a_recording_of_one_name_each_draw_their_own() {
    let root = tempfile::tempdir().unwrap();
    let songs = ["first", "second"].map(|song| root.path().join(song));
    let reads = Arc::new(AtomicU32::new(0));
    let fake = FakeMediaStore::new();
    let counted = reads.clone();
    fake.on_read(move |id| {
        counted.fetch_add(1, Ordering::Relaxed);
        Ok(flat(&id))
    });
    let store = PeakFiles::new(Arc::new(fake));
    for (song, level) in songs.iter().zip([0.5, 0.25]) {
        file(song);
        store.set_folder(song.display().to_string());
        assert_eq!(loudest(&store), None, "not the other song's");
        store.build("Media/Tone.wav".into()).unwrap();
        assert!((loudest(&store).unwrap() - level).abs() < 1e-3);
    }
    // Back and forth: each is held still, and a view is told to ask again.
    for (song, level) in songs.iter().zip([0.5, 0.25]) {
        let version = store.version();
        store.set_folder(song.display().to_string());
        assert!(store.version() > version);
        assert_eq!(store.build("Media/Tone.wav".into()).unwrap(), Built::Held);
        assert!((loudest(&store).unwrap() - level).abs() < 1e-3);
    }
    assert_eq!(reads.load(Ordering::Relaxed), 2, "each file read once");
}

#[test]
fn a_build_still_running_when_the_next_song_opens_is_the_song_s_it_began_for() {
    let root = tempfile::tempdir().unwrap();
    let [first, second] = ["first", "second"].map(|song| root.path().join(song));
    file(&first);
    file(&second);
    // The next song opens as the first one's file is being read.
    let opens: Arc<Mutex<Option<Arc<PeakFiles>>>> = Arc::default();
    let fake = FakeMediaStore::new();
    let (opening, next) = (opens.clone(), second.display().to_string());
    fake.on_read(move |id| {
        if let Some(store) = opening.lock().unwrap().take() {
            store.set_folder(next.clone());
        }
        Ok(flat(&id))
    });
    let store = Arc::new(PeakFiles::new(Arc::new(fake)));
    store.set_folder(first.display().to_string());
    *opens.lock().unwrap() = Some(store.clone());
    store.build("Media/Tone.wav".into()).unwrap();
    assert_eq!(loudest(&store), None, "nothing built for the song open now");
    assert!(first.join("Media/Peaks/Tone.wav.sessionpeaks").is_file());
    assert!(!second.join("Media/Peaks").exists());
    store.set_folder(first.display().to_string());
    assert!((loudest(&store).unwrap() - 0.5).abs() < 1e-3);
}

#[test]
fn a_missing_file_has_no_peaks() {
    let folder = tempfile::tempdir().unwrap();
    let reads = Arc::new(AtomicU32::new(0));
    let refused = store(folder.path(), &reads).build("Media/Gone.wav".into());
    assert!(matches!(refused, Err(media::MediaError::NotFound { .. })), "{refused:?}");
}

/// Jobs that remember what they were told.
#[derive(Default)]
struct Watched(Mutex<Vec<String>>);

impl Jobs for Watched {
    fn start(&self, label: String, total: u64, cancellable: bool) -> JobId {
        self.0.lock().unwrap().push(format!("start {label} {total} {cancellable}"));
        JobId(1)
    }
    fn progress(&self, _: JobId, done: u64, total: u64) -> Result<(), JobError> {
        self.0.lock().unwrap().push(format!("{done}/{total}"));
        Ok(())
    }
    fn finish(&self, _: JobId) {
        self.0.lock().unwrap().push("finish".into());
    }
    fn is_cancelled(&self, _: JobId) -> bool {
        false
    }
    fn list(&self) -> Vec<Job> {
        Vec::new()
    }
    fn cancel(&self, _: JobId) -> Result<(), JobError> {
        Ok(())
    }
}

#[test]
fn building_from_the_file_is_a_job_with_its_progress() {
    let folder = tempfile::tempdir().unwrap();
    file(folder.path());
    let jobs = Arc::new(Watched::default());
    let store = PeakFiles::new(media(Arc::new(AtomicU32::new(0)))).with_jobs(jobs.clone());
    store.set_folder(folder.path().display().to_string());
    store.build("Media/Tone.wav".into()).unwrap();
    let seen = jobs.0.lock().unwrap().clone();
    assert_eq!(seen.first().map(String::as_str), Some("start Peaks for Tone.wav 144000 true"));
    assert_eq!(seen.last().map(String::as_str), Some("finish"));
    assert!(
        seen.contains(&"65536/144000".to_string()) && seen.contains(&"144000/144000".to_string()),
        "{seen:?}"
    );
}

#[test]
fn a_missing_file_draws_from_the_peaks_its_session_carries() {
    let session = tempfile::tempdir().unwrap();
    // Peaks made for the file once, then carried in the session's own `Peaks/`.
    let made = tempfile::tempdir().unwrap();
    file(made.path());
    let reads = Arc::new(AtomicU32::new(0));
    store(made.path(), &reads).build("Media/Tone.wav".into()).unwrap();
    let carried = session.path().join("Peaks/set in stone/Media/Tone.wav.reapeaks");
    std::fs::create_dir_all(carried.parent().unwrap()).unwrap();
    std::fs::copy(made.path().join("Media/Peaks/Tone.wav.sessionpeaks"), &carried).unwrap();
    assert_eq!(crate::carried_path(session.path(), "../set in stone/Media/Tone.wav"), carried);

    let again = store_again(session.path());
    assert_eq!(
        again.build("../set in stone/Media/Tone.wav".into()).unwrap(),
        Built::Cache {
            path: carried.display().to_string()
        }
    );
    let expected = MediaPeaks::of(&Decoded::new(RATE, RATE, signal()));
    close_to(&again.peaks("../set in stone/Media/Tone.wav".into()).unwrap(), &expected);
}

#[test]
fn media_outside_the_session_is_never_written_beside() {
    let root = tempfile::tempdir().unwrap();
    let (session, sibling) = (root.path().join("song"), root.path().join("set in stone"));
    std::fs::create_dir_all(&session).unwrap();
    file(&sibling);
    let reads = Arc::new(AtomicU32::new(0));
    let built = store(&session, &reads).build("../set in stone/Media/Tone.wav".into()).unwrap();
    let carried = session.join("Peaks/set in stone/Media/Tone.wav.reapeaks");
    assert_eq!(
        built,
        Built::File {
            path: Some(carried.display().to_string())
        }
    );
    assert!(!sibling.join("Media/Peaks").exists(), "nothing written beside the media");
    assert_eq!(
        std::fs::read_dir(sibling.join("Media")).unwrap().count(),
        1,
        "the media folder holds the file alone"
    );
    // The next store takes the session's copy while it's current.
    assert_eq!(
        store_again(&session).build("../set in stone/Media/Tone.wav".into()).unwrap(),
        Built::Cache {
            path: carried.display().to_string()
        }
    );
}

/// Asked for beside the file, they're written there though it's outside the
/// session (or there's none), once: held already or not, from the session's
/// own copy when that's current.
#[test]
fn peaks_asked_for_beside_a_file_are_written_beside_it() {
    let root = tempfile::tempdir().unwrap();
    let (session, song) = (root.path().join("song"), root.path().join("to share"));
    std::fs::create_dir_all(&session).unwrap();
    file(&song);
    let id = media::MediaId(song.join("Media/Tone.wav").display().to_string());
    let beside = song.join("Media/Peaks/Tone.wav.sessionpeaks");
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(&session, &reads);

    store.build(id.clone()).unwrap();
    assert!(!beside.exists(), "not by itself");
    assert_eq!(
        store.build_beside(id.clone()).unwrap(),
        Built::File {
            path: Some(beside.display().to_string())
        }
    );
    assert!(beside.is_file());
    assert_eq!(
        (reads.load(Ordering::Relaxed), store.version()),
        (1, 1),
        "the session's copy, not the file again; held once"
    );
    assert_eq!(
        store.build_beside(id.clone()).unwrap(),
        Built::Cache {
            path: beside.display().to_string()
        }
    );

    // With no session at all, and nothing held: read, written and held.
    std::fs::remove_dir_all(song.join("Media/Peaks")).unwrap();
    let alone = PeakFiles::new(media(reads.clone()));
    assert_eq!(
        alone.build_beside(id.clone()).unwrap(),
        Built::File {
            path: Some(beside.display().to_string())
        }
    );
    assert!(alone.peaks(id).is_some());
    assert!(matches!(
        alone.build_beside(media::MediaId(song.join("Media/Gone.wav").display().to_string())),
        Err(media::MediaError::NotFound { .. })
    ));
}

/// REAPER's cache alone isn't ours beside the file: ours is written from
/// it, the audio not read again; a stale one of ours is replaced.
#[test]
fn peaks_asked_for_beside_a_file_with_reaper_s_alone_are_written_from_them() {
    let folder = tempfile::tempdir().unwrap();
    file(folder.path());
    let reads = Arc::new(AtomicU32::new(0));
    store(folder.path(), &reads).build("Media/Tone.wav".into()).unwrap();
    let ours = folder.path().join("Media/Peaks/Tone.wav.sessionpeaks");
    let made = std::fs::read(&ours).unwrap();
    // Beside the file, as REAPER writes it when it has no peaks folder.
    std::fs::rename(&ours, folder.path().join("Media/Tone.wav.reapeaks")).unwrap();
    for stale in [false, true] {
        if stale {
            std::fs::write(&ours, b"not peaks").unwrap();
        }
        let built = store_again(folder.path()).build_beside("Media/Tone.wav".into()).unwrap();
        assert_eq!(
            built,
            Built::File {
                path: Some(ours.display().to_string())
            },
            "stale: {stale}"
        );
        assert_eq!(std::fs::read(&ours).unwrap(), made);
    }
}

#[test]
fn held_waveforms_reserve_only_their_pairs() {
    let dir = tempfile::tempdir().unwrap();
    file(dir.path());
    let store = store(dir.path(), &Arc::new(AtomicU32::new(0)));
    let id = media::MediaId("Media/Tone.wav".into());
    store.build(id.clone()).unwrap();
    let held = store.peaks(id).unwrap();
    for level in &held.levels {
        assert_eq!(level.pairs.reserved_bytes(), level.pairs.len() * size_of::<(i16, i16)>());
    }
}

#[test]
#[ignore = "set PEAK_SONG to a song with cached waveforms"]
fn waveform_bytes_per_song() {
    fn measure(dir: &Path, files: &mut usize, bytes: &mut usize, used: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                measure(&path, files, bytes, used);
            } else if path.extension().is_some_and(|e| e == "sessionpeaks") {
                let peaks = crate::ReaPeaks::read(&path).unwrap();
                *files += 1;
                for level in crate::peaks_of(&peaks).levels {
                    *bytes += level.pairs.reserved_bytes();
                    *used += level.pairs.len() * size_of::<(i16, i16)>();
                }
            }
        }
    }
    let (mut files, mut bytes, mut used) = (0, 0, 0);
    measure(
        Path::new(&std::env::var_os("PEAK_SONG").unwrap()),
        &mut files,
        &mut bytes,
        &mut used,
    );
    assert_ne!(files, 0);
    eprintln!("{files} files, {used} bytes of peaks, {bytes} bytes reserved");
}

#[test]
fn a_busy_transport_pauses_an_uncached_waveform_then_resumes_the_same_read() {
    let dir = tempfile::tempdir().unwrap();
    file(dir.path());
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(dir.path(), &reads);
    let cache = dir.path().join("Media/Peaks/Tone.wav.sessionpeaks");
    let id: media::MediaId = "Media/Tone.wav".into();
    let (paused, at_pause) = std::sync::mpsc::sync_channel(0);
    let (resume, stopped) = std::sync::mpsc::sync_channel(0);
    std::thread::scope(|scope| {
        let files = &store;
        let source = id.clone();
        let building = scope.spawn(move || {
            let mut steps = 0;
            files.build_when(source, || {
                steps += 1;
                if steps == 3 {
                    paused.send(()).unwrap();
                    return stopped.recv().is_ok();
                }
                true
            })
        });
        at_pause.recv().unwrap();
        assert_eq!(reads.load(Ordering::Relaxed), 1);
        assert!(!cache.exists());
        assert_eq!(store.version(), 0);
        resume.send(()).unwrap();
        assert!(matches!(building.join().unwrap(), Ok(Built::File { .. })));
    });
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert!(cache.is_file());
    close_to(
        &store.peaks(id.clone()).unwrap(),
        &MediaPeaks::of(&Decoded::new(RATE, RATE, signal())),
    );
    assert!(matches!(
        store_again(dir.path()).build_when(id, || panic!("cached waveform must not wait")),
        Ok(Built::Cache { .. })
    ));
}

#[test]
fn leaving_a_paused_song_does_not_publish_an_incomplete_cache() {
    let dir = tempfile::tempdir().unwrap();
    file(dir.path());
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(dir.path(), &reads);
    let mut steps = 0;
    assert!(
        store
            .build_when("Media/Tone.wav".into(), || {
                steps += 1;
                steps < 3
            })
            .is_err()
    );
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    assert!(!dir.path().join("Media/Peaks/Tone.wav.sessionpeaks").exists());
    assert_eq!(store.version(), 0);
}

#[test]
fn large_waveforms_stay_until_the_song_changes_then_reopen_from_disk() {
    let root = tempfile::tempdir().unwrap();
    file(root.path());
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(root.path(), &reads);
    let id = media::MediaId("Media/Tone.wav".into());
    store.build(id.clone()).unwrap();
    let first = store.peaks(id.clone()).unwrap();
    // Simulate an album's worth of peak pairs without allocating them.
    store.held.lock().unwrap().bytes = crate::CLOSED_BYTES + 1;
    store.set_folder(root.path().display().to_string());
    assert_eq!(store.build(id.clone()).unwrap(), Built::Held);
    store.set_folder("elsewhere".into());
    assert_eq!(Arc::strong_count(&first), 1);
    store.set_folder(root.path().display().to_string());
    assert!(matches!(store.build(id.clone()).unwrap(), Built::Cache { .. }));
    assert_eq!(store.peaks(id).unwrap(), first);
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn a_songs_folder_that_has_gone_isnt_made_again_for_its_peaks() {
    let root = tempfile::tempdir().unwrap();
    file(root.path());
    let song = root.path().join("Songs/River");
    let reads = Arc::new(AtomicU32::new(0));
    let store = store(&song, &reads);
    // A recording kept elsewhere is there though the song's drive isn't.
    let elsewhere = root.path().join("Media/Tone.wav").display().to_string();
    let _ = store.build(elsewhere.as_str().into());
    assert!(reads.load(Ordering::Relaxed) > 0, "it's read");
    assert!(!root.path().join("Songs").exists());
    std::fs::create_dir_all(&song).unwrap();
    let store = self::store(&song, &reads);
    let _ = store.build(elsewhere.as_str().into());
    assert!(song.join("Peaks").is_dir(), "kept once it's there");
}

#[test]
fn a_short_decode_never_publishes_partial_peaks() {
    struct Cut;
    impl media::Frames for Cut {
        fn channels(&self) -> usize {
            1
        }
        fn rate(&self) -> u32 {
            RATE
        }
        fn frames(&self) -> u64 {
            1024
        }
        fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
            if from != 0 {
                return 0;
            }
            into[..128].fill(0.75);
            128
        }
    }
    let folder = tempfile::tempdir().unwrap();
    file(folder.path());
    let fake = FakeMediaStore::new();
    fake.on_read(|_| Ok(Box::new(Cut)));
    let peaks = PeakFiles::new(Arc::new(fake));
    peaks.set_folder(folder.path().display().to_string());
    assert!(peaks.build("Media/Tone.wav".into()).is_err());
    assert!(peaks.peaks("Media/Tone.wav".into()).is_none());
    assert!(!folder.path().join("Media/Peaks/Tone.wav.sessionpeaks").exists());
}
