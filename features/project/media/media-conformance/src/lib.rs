//! What every [`MediaStore`] promises. Each implementation runs them with
//! `media_conformance::suite!(<make one at a rate>)` in a test, where
//! making one takes the engine's rate in hertz. What every [`PeakStore`]
//! promises, with `media_conformance::suite!(peaks: <make one reading
//! through a media store>)`. The promises write the WAV
//! files they load into a folder of their own under the system's temporary
//! folder, and remove it.

use std::{
    f32::consts::TAU,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use std::sync::Arc;

use media::{Built, Decoded, FakeMediaStore, MediaError, MediaId, MediaPeaks, MediaStore, MediaStoreRef, PeakStore, Planar};

/// A folder of its own for one promise, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("media-conformance-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a temporary folder");
        Folder(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Ours, made above; failing to tidy up leaves a few small files.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Write `channels` (each as long as the first) as a WAV file.
fn write(path: &str, rate: u32, bits: u16, float: bool, channels: &[Vec<f32>]) {
    let spec = hound::WavSpec {
        channels: channels.len() as u16,
        sample_rate: rate,
        bits_per_sample: bits,
        sample_format: if float {
            hound::SampleFormat::Float
        } else {
            hound::SampleFormat::Int
        },
    };
    let mut writer = hound::WavWriter::create(Path::new(path), spec).expect("a file to write");
    for n in 0..channels[0].len() {
        for channel in channels {
            if float {
                writer.write_sample(channel[n]).expect("a sample");
            } else {
                writer
                    .write_sample((channel[n] * f32::from(1_u16 << (bits - 1))) as i32)
                    .expect("a sample");
            }
        }
    }
    writer.finalize().expect("a finished file");
}

fn ramp(frames: usize, scale: f32) -> Vec<f32> {
    (0..frames).map(|n| (n % 100) as f32 / 100.0 * scale).collect()
}

/// A float WAV at the engine's rate comes back sample for sample, with its shape.
pub fn a_float_wav_at_the_engine_rate_loads_sample_for_sample<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let channels = vec![ramp(1_000, 1.0), ramp(1_000, -0.5)];
    let id = MediaId(folder.path("stereo.wav"));
    write(&id.0, 48_000, 32, true, &channels);
    let info = store.load(id.clone()).expect("it loads");
    assert_eq!(
        (info.source_rate, info.rate, info.channels, info.frames),
        (48_000, 48_000, 2, 1_000)
    );
    let audio = store.audio(id).expect("loaded, so it's there");
    assert_eq!((audio.channel(0), audio.channel(1)), (&channels[0][..], &channels[1][..]));
}

/// An integer WAV is scaled so full scale is 1: a 16-bit sample `n` is `n / 32768`.
pub fn an_integer_wav_is_scaled_to_one<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let id = MediaId(folder.path("mono16.wav"));
    write(&id.0, 48_000, 16, false, &[vec![0.5, -0.25, -1.0, 0.0]]);
    assert_eq!(store.load(id.clone()).expect("it loads").channels, 1);
    assert_eq!(store.audio(id).unwrap().channel(0), [0.5, -0.25, -1.0, 0.0]);
}

/// A file at another rate is held at the engine's: as long in time, and the
/// same sound (a 1 kHz tone stays one, away from the very ends).
pub fn a_wav_at_another_rate_is_held_at_the_engine_rate<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let id = MediaId(folder.path("tone44.wav"));
    let tone = |n: usize, rate: f32| 0.5 * (TAU * 1_000.0 * n as f32 / rate).sin();
    write(&id.0, 44_100, 32, true, &[(0..44_100).map(|n| tone(n, 44_100.0)).collect()]);
    let info = store.load(id.clone()).expect("it loads");
    assert_eq!(
        (info.source_rate, info.rate, info.frames),
        (44_100, 48_000, 48_000),
        "one second at either rate"
    );
    let audio = store.audio(id).unwrap();
    let worst = (1_000..47_000)
        .map(|n| (audio.channel(0)[n] - tone(n, 48_000.0)).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-3, "the same tone, within {worst}");
}

/// A file of any length resamples, not only whole chunks: 20,000 frames at
/// 44.1 kHz is 21,769 at 48 kHz (rounded), the same tone. (The store's
/// resampler once refused a file whose last chunk ran out, leaving it silent.)
pub fn a_wav_of_any_length_at_another_rate_loads<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let id = MediaId(folder.path("short44.wav"));
    let tone = |n: usize, rate: f32| 0.5 * (TAU * 1_000.0 * n as f32 / rate).sin();
    write(&id.0, 44_100, 32, true, &[(0..20_000).map(|n| tone(n, 44_100.0)).collect()]);
    let info = store.load(id.clone()).expect("it loads");
    assert_eq!(info.frames, 21_769, "20,000 × 48,000 / 44,100, rounded");
    let audio = store.audio(id).unwrap();
    let worst = (1_000..20_000)
        .map(|n| (audio.channel(0)[n] - tone(n, 48_000.0)).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-3, "the same tone, within {worst}");
}

