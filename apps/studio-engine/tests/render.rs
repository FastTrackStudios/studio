//! Rendering: a whole-song master render is pinned to the bytes the
//! engine produced before the render service (so the reference set stays
//! as it is), and the render service's files hold what the engine plays.

use std::path::Path;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::ProjectAction;
use studio_engine::{Config, Engine, EngineAction, Output};
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;

fn offline() -> Engine {
    studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the wav");
    for s in samples {
        writer.write_sample(*s).expect("write");
    }
    writer.finalize().expect("finish the wav");
}

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// A small song in `dir`: a decaying 220 Hz tone on track 1 from 0.25 s,
/// a 330 Hz one on track 2 from 0.5 s at half volume panned left, and a
/// marker at 2 s (past the items: the song ends there).
fn small_song(dir: &Path) -> Engine {
    let tone = |hz: f64, seconds: f64| -> Vec<f32> {
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|n| {
                let t = n as f64 / f64::from(RATE);
                ((std::f64::consts::TAU * hz * t).sin() * (-2.0 * t).exp() * 0.5) as f32
            })
            .collect()
    };
    let engine = offline();
    for (id, name, hz, at) in [(1, "One", 220.0, 0.25), (2, "Two", 330.0, 0.5)] {
        let path = dir.join(format!("{name}.wav"));
        write(&path, &tone(hz, 1.2));
        run(&engine, ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }));
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), at, 1.2);
        run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    }
    run(&engine, ProjectAction::Mixer(MixerAction::SetVolume {
        id: StripId::Track(TrackId(2)),
        gain: 0.5,
    }));
    run(&engine, ProjectAction::Mixer(MixerAction::SetPan {
        id: StripId::Track(TrackId(2)),
        pan: -0.5,
    }));
    run(&engine, ProjectAction::Marker(marker::MarkerAction::AddMarker {
        marker: marker::Marker::new(marker::MarkId(1), 2.0, "Out"),
    }));
    engine
}

/// FNV-1a, 64-bit: a file's fingerprint.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// What `render_song_wav` gave for [`small_song`] before the render
/// service took it over (`rw/render-listen`'s first commit): its frames,
/// and its bytes' fingerprint.
const PINNED: (u64, u64) = (96_000, 0x8b49_c7d5_6241_3e4d);

#[test]
fn a_whole_song_master_render_is_the_bytes_it_always_was() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = small_song(dir.path());
    let (wav, frames) = engine.render_song_wav().expect("a render");
    eprintln!("pin: ({frames}, {:#x}), {} bytes", fnv(&wav), wav.len());
    assert_eq!((frames, fnv(&wav)), PINNED);
}
