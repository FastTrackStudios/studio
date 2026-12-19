//! The store reading a long WAV file while it plays: which files it
//! streams, and a window its reader thread fills holding exactly what
//! decoding the file whole gives.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use media::{MediaId, MediaStore, Shape};
use crate::{FileStore, Streaming};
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
        let x = (n.wrapping_mul(7_919) % 65_535) as i32 - 32_767;
        writer.write_sample(x << (bits - 16)).unwrap();
        writer.write_sample(-x << (bits - 16)).unwrap();
    }
    writer.finalize().unwrap();
}

/// Streaming from 2 s on, a small window.
fn store(folder: &Path) -> FileStore {
    let store = FileStore::new(SampleRate::constant(HZ)).streaming(Streaming {
        longer_than: 2 * u64::from(HZ),
        shape: Shape { head: 4_800, ring: 24_000, behind: 4_800 },
        rest: Duration::from_millis(1),
        waits: false,
    });
    store.set_folder(folder.display().to_string());
    store
}

/// [`store`] as an engine rendering offline has it: its windows wait.
fn offline_store(folder: &Path) -> FileStore {
    let store = FileStore::new(SampleRate::constant(HZ)).streaming(Streaming {
        longer_than: 2 * u64::from(HZ),
        shape: Shape { head: 4_800, ring: 24_000, behind: 4_800 },
        rest: Duration::from_millis(1),
        waits: true,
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
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.flac"), folder.path().join("tone.flac")).unwrap();
    let store = store(folder.path());
    assert!(store.stream("long.wav".into(), 0, media::Way::FORWARD).is_some());
    for name in ["short.wav", "other-rate.wav", "tone.flac", "missing.wav"] {
        assert!(store.stream(MediaId(name.into()), 0, media::Way::FORWARD).is_none(), "{name}");
    }
    assert!(FileStore::new(SampleRate::constant(HZ)).stream(MediaId(folder.path().join("long.wav").display().to_string()), 0, media::Way::FORWARD).is_none(), "a store not told to stream");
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
                assert_eq!(reading.sample(f, channel).to_bits(), whole.channel(channel)[f as usize].to_bits(), "frame {f}");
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
                assert_eq!(reading.sample(f, 0).to_bits(), whole.channel(0)[(f % frames) as usize].to_bits(), "position {f}");
            }
            assert!(reading.kept());
        }
    };
    let reversed = store.stream("long.wav".into(), 140_000, media::Way { reversed: true, looped: false }).unwrap();
    walk(&reversed, &[139_000, 120_000, 90_000, 50_000]);
    let looped = store.stream("long.wav".into(), 140_000, media::Way { reversed: false, looped: true }).unwrap();
    walk(&looped, &[143_000, 146_000, 150_000, 200_000]);
    assert_eq!(store.underruns(), 0);
}

#[test]
fn rendering_offline_a_read_waits_for_its_frames_and_gets_what_decoding_whole_gives() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    let whole = {
        let store = FileStore::new(SampleRate::constant(HZ));
        store.set_folder(folder.path().display().to_string());
        store.load("long.wav".into()).unwrap();
        store.audio("long.wav".into()).unwrap()
    };
    let streaming_store = store;
    let store = offline_store(folder.path());
    let window = store.stream("long.wav".into(), 0, media::Way::FORWARD).unwrap();
    assert!(window.waits());
    // Jumping about as a render of several spans would, wanting nothing
    // first: every read waits until its frames are there.
    for at in [100_000_u64, 0, 70_000, 4_000, 130_000, 50_000] {
        let reading = window.read_waiting(at, at + 1_024).expect("waited for");
        for f in at..at + 1_024 {
            for channel in 0..2 {
                assert_eq!(reading.sample(f, channel).to_bits(), whole.channel(channel)[f as usize].to_bits(), "frame {f}");
            }
        }
        assert!(reading.kept());
    }
    assert_eq!(store.underruns(), 0, "nothing missed");
    // Playing, a store's windows never wait.
    let playing = streaming_store(folder.path()).stream("long.wav".into(), 0, media::Way::FORWARD).unwrap();
    assert!(!playing.waits());
    let (offline, at) = (crate::Streaming::offline(SampleRate::constant(HZ)), crate::Streaming::at(SampleRate::constant(HZ)));
    assert!(offline.waits && !at.waits);
    assert_eq!(offline.shape, Shape::offline(HZ), "a small window: offline, a read waits for the reader");
    // A locate offline needs no landing: the read after it waits.
    let mut source = crate::stream::WavFrames::open(&folder.path().join("long.wav")).unwrap();
    window.land(&mut source, 120_000);
    let reading = window.read_waiting(120_000, 121_024).expect("waited for");
    assert_eq!(reading.sample(120_500, 1).to_bits(), whole.channel(1)[120_500].to_bits());
}

/// The engine rendering offline decoded every file whole: the Coco mix
/// (2,900 items over a hundred 15-minute files) came to 24 GB and ran a
/// 32 GB Mac out of memory. Rendered again and again, a long file is held
/// a window's worth at a time, never whole.
#[test]
fn rendering_offline_again_and_again_holds_a_window_of_a_long_file_never_all_of_it() {
    const SECONDS: u32 = 60;
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, SECONDS * HZ, 24);
    let store = offline_store(folder.path());
    let whole_bytes = (SECONDS * HZ) as usize * 2 * size_of::<f32>();
    let shape = Shape { head: 4_800, ring: 24_000, behind: 4_800 };
    // A waiting window holds its head and its ring (no landing), each
    // frame's samples.
    let window_bytes = (shape.head + shape.ring) as usize * 2 * size_of::<f32>();
    for render in 0..5 {
        let window = store.stream("long.wav".into(), 0, media::Way::FORWARD).unwrap();
        for at in (0..u64::from(SECONDS * HZ)).step_by(512) {
            assert!(window.read_waiting(at, at + 512).is_some(), "render {render}, frame {at}");
        }
        assert!(window.bytes() <= window_bytes, "render {render}: {} bytes held, a window is {window_bytes}", window.bytes());
        assert!(window.bytes() * 10 < whole_bytes, "a window is a small part of the file");
        assert!(store.audio("long.wav".into()).is_none(), "render {render}: never decoded whole");
        drop(window);
    }
    assert_eq!(store.underruns(), 0);
}