/// Loading again is free and gives the same media; nothing is there before it's loaded.
pub fn loading_again_gives_the_same_media<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let id = MediaId(folder.path("once.wav"));
    assert_eq!(store.audio(id.clone()), None, "not loaded yet");
    write(&id.0, 48_000, 32, true, &[ramp(10, 1.0)]);
    let first = store.load(id.clone()).expect("it loads");
    std::fs::remove_file(&id.0).expect("our file");
    assert_eq!(store.load(id.clone()), Ok(first), "held, not read again");
    assert_eq!(store.audio(id).unwrap().channel(0), ramp(10, 1.0));
}

/// A missing file is refused as not found; a file that isn't audio, as unreadable.
pub fn a_missing_or_broken_file_is_refused<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    let missing = MediaId(folder.path("nothing.wav"));
    assert_eq!(store.load(missing.clone()), Err(MediaError::NotFound { id: missing }));
    let broken = MediaId(folder.path("broken.wav"));
    std::fs::write(&broken.0, b"not a wav file").expect("our file");
    assert!(matches!(store.load(broken.clone()), Err(MediaError::Unreadable { id, .. }) if id == broken));
    assert_eq!(store.audio(broken), None);
}

/// A relative id is found in the folder the store was given.
pub fn a_relative_id_is_found_in_the_folder<S: MediaStore>(new: impl Fn(u32) -> S) {
    let (folder, store) = (Folder::new(), new(48_000));
    std::fs::create_dir_all(folder.0.join("Media")).expect("our folder");
    write(&folder.path("Media/kick.wav"), 48_000, 32, true, &[ramp(5, 1.0)]);
    let id = MediaId::from("Media/kick.wav");
    assert!(
        matches!(store.load(id.clone()), Err(MediaError::NotFound { .. })),
        "not in the current folder"
    );
    store.set_folder(folder.0.to_string_lossy().into_owned());
    assert_eq!(store.load(id).expect("found in the folder").frames, 5);
}

/// `read` gives the file's own frames at its own rate, as many as it has;
/// a store starts with no underruns.
pub fn reading_gives_the_files_own_frames<S: MediaStore>(new: impl Fn(u32) -> S) {
    let folder = Folder::new();
    let left = ramp(1_000, 0.5);
    write(&folder.path("a.wav"), 44_100, 32, true, &[left.clone(), ramp(1_000, -0.25)]);
    let store = new(48_000);
    assert_eq!(store.underruns(), 0);
    let mut frames = store.read(MediaId(folder.path("a.wav"))).expect("it reads");
    assert_eq!((frames.rate(), frames.channels(), frames.frames()), (44_100, 2, 1_000));
    let mut all = vec![0.0; 2 * 1_000];
    let mut at = 0;
    while at < 1_000 {
        let read = frames.read(at as u64, &mut all[2 * at..]);
        assert!(read > 0, "stopped at {at}");
        at += read;
    }
    assert!(all.iter().step_by(2).zip(&left).all(|(a, b)| a == b));
    assert!(matches!(
        store.read(MediaId(folder.path("none.wav"))),
        Err(MediaError::NotFound { .. })
    ));
}

/// A file that's here is here, one that isn't is offline (and isn't loaded).
pub fn a_missing_file_is_offline<S: MediaStore>(new: impl Fn(u32) -> S) {
    let folder = Folder::new();
    write(&folder.path("here.wav"), 48_000, 32, true, &[ramp(10, 0.5)]);
    let store = new(48_000);
    assert_eq!(store.availability(MediaId(folder.path("here.wav"))), media::Availability::Here);
    assert_eq!(store.availability(MediaId(folder.path("gone.wav"))), media::Availability::Offline);
    assert!(matches!(
        store.load(MediaId(folder.path("gone.wav"))),
        Err(MediaError::NotFound { .. })
    ));
}

/// A peak store's media: a file whose frames are a growing sine on the
/// left and a quarter on the right, 3 s at 48 kHz.
fn peak_media() -> (MediaStoreRef, Vec<Vec<f32>>) {
    let frames = 144_000;
    let left: Vec<f32> = (0..frames)
        .map(|n| (n as f32 / frames as f32) * (TAU * 440.0 * n as f32 / 48_000.0).sin())
        .collect();
    let channels = vec![left, vec![0.25; frames]];
    let fake = FakeMediaStore::new();
    let held = channels.clone();
    fake.on_read(move |_| {
        Ok(Box::new(Planar {
            rate: 48_000,
            channels: held.clone(),
        }))
    });
    (Arc::new(fake), channels)
}

