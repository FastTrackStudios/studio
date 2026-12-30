//! The store reading a long WAV file while it plays: which files it
//! streams, and a window its reader thread fills holding exactly what
//! decoding the file whole gives.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use crate::{FileStore, Streaming};
use media::{Frames, MediaId, MediaStore, Shape};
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
        shape: Shape {
            head: 4_800,
            ring: 24_000,
            behind: 4_800,
        },
        rest: Duration::from_millis(1),
        waits: false,
        most_whole: 3 << 30,
    });
    store.set_folder(folder.display().to_string());
    store
}

/// [`store`] as an engine rendering offline has it: its windows wait.
fn offline_store(folder: &Path) -> FileStore {
    let store = FileStore::new(SampleRate::constant(HZ)).streaming(Streaming {
        longer_than: 2 * u64::from(HZ),
        shape: Shape {
            head: 4_800,
            ring: 24_000,
            behind: 4_800,
        },
        rest: Duration::from_millis(1),
        waits: true,
        most_whole: 3 << 30,
    });
    store.set_folder(folder.display().to_string());
    store
}

#[test]
fn resident_windows_skip_offline_and_release_their_pages_with_the_store() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    let budget = realtime_thread::resident::Budget::new(1 << 20);
    let open = |store: &FileStore| store.stream(MediaId("long.wav".into()), 0, media::Way::FORWARD).unwrap();
    let offline = offline_store(folder.path()).resident(budget.clone());
    let _offline = open(&offline);
    assert_eq!(budget.bytes(), 0);
    let live = store(folder.path()).resident(budget.clone());
    let window = open(&live);
    assert!(budget.bytes() <= 1 << 20);
    assert!(!window.waits());
    drop(window);
    drop(live);
    assert_eq!(budget.bytes(), 0);
}

#[test]
fn a_long_wav_at_any_rate_streams_and_anything_else_loads_whole() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("long.wav"), HZ, 3 * HZ, 24);
    write(&folder.path().join("short.wav"), HZ, HZ, 16);
    write(&folder.path().join("other-rate.wav"), 44_100, 3 * 44_100, 16);
    write(&folder.path().join("short-other-rate.wav"), 44_100, 44_100, 16);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.flac"),
        folder.path().join("tone.flac"),
    )
    .unwrap();
    let store = store(folder.path());
    for name in ["long.wav", "other-rate.wav"] {
        assert!(store.stream(MediaId(name.into()), 0, media::Way::FORWARD).is_some(), "{name}");
    }
    for name in ["short.wav", "short-other-rate.wav", "tone.flac", "missing.wav"] {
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
                assert_eq!(
                    reading.sample(f, channel).to_bits(),
                    whole.channel(channel)[f as usize].to_bits(),
                    "frame {f}"
                );
            }
        }
        assert!(reading.kept());
    }
    assert_eq!(store.underruns(), 0, "nothing missed");
    // Playing, a store's windows never wait.
    let playing = streaming_store(folder.path())
        .stream("long.wav".into(), 0, media::Way::FORWARD)
        .unwrap();
    assert!(!playing.waits());
    let (offline, at) = (
        crate::Streaming::offline(SampleRate::constant(HZ)),
        crate::Streaming::at(SampleRate::constant(HZ)),
    );
    assert!(offline.waits && !at.waits);
    assert_eq!(
        offline.shape,
        Shape::offline(HZ),
        "a small window: offline, a read waits for the reader"
    );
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
    let shape = Shape {
        head: 4_800,
        ring: 24_000,
        behind: 4_800,
    };
    // A waiting window holds its head and its ring (no landing), each
    // frame's samples.
    let window_bytes = (shape.head + shape.ring) as usize * 2 * size_of::<f32>();
    for render in 0..5 {
        let window = store.stream("long.wav".into(), 0, media::Way::FORWARD).unwrap();
        for at in (0..u64::from(SECONDS * HZ)).step_by(512) {
            assert!(window.read_waiting(at, at + 512).is_some(), "render {render}, frame {at}");
        }
        assert!(
            window.bytes() <= window_bytes,
            "render {render}: {} bytes held, a window is {window_bytes}",
            window.bytes()
        );
        assert!(window.bytes() * 10 < whole_bytes, "a window is a small part of the file");
        assert!(store.audio("long.wav".into()).is_none(), "render {render}: never decoded whole");
        drop(window);
    }
    assert_eq!(store.underruns(), 0);
}

/// Let go once, for good.
type Go = std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

/// Frames whose reads, after the window's head, wait until let go: a pass
/// of the reader held in the middle of a read.
struct Held {
    reading: std::sync::mpsc::Sender<()>,
    go: Go,
    opened: bool,
}

impl media::Frames for Held {
    fn channels(&self) -> usize {
        1
    }

    fn rate(&self) -> u32 {
        HZ
    }

