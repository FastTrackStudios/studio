//! Each strip's levels through the assembly (`Engine::levels`): a full-scale
//! 1 kHz sine on a track whose fader is at -6 dB reads the level worked out
//! by hand on its meter and the master's (peak the gain, RMS the gain over
//! √2: the meter reads after the fader); a muted strip reads nothing; a
//! track the engine hasn't is `None`.

mod studio_parts;
use std::path::Path;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::ProjectAction;
use studio_engine::{Config, Engine, EngineAction, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// Track 1 holding a second of a full-scale 1 kHz sine (48 frames a cycle:
/// its crest falls on a frame), its fader at `gain`.
fn sine_track(dir: &Path, gain: f64) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("the offline output always opens");
    let path = dir.join("sine.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for n in 0..RATE {
        writer
            .write_sample((f64::from(n) / 48.0 * std::f64::consts::TAU).sin() as f32)
            .expect("write");
    }
    writer.finalize().expect("finish the wav");
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Sine"),
        }),
    );
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    run(
        &engine,
        ProjectAction::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(1)),
            gain,
        }),
    );
    engine
}

/// Play the first half second.
fn play(engine: &Engine) {
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_wav(24_000).unwrap();
}

#[test]
fn a_sine_at_minus_6_db_reads_its_level_on_its_strip_and_the_master() {
    let dir = tempfile::tempdir().expect("a folder");
    let gain = 10_f64.powf(-6.0 / 20.0);
    let engine = sine_track(dir.path(), gain);
    let levels = engine.levels();
    assert_eq!(levels.track(TrackId(1)), Some(mixer::Levels::default()), "at rest before it plays");
    play(&engine);
    // The fader's gain as it applies it (`mixer::Mix::of`, in f32).
    let g = mixer::Mix::of(gain, 0.0).left;
    let track = levels.track(TrackId(1)).expect("track 1 has a meter");
    for (side, peak, rms) in [
        ("left", track.peak_left, track.rms_left),
        ("right", track.peak_right, track.rms_right),
    ] {
        assert!((peak - g).abs() < 1e-6, "{side}: peak {peak} against {g}");
        assert!((rms - g / std::f32::consts::SQRT_2).abs() < 1e-5, "{side}: rms {rms}");
    }
    assert_eq!(track.clips, 0);
    let all = levels.levels();
    assert_eq!(all.tracks, [(TrackId(1), track)]);
    assert!(
        (all.master.peak_left - g).abs() < 1e-6,
        "the master hears the one track: {}",
        all.master.peak_left
    );
    assert_eq!(levels.track(TrackId(9)), None);
}

#[test]
fn a_muted_strip_reads_nothing_after_its_fader() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = sine_track(dir.path(), 1.0);
    run(
        &engine,
        ProjectAction::Mixer(MixerAction::SetMute {
            id: StripId::Track(TrackId(1)),
            muted: true,
        }),
    );
    play(&engine);
    let track = engine.levels().track(TrackId(1)).expect("a meter");
    assert_eq!((track.peak_left, track.rms_left), (0.0, 0.0));
    assert_eq!(engine.levels().master().peak_left, 0.0);
}
