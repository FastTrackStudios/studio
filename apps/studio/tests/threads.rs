//! The golden multitrack's block time on 1, 2, 4 and 8 threads: the engine's
//! graph on 0, 1, 3 and 7 workers beside the real-time thread
//! (`studio_engine::Config::workers`). A measurement, run by hand:
//! `cargo test -p studio --features showcase --test threads -- --ignored --nocapture`.

#![cfg(feature = "showcase")]

use project::Project as _;
use studio_engine::{Config, Output};
use transport::{Transport as _, TransportAction};

const FRAMES: u32 = 512;
const RATE: u32 = 48_000;

/// The golden multitrack (`view_fixtures::golden`: the band, every item real
/// audio) in an offline engine on `workers`, its media in a fresh session.
fn golden(workers: usize, opens: &project::ProjectState) -> studio_engine::Engine {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: FRAMES,
        workers: Some(workers),
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let folder = tempfile::tempdir().unwrap().keep().join("Song");
    engine.new_session(&folder).unwrap();
    for file in view_fixtures::golden::files(opens) {
        let path = folder.join(&file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let samples = view_fixtures::golden::audio(&file).expect("a golden file the fixture makes");
        audio_files::write_wav_f32(&path, view_fixtures::golden::RATE, &[samples]).unwrap();
    }
    engine.project.execute_all(opens.building_actions()).unwrap();
    engine
}

/// `frames` frames from the start, as the WAV the engine renders.
fn play(engine: &studio_engine::Engine, frames: u64) -> Vec<u8> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_wav(frames).unwrap()
}

/// The WAV's samples (32-bit float, after its `data` chunk's header).
fn samples(wav: &[u8]) -> impl Iterator<Item = f32> + '_ {
    let data = wav.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
    wav[data..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The bits of every byte, as one number (FNV-1a).
fn print(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Played through, 512 frames a block, each count a fresh engine: the mean
/// time a block took against the block's 10.7 ms, and every count's render
/// the same.
#[test]
#[ignore = "a measurement: run by hand"]
fn golden_multitrack_block_time() {
    let opens = view_fixtures::golden::golden().project;
    let seconds = view_fixtures::golden::SECONDS;
    let blocks = (seconds * f64::from(RATE)) as u64 / u64::from(FRAMES);
    let frames = blocks * u64::from(FRAMES);
    let budget = f64::from(FRAMES) / f64::from(RATE) * 1e6;
    let mut report = format!(
        "the golden multitrack: {} tracks, {seconds}s in {blocks} blocks of {FRAMES}\n",
        opens.tracks.all().len()
    );
    let mut prints = Vec::new();
    for workers in [0, 1, 3, 7] {
        let engine = golden(workers, &opens);
        assert_eq!(engine.workers(), workers);
        // Once through first: files opened, streams warm.
        play(&engine, frames);
        let began = std::time::Instant::now();
        let wav = play(&engine, frames);
        let per_block = began.elapsed().as_secs_f64() * 1e6 / blocks as f64;
        assert!(samples(&wav).any(|sample| sample.abs() > 0.01), "the band is heard");
        report.push_str(&format!(
            "  {} threads ({workers} workers): {per_block:>7.1} µs a block, {:>4.1}% of {budget:.0} µs  (print {:x})\n",
            workers + 1,
            per_block / budget * 100.0,
            print(&wav)
        ));
        prints.push(print(&wav));
    }
    eprintln!("{report}");
    assert!(
        prints.windows(2).all(|pair| pair[0] == pair[1]),
        "every thread count renders the same:\n{report}"
    );
}