    fn frames(&self) -> u64 {
        u64::from(60 * HZ)
    }

    fn read(&mut self, _from: u64, into: &mut [f32]) -> usize {
        if self.opened {
            // Ignored: the test may have stopped listening.
            let _ = self.reading.send(());
            let (gone, wake) = &*self.go;
            drop(wake.wait_while(gone.lock().unwrap(), |gone| !*gone).unwrap());
        }
        self.opened = true;
        into.fill(0.0);
        into.len()
    }
}

/// Opening the Coco mix gave each of ten drum tracks a window, and each
/// waited a second for the reader's lock: a pass held it through every
/// read, and took it again straight after. A window is given to the
/// reader while a pass is still reading.
#[test]
fn a_window_is_given_to_the_reader_while_it_is_reading() {
    let reader = crate::stream::Reader::start(Duration::from_millis(1)).unwrap();
    let (reading, read) = std::sync::mpsc::channel();
    let go = Go::default();
    let shape = Shape {
        head: 4_800,
        ring: 24_000,
        behind: 4_800,
    };
    let open = |reading: std::sync::mpsc::Sender<()>| {
        let mut source = Held {
            reading,
            go: go.clone(),
            opened: false,
        };
        let info = media::MediaInfo {
            source_rate: HZ,
            rate: HZ,
            channels: 1,
            frames: source.frames(),
        };
        let window = std::sync::Arc::new(media::Window::open(info, &mut source, 0, shape));
        (window, Box::new(source))
    };
    let (first, source) = open(reading.clone());
    reader.add(first.clone(), source);
    read.recv().expect("the reader reads the first window");
    // The pass is held in that read until `go`.
    let (second, source) = open(reading);
    let (given, added) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            reader.add(second.clone(), source);
            given.send(()).unwrap();
        });
        let waited = added.recv_timeout(Duration::from_secs(10));
        // Let every read after go, so the reader (and a stuck `add`) finish.
        drop(read);
        *go.0.lock().unwrap() = true;
        go.1.notify_all();
        assert!(waited.is_ok(), "giving a window waited for the reader's read");
    });
    assert_eq!(reader.held().0, 2, "both windows read");
    drop((first, second));
}

#[test]
fn a_wav_at_another_rate_streams_what_decoding_it_whole_and_resampling_gives() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("cd.wav"), 44_100, 3 * 44_100, 16);
    let store = store(folder.path());
    let window = store.stream("cd.wav".into(), 1_000, media::Way::FORWARD).unwrap();
    store.load("cd.wav".into()).unwrap();
    let whole = store.audio("cd.wav".into()).unwrap();
    assert_eq!(window.info(), whole.info, "its own rate, the engine's, and as many frames");
    assert_eq!(window.info().source_rate, 44_100);
    let frames = whole.info.frames;
    for at in (1_000..frames - 256).step_by(4_000) {
        window.want(at);
        let deadline = Instant::now() + Duration::from_secs(5);
        let reading = loop {
            if let Some(reading) = window.read(at, at + 2_000) {
                break reading;
            }
            assert!(Instant::now() < deadline, "the reader never reached {at}");
            std::thread::sleep(Duration::from_millis(1));
        };
        for f in at..(at + 2_000).min(frames) {
            for channel in 0..2 {
                assert_eq!(
                    reading.sample(f, channel).to_bits(),
                    whole.channel(channel)[f as usize].to_bits(),
                    "frame {f}"
                );
            }
        }
    }
}

/// A recording at 44.1 kHz in an engine at 48: a jump lands on its frames
/// at the engine's rate, not its own.
#[test]
fn a_jump_in_a_wav_at_another_rate_lands_on_what_plays_there() {
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("cd.wav"), 44_100, 3 * 44_100, 16);
    let store = store(folder.path());
    let window = store.stream("cd.wav".into(), 0, media::Way::FORWARD).unwrap();
    store.load("cd.wav".into()).unwrap();
    let whole = store.audio("cd.wav".into()).unwrap();
    // At its own rate, its frames are others: none of them land.
    let mut own = store.read("cd.wav".into()).unwrap();
    window.land_loop(own.as_mut(), 100_000);
    assert!(!window.loops_from(100_000));
    let mut file = window.file().expect("its file");
    window.land_loop(file.as_mut(), 100_000);
    assert!(window.loops_from(100_000));
    let reading = window.read(100_000, 101_000).expect("landed");
    for f in 100_000..101_000 {
        assert_eq!(reading.sample(f, 1).to_bits(), whole.channel(1)[f as usize].to_bits(), "frame {f}");
    }
}

