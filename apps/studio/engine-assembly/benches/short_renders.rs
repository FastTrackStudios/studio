//! How long a short render of a few points takes in a large song (#2964):
//! `listen.render_points` as an agent asks for it, over 1, 5 and 20 tracks,
//! 5 and 12 seconds, early and late, beside the whole song's export. The
//! song is made up: every track has a recording of its own as long as the
//! song, cut into items. Each row ends with a sum of the files' bytes, so
//! two builds can be compared for the same sound.
//!
//! ```sh
//! cargo bench --profile release-fast -p studio-engine --bench short_renders -- --tracks 150 --song 240
//! ```
//!
//! `--playing` plays the song on the null device meanwhile, with a listener
//! on another device stood in for, and says what the renders did to the
//! device's blocks and to what that listener is sent (#2969). `--only early`,
//! `late` or `export` runs that part alone, in about a minute.

#[path = "../tests/studio_parts/mod.rs"]
mod studio_parts;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use benchmark_scenarios::{Scenario, Weight};
use item::{ItemAction, ItemId};
use project::{Project as _, ProjectAction};
use render::{Listening as _, Point, RenderPoints, Span};
use studio_engine::{Config, Engine, Output};
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

fn promote() {
    let period = Duration::from_nanos(u64::from(BLOCK) * 1_000_000_000 / u64::from(RATE));
    let _ = realtime_thread::promote_current(realtime_thread::Role::Audio, period, None);
}

/// A recording of its own for every track, as long as the song.
fn recording(folder: &Path, n: usize, seconds: f64) -> String {
    let path = folder.join(format!("take-{n}-{seconds}.wav"));
    if !path.exists() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("a WAV file");
        let step = (70.0 + 13.0 * n as f64) / f64::from(RATE);
        let (mut phase, mut seed) = (0.0_f64, 0x9e37_79b9_u32.wrapping_mul(n as u32 + 1));
        for k in 0..(seconds * f64::from(RATE)) as u64 {
            phase = (phase + step).fract();
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = f64::from(seed) / f64::from(u32::MAX) - 0.5;
            // A hit every half second, dying away.
            let level = (-6.0 * (k as f64 / f64::from(RATE)).rem_euclid(0.5)).exp();
            let sample = level * (0.25 * (phase * std::f64::consts::TAU).sin() + 0.05 * noise);
            writer.write_sample((sample * 8_388_607.0) as i32).expect("a sample");
        }
        writer.finalize().expect("the WAV file closed");
    }
    path.display().to_string()
}

