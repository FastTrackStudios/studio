//! The store reading a long WAV file while it plays: which files it
//! streams, and a window its reader thread fills holding exactly what
//! decoding the file whole gives.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use media::{MediaId, MediaStore, Shape};
use media_store::{FileStore, Streaming};
use time::SampleRate;

const HZ: u32 = 48_000;

fn write(path: &Path, rate: u32, frames: u32, bits: u16) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: bits,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        let x = ((n * 7_919) % 65_535) as i32 - 32_767;
        writer.write_sample(x << (bits - 16)).unwrap();
        writer.write_sample(-x << (bits - 16)).unwrap();
    }
    writer.finalize().unwrap();
}

/// Streaming from 2 s on, a small window.
fn store(folder: &Path) -> FileStore {
    let store = FileStore::new(SampleRate::constant(HZ)).streaming(Streaming {
        longer_than: 2 * u64::from(HZ),
        shape: Shape {
            head: 4_800,
            ring: 24_000,
            behind: 4_800,
        },
        rest: Duration::from_millis(1),
    });
    store.set_folder(folder.display().to_string());
    store
}

#[test]
fn a_long_wav_at_the_engines_rate_streams_and_anything_else_loads_whole() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    write(&folder.path().join("short.wav"), HZ, HZ, 16);
    write(&folder.path().join("other-rate.wav"), 44_100, 3 * 44_100, 16);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.flac"),
        folder.path().join("tone.flac"),
    )
    .unwrap();
    let store = store(folder.path());
    assert!(store.stream("long.wav".into(), 0, media::Way::FORWARD).is_some());
    for name in ["short.wav", "other-rate.wav", "tone.flac", "missing.wav"] {
        assert!(store.stream(MediaId(name.into()), 0, media::Way::FORWARD).is_none(), "{name}");
    }
    assert!(
        FileStore::new(SampleRate::constant(HZ))
            .stream(
                MediaId(folder.path().join("long.wav").display().to_string()),
                0,
                media::Way::FORWARD
            )
            .is_none(),
        "a store not told to stream"
    );
}

#[test]
fn the_reader_fills_a_window_with_what_decoding_whole_gives() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    let store = store(folder.path());
    store.load("long.wav".into()).unwrap();
    let whole = store.audio("long.wav".into()).unwrap();
    let window = store.stream("long.wav".into(), 1_000, media::Way::FORWARD).unwrap();
    assert_eq!(window.info(), whole.info);
    // Walk it as a player would, waiting for the reader where it isn't yet.
    for at in (1_000..3 * u64::from(HZ) - 256).step_by(4_000) {
        window.want(at);
        let deadline = Instant::now() + Duration::from_secs(5);
        let reading = loop {
            if let Some(reading) = window.read(at, at + 2_000) {
                break reading;
            }
            assert!(Instant::now() < deadline, "the reader never reached {at}");
            std::thread::sleep(Duration::from_millis(1));
        };
        for f in at..(at + 2_000).min(3 * u64::from(HZ)) {
            for channel in 0..2 {
                assert_eq!(
                    reading.sample(f, channel).to_bits(),
                    whole.channel(channel)[f as usize].to_bits(),
                    "frame {f}"
                );
            }
        }
        assert!(reading.kept());
    }
    assert_eq!(store.underruns(), 0);
    window.missed();
    assert_eq!(store.underruns(), 1);
    // Let go of, its underruns still count.
    drop(window);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(store.underruns(), 1);
}

#[test]
fn the_reader_fills_a_reversed_and_a_looped_window_the_way_they_play() {
    // Reversed from frame 140,000 down; looped from 140,000 on across the
    // file's end (144,000 frames) into its start again: positions past the
    // end are its frames modulo its length.
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    let store = store(folder.path());
    store.load("long.wav".into()).unwrap();
    let whole = store.audio("long.wav".into()).unwrap();
    let frames = 3 * u64::from(HZ);
    // Each walked as its player would: wanting a frame, then reading the
    // 1,000 frames ahead of it the way it plays (below it reversed).
    let walk = |window: &media::Window, spots: &[u64]| {
        let down = window.way().reversed;
        for &at in spots {
            let (from, until) = if down { (at - 1_000, at + 1) } else { (at, at + 1_001) };
            window.want(at);
            let deadline = Instant::now() + Duration::from_secs(5);
            let reading = loop {
                if let Some(reading) = window.read(from, until) {
                    break reading;
                }
                assert!(Instant::now() < deadline, "the reader never reached {at}: {window:?}");
                std::thread::sleep(Duration::from_millis(1));
            };
            for f in from..until {
                assert_eq!(
                    reading.sample(f, 0).to_bits(),
                    whole.channel(0)[(f % frames) as usize].to_bits(),
                    "position {f}"
                );
            }
            assert!(reading.kept());
        }
    };
    let reversed = store
        .stream(
            "long.wav".into(),
            140_000,
            media::Way {
                reversed: true,
                looped: false,
            },
        )
        .unwrap();
    walk(&reversed, &[139_000, 120_000, 90_000, 50_000]);
    let looped = store
        .stream(
            "long.wav".into(),
            140_000,
            media::Way {
                reversed: false,
                looped: true,
            },
        )
        .unwrap();
    walk(&looped, &[143_000, 146_000, 150_000, 200_000]);
    assert_eq!(store.underruns(), 0);
}