/// No peaks until they're built; built, they're the file's min and max on
/// the ladder (within 16 bits), held, the version counted up once; built
/// again, nothing more.
pub fn a_files_peaks_are_built_once_and_held<S: PeakStore>(new: impl Fn(MediaStoreRef) -> S) {
    let folder = Folder::new();
    std::fs::write(folder.path("tone.wav"), [0u8; 64]).expect("the file");
    let (media, channels) = peak_media();
    let store = new(media);
    store.set_folder(folder.0.to_string_lossy().into_owned());
    let id = MediaId::from("tone.wav");
    assert!(store.peaks(id.clone()).is_none());
    let version = store.version();
    let built = store.build(id.clone()).expect("built");
    assert!(matches!(built, Built::File { .. } | Built::Cache { .. }), "{built:?}");
    assert_eq!(store.version(), version + 1);
    let peaks = store.peaks(id.clone()).expect("held");
    let expected = MediaPeaks::of(&Decoded::new(48_000, 48_000, channels));
    assert_eq!((peaks.rate, peaks.levels.len()), (expected.rate, expected.levels.len()));
    for (level, want) in peaks.levels.iter().zip(&expected.levels) {
        assert_eq!((level.samples_per_peak, level.count()), (want.samples_per_peak, want.count()));
        for (got, want) in level.pairs.iter().zip(want.pairs.iter()) {
            assert!(
                (got.0 - want.0).abs() <= 1.0 / 32_000.0 && (got.1 - want.1).abs() <= 1.0 / 32_000.0,
                "{got:?} against {want:?}"
            );
        }
    }
    assert_eq!(store.build(id).expect("held"), Built::Held);
    assert_eq!(store.version(), version + 1);
}

/// Asked for beside the file, held already or not, the answer is where they
/// are, and they're held once.
pub fn peaks_asked_for_beside_a_file_say_where_they_are<S: PeakStore>(new: impl Fn(MediaStoreRef) -> S) {
    let folder = Folder::new();
    std::fs::write(folder.path("tone.wav"), [0u8; 64]).expect("the file");
    let store = new(peak_media().0);
    let id = MediaId(folder.path("tone.wav"));
    store.build(id.clone()).expect("built");
    let version = store.version();
    let Built::File { path: Some(written) } = store.build_beside(id.clone()).expect("written") else {
        panic!("written now")
    };
    assert_eq!(store.build_beside(id).expect("there"), Built::Cache { path: written });
    assert_eq!(store.version(), version);
}

/// A file that isn't there has no peaks.
pub fn a_missing_file_has_no_peaks<S: PeakStore>(new: impl Fn(MediaStoreRef) -> S) {
    let folder = Folder::new();
    let store = new(peak_media().0);
    store.set_folder(folder.0.to_string_lossy().into_owned());
    assert!(matches!(store.build("gone.wav".into()), Err(MediaError::NotFound { .. })));
    assert!(store.peaks("gone.wav".into()).is_none());
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn(u32) -> impl MediaStore` (the engine's rate).
#[macro_export]
macro_rules! suite {
    (peaks: $new:expr) => {
        /// The peak store's promises (`media-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_files_peaks_are_built_once_and_held() {
                $crate::a_files_peaks_are_built_once_and_held($new);
            }

            #[test]
            fn peaks_asked_for_beside_a_file_say_where_they_are() {
                $crate::peaks_asked_for_beside_a_file_say_where_they_are($new);
            }

            #[test]
            fn a_missing_file_has_no_peaks() {
                $crate::a_missing_file_has_no_peaks($new);
            }
        }
    };
    ($new:expr) => {
        /// The media store's promises (`media-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_float_wav_at_the_engine_rate_loads_sample_for_sample() {
                $crate::a_float_wav_at_the_engine_rate_loads_sample_for_sample($new);
            }

            #[test]
            fn a_missing_file_is_offline() {
                $crate::a_missing_file_is_offline($new);
            }

            #[test]
            fn reading_gives_the_files_own_frames() {
                $crate::reading_gives_the_files_own_frames($new);
            }

            #[test]
            fn a_wav_of_any_length_at_another_rate_loads() {
                $crate::a_wav_of_any_length_at_another_rate_loads($new);
            }

            #[test]
            fn an_integer_wav_is_scaled_to_one() {
                $crate::an_integer_wav_is_scaled_to_one($new);
            }

            #[test]
            fn a_wav_at_another_rate_is_held_at_the_engine_rate() {
                $crate::a_wav_at_another_rate_is_held_at_the_engine_rate($new);
            }

            #[test]
            fn loading_again_gives_the_same_media() {
                $crate::loading_again_gives_the_same_media($new);
            }

            #[test]
            fn a_missing_or_broken_file_is_refused() {
                $crate::a_missing_or_broken_file_is_refused($new);
            }

            #[test]
            fn a_relative_id_is_found_in_the_folder() {
                $crate::a_relative_id_is_found_in_the_folder($new);
            }
        }
    };
}