/// The files' bytes as one number.
fn sum_of(files: &[PathBuf]) -> u64 {
    files.iter().fold(0xcbf2_9ce4_8422_2325, |sum, file| {
        let bytes = std::fs::read(file).expect("the file");
        bytes
            .iter()
            .fold(sum, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
    })
}

struct Args {
    tracks: usize,
    items: usize,
    processors: usize,
    seconds: f64,
    playing: bool,
    only: Option<String>,
}

fn args() -> Args {
    let mut a = Args {
        tracks: 150,
        items: 60,
        processors: 4,
        seconds: 240.0,
        playing: false,
        only: None,
    };
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == "--only" {
            a.only = words.next().cloned();
            continue;
        }
        let mut number = || words.next().and_then(|word| word.parse::<f64>().ok()).expect("a number");
        match word.as_str() {
            "--tracks" => a.tracks = number() as usize,
            "--items" => a.items = number() as usize,
            "--processors" => a.processors = number() as usize,
            "--song" => a.seconds = number(),
            "--playing" => a.playing = true,
            "--bench" => {}
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

/// A listener on another device, as far as this computer goes: the finished
/// mix read on an ordinary thread as `sound-link`'s home reads it, a packet
/// of 5 ms at a time, looked for twice a packet.
struct Listener {
    /// The longest it went without a packet since the last look, us.
    gap: AtomicU64,
    /// Gaps over 40 ms: what a phone's buffer may not span.
    gaps: AtomicU64,
    /// Frames gone before they were read.
    missed: AtomicU64,
    done: AtomicBool,
}

fn listen(engine: &Engine) -> Arc<Listener> {
    let listener = Arc::new(Listener {
        gap: AtomicU64::new(0),
        gaps: AtomicU64::new(0),
        missed: AtomicU64::new(0),
        done: AtomicBool::new(false),
    });
    let (mut reading, here) = (engine.outgoing.read(), listener.clone());
    std::thread::spawn(move || {
        let (mut last, mut due) = (Instant::now(), None);
        while !here.done.load(Ordering::Relaxed) {
            while let Some(taken) = reading.take(RATE as usize / 200) {
                let gap = last.elapsed().as_micros() as u64;
                last = Instant::now();
                here.gap.fetch_max(gap, Ordering::Relaxed);
                here.gaps.fetch_add(u64::from(gap > 40_000), Ordering::Relaxed);
                let missed = due.map_or(0, |due| taken.clock.saturating_sub(due));
                here.missed.fetch_add(missed, Ordering::Relaxed);
                due = Some(taken.clock + taken.samples.len() as u64 / 2);
            }
            std::thread::sleep(Duration::from_micros(2_500));
        }
    });
    listener
}

/// What the device's blocks did since the last look, and the listener.
fn blocks(engine: &Engine, listener: Option<&Listener>, what: &str) {
    if let Some(listener) = listener {
        println!(
            "  listener {what}: longest without sound {:.1} ms, over 40 ms {}, frames missed {}",
            listener.gap.swap(0, Ordering::Relaxed) as f64 / 1e3,
            listener.gaps.swap(0, Ordering::Relaxed),
            listener.missed.swap(0, Ordering::Relaxed),
        );
    }
    let Some(heard) = engine.device_heard() else { return };
    let times = heard.times().summary();
    println!(
        "  playback {what}: {} blocks, p50 {:.0} us, p99 {:.0} us, p99.9 {:.0} us, worst {:.0} us, missed {} in {}, latest wake {:.0} us, media short {}",
        times.blocks,
        times.p50_ns as f64 / 1e3,
        times.p99_ns as f64 / 1e3,
        times.p999_ns as f64 / 1e3,
        times.worst_ns as f64 / 1e3,
        times.missed,
        times.incidents,
        times.late_worst_ns as f64 / 1e3,
        engine.media_underruns(),
    );
    heard.times().reset();
}

fn main() {
    let a = args();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("short-renders");
    std::fs::create_dir_all(&folder).expect("the bench's folder");
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: BLOCK,
        on_audio_thread: Some(promote as fn()),
        realtime_workers: Some(true),
        capacity: 64 + a.tracks * (10 + a.processors),
        ..Config::default()
    })
    .expect("the engine starts on the null device");
    let (mut actions, layout) = Scenario {
        tracks: a.tracks,
        items_per_track: 0,
        processors: a.processors,
        weight: Weight::Medium,
        sends: 1,
        folder_size: 8,
        live: 0,
        live_instrument: None,
        seconds: a.seconds,
        folder_processors: 1,
        master_processors: 1,
    }
    .actions(&[]);
    let length = a.seconds / a.items as f64;
    let mut id = 1_000_000;
    for (t, track) in layout.tracks.iter().enumerate() {
        let source = recording(&folder, t, a.seconds);
        for n in 0..a.items {
            let at = n as f64 * length;
            let mut item = audio_item::AudioItem::new(source.clone()).item(ItemId(id), *track, at, length);
            item.offset = at;
            id += 1;
            actions.push(ProjectAction::Item(ItemAction::AddItem { item }));
        }
    }
    let started = Instant::now();
    engine.project.execute_all(actions).expect("the song builds");
    println!(
        "song: {} tracks, {} items, {} effects, {:.0} s; built in {:.1} s; {} threads here",
        layout.tracks.len() + layout.folders.len() + layout.returns.len(),
        a.items * a.tracks,
        layout.effects,
        a.seconds,
        started.elapsed().as_secs_f64(),
        std::thread::available_parallelism().map_or(0, |n| n.get()),
    );
    let listener = a.playing.then(|| listen(&engine));
    if a.playing {
        for action in [
            TransportAction::SetMetronome { on: false },
            TransportAction::SetLoopRange {
                start: 0.0,
                end: a.seconds,
            },
            TransportAction::SetLooping { on: true },
            TransportAction::Play,
        ] {
            engine.transport.execute(action).expect("the transport");
        }
        std::thread::sleep(Duration::from_secs(3));
        engine.device_heard().expect("the null device").times().reset();
        if let Some(listener) = &listener {
            listener.gap.store(0, Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_secs(10));
        blocks(&engine, listener.as_deref(), "alone");
    }
    let late = a.seconds - 30.0;
    let wanted = |part: &str| a.only.as_deref().is_none_or(|only| only == part);
    for (from, place) in [(10.0, "early"), (late, "late")] {
        if !wanted(place) {
            continue;
        }
        for seconds in [5.0, 12.0] {
            for count in [1, 5, 20] {
                // Neighbours and strangers: every seventh track.
                let points = (0..count).map(|n| Point::post_fader(layout.tracks[n * 7 % a.tracks])).collect();
                let started = Instant::now();
                let files = engine
                    .listening
                    .render_points(RenderPoints {
                        points,
                        span: Span::new(from, from + seconds),
                        folder: Some(folder.join("out").display().to_string()),
                        exact: true,
                        master: None,
                    })
                    .expect("the points");
                let took = started.elapsed().as_secs_f64();
                let files: Vec<PathBuf> = files.into_iter().map(|file| file.path.into()).collect();
                println!("{place} {seconds:>2} s {count:>2} points: {took:>6.2} s   {:016x}", sum_of(&files));
                if a.playing {
                    blocks(&engine, listener.as_deref(), "during it");
                }
            }
        }
    }
    if wanted("export") {
        let started = Instant::now();
        let request = render::RenderRequest {
            naming: render::Naming {
                folder: folder.join("export").display().to_string(),
                pattern: "whole".into(),
            },
            ..render::RenderRequest::default()
        };
        engine
            .listening
            .render_mix(render::RenderMix {
                change: Vec::new(),
                request,
                bypass_signal: false,
                exact: true,
                full: false,
            })
            .expect("the export");
        println!("the whole song exported: {:.2} s", started.elapsed().as_secs_f64());
        if a.playing {
            blocks(&engine, listener.as_deref(), "during it");
        }
    }
    if let Some(listener) = &listener {
        listener.done.store(true, Ordering::Relaxed);
    }
}