#[test]
fn short_takes_match_the_source_across_blocks_and_a_partial_last_block() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("short.wav");
    write(&path, HZ, 30_001, 24);
    let (rate, channels) = crate::read_wav(&path).unwrap();
    assert_eq!(rate, HZ);
    assert_eq!(channels.len(), 2);
    let reference = hound::WavReader::open(&path).unwrap();
    let mut samples = reference.into_samples::<i32>();
    for frame in 0..30_001 {
        for channel in &channels {
            assert_eq!(channel.len(), 30_001);
            let want = samples.next().unwrap().unwrap() as f32 / 8_388_608.;
            assert_eq!(channel[frame].to_bits(), want.to_bits());
        }
    }
    assert!(samples.next().is_none());
}

#[test]
#[ignore = "set TAKE_FOLDER to a folder containing WAV recordings"]
fn resident_take_loads() {
    let folder = std::env::var_os("TAKE_FOLDER").unwrap();
    let mut paths = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("wav")))
        .filter(|p| {
            let reader = audio_files::wave::Reader::open(p).unwrap();
            reader.duration() < 30 * u64::from(reader.spec().sample_rate)
        })
        .collect::<Vec<_>>();
    paths.sort();
    assert!(!paths.is_empty());
    let start = Instant::now();
    let mut bytes = 0;
    let mut sum = 0.;
    for path in &paths {
        for channel in crate::read_wav(path).unwrap().1 {
            bytes += std::mem::size_of_val(channel.as_slice());
            sum += channel.iter().map(|&s| f64::from(s)).sum::<f64>();
        }
    }
    eprintln!("{} files, {bytes} bytes, sum {sum}, {:?}", paths.len(), start.elapsed());
}

/// Sparse PCM keeps the fixture small. This measures opening and landing
/// all the windows, not disk throughput or opening a document in a window.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "release measurement on a filesystem supporting sparse files"]
fn sixty_four_hours_at_another_rate() {
    use std::io::{Seek, SeekFrom, Write};
    let folder = tempfile::tempdir().unwrap();
    let ids: Vec<_> = (0..64)
        .map(|n| {
            let name = format!("source-{n}.wav");
            let path = folder.path().join(&name);
            write(&path, 44_100, 256, 16);
            let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
            let bytes: u32 = 44_100 * 3600 * 4;
            file.set_len(u64::from(bytes) + 44).unwrap();
            for (offset, size) in [(4, bytes + 36), (40, bytes)] {
                file.seek(SeekFrom::Start(offset)).unwrap();
                file.write_all(&size.to_le_bytes()).unwrap();
            }
            MediaId(name)
        })
        .collect();
    let rate = SampleRate::constant(HZ);
    let started = Instant::now();
    let store = FileStore::new(rate).streaming(Streaming::at(rate));
    store.set_folder(folder.path().display().to_string());
    let windows: Vec<_> = ids
        .into_iter()
        .map(|id| store.stream(id, 0, media::Way::FORWARD).unwrap())
        .collect();
    assert!(windows.iter().all(|w| w.read(0, 256).is_some()));
    let open = started.elapsed();
    let start = Instant::now();
    let at = 48_000 * 1_801;
    for window in &windows {
        window.land(window.file().unwrap().as_mut(), at);
    }
    assert!(windows.iter().all(|w| w.ready_to_land(at)));
    let locate = start.elapsed();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kib: usize = status
        .lines()
        .find(|line| line.starts_with("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    eprintln!(
        "open={open:?} locate={locate:?} peak KiB={kib} windows and bytes={:?}",
        store.streamed()
    );
    assert!(open < Duration::from_secs(1));
    assert!(kib * 1024 < 500_000_000);
    assert!(locate < Duration::from_millis(50));
}

#[test]
fn playback_and_render_select_their_own_filter_for_the_head_landing_and_load() {
    use crate::Quality;
    let folder = tempfile::tempdir().unwrap();
    write(&folder.path().join("rate.wav"), 44_100, 3 * 44_100, 16);
    let mut results = Vec::new();
    for waits in [false, true] {
        let rate = SampleRate::constant(HZ);
        let store = FileStore::new(rate).qualities(Quality::Fast, Quality::Best).streaming(Streaming {
            waits,
            longer_than: 1,
            ..Streaming::at(rate)
        });
        store.set_folder(folder.path().display().to_string());
        let id = MediaId("rate.wav".into());
        let window = store.stream(id.clone(), 0, media::Way::FORWARD).unwrap();
        store.load(id.clone()).unwrap();
        let whole = store.audio(id).unwrap();
        let mut file = window.file().unwrap();
        let mut block = [0.0; 512];
        assert_eq!(file.read(100_000, &mut block), 256);
        let head = window.read(0, 256).unwrap();
        for n in 0..256 {
            assert_eq!(head.sample(n as u64, 0), whole.channel(0)[n]);
            assert_eq!(block[2 * n], whole.channel(0)[100_000 + n]);
        }
        results.push(block);
    }
    assert_ne!(results[0], results[1]);
}
