//! A REAPER project's JSFX, hosted (`jsfx-host`): opened with its state
//! (its sliders, and the `@serialize` data REAPER keeps in the `<JS_SER`
//! block beside its `<JS` block), heard as its code plays it, and the same
//! after the session is saved and opened again.

use std::{path::Path, sync::Arc};

use effect_making::Hosting;
use effect_chains::Owner;
use plugin_audio::PluginSound as _;
use project::Project as _;
use track::TrackId;

use super::studio_parts;
use crate::{Config, Engine, Output};

/// A level: its slider in dB, times what its `@serialize` keeps (`extra`),
/// which its `@init` leaves alone.
const LEVEL: &str = "desc:Test Level\nslider1:0<-60,12,0.1>Gain (dB)\nin_pin:left input\nin_pin:right input\nout_pin:left output\nout_pin:right output\n@init\next_nodenorm = 1;\n@serialize\nfile_var(0, extra);\n@slider\ngain = 10 ^ (slider1 / 20);\n@sample\nspl0 *= gain * extra;\nspl1 *= gain * extra;\n";

/// An engine hosting the JSFX in `effects` (an `Effects` folder), offline.
fn engine(effects: &Path) -> Engine {
    let host = jsfx_host::JsfxHost::new(vec![effects.to_path_buf()]);
    let sound = host.clone();
    let hosting = Hosting {
        host: Arc::new(host),
        sound: Box::new(move |instance, rate| sound.sound(instance, rate)),
        reloading: None,
        feed: None,
        catalog: None,
        late_answers: None,
    };
    studio_parts::start_hosting(
        Config {
            output: Output::Offline,
            block_frames: 512,
            ..Config::default()
        },
        Some(hosting),
    )
    .expect("the offline output always opens")
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}

/// The song's left side, rendered.
fn left(engine: &Engine) -> Vec<f32> {
    let (wav, _) = engine.render_song_wav().unwrap();
    hound::WavReader::new(std::io::Cursor::new(wav)).unwrap().into_samples::<f32>().step_by(2).map(Result::unwrap).collect()
}

/// A track of `Media/tone.wav`, its chain `chain` (REAPER's text of it),
/// its effects on (`FX 1`, as REAPER always writes it).
fn project(chain: &str) -> String {
    let item = "    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"Media/tone.wav\"\n      >\n    >\n";
    let chain = if chain.is_empty() { String::new() } else { format!("    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n{chain}\n    >\n") };
    format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n  SAMPLERATE 48000 0 0\n  <TRACK\n    NAME T\n    FX 1\n{chain}{item}  >\n>\n")
}

#[test]
fn a_projects_jsfx_plays_with_its_sliders_and_serialized_state_and_keeps_them_through_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(effects.join("test")).unwrap();
    std::fs::write(effects.join("test/level.jsfx"), LEVEL).unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    write_wav(&dir.path().join("Media/tone.wav"), &(0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>());

    // The track as it is without the JSFX, then with it at −6 dB and its
    // `extra` 0.5 (`AAAAPw==`: 0.5 as a 32-bit float, REAPER's base64).
    std::fs::write(dir.path().join("Dry.RPP"), project("")).unwrap();
    let js = "      BYPASS 0 0 0\n      <JS test/level \"\"\n        -6 - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - -\n      >\n      <JS_SER\n        AAAAPw==\n      >\n      FXID {1}";
    std::fs::write(dir.path().join("Level.RPP"), project(js)).unwrap();
    let dry = {
        let engine = engine(&effects);
        engine.open(&dir.path().join("Dry.RPP")).unwrap();
        left(&engine)
    };
    let factor = 10f64.powf(-6.0 / 20.0) * 0.5;
    let heard = |rendered: &[f32]| {
        assert_eq!(rendered.len(), dry.len());
        let off = |k: usize| (f64::from(rendered[k]) - f64::from(dry[k]) * factor).abs();
        let worst = (0..dry.len()).max_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(0);
        assert!(dry.iter().any(|sample| sample.abs() > 0.4), "the track sounds");
        assert!(
            off(worst) < 1e-6,
            "its slider and its @serialize data are heard: worst {:e} at frame {worst}, {} for {} dry",
            off(worst),
            rendered[worst],
            dry[worst]
        );
    };

    // Opened into a session (in the project's folder, its media beside
    // it): its state is the slot's, and it plays.
    let session = dir.path().to_path_buf();
    let first = engine(&effects);
    first.new_session(&session).unwrap();
    first.open(&dir.path().join("Level.RPP")).unwrap();
    let state_of = |engine: &Engine| {
        let chain = engine.project.state().effects.chain(Owner::Track(TrackId(1))).cloned().expect("the track's chain");
        let block = chain.lanes[0].blocks[0].clone();
        (block.kind.processor().to_string(), block.state)
    };
    let imported = state_of(&first);
    assert_eq!(imported.0, "js:test/level");
    heard(&left(&first));
    first.save().unwrap();

    // Opened again from the saved session: the same state, the same sound.
    let again = engine(&effects);
    again.open(&session).unwrap();
    assert_eq!(state_of(&again), imported);
    heard(&left(&again));
}

/// REAPER's ReaSynth and ReaSamplOmatic5000 (which a project's drum
/// triggers feed) are silent no-ops in Session, by choice: their track's
/// sound passes through as it is, and they're made, not reported missing.
#[test]
fn reapers_own_synth_and_sampler_are_silent_no_ops() {
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(&effects).unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    write_wav(&dir.path().join("Media/tone.wav"), &(0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>());
    std::fs::write(dir.path().join("Dry.RPP"), project("")).unwrap();
    let instruments = [
        "      BYPASS 0 0 0\n      <VST \"VSTi: ReaSamplOmatic5000 (Cockos)\" reasamplomatic.vst.dylib 0 \"\" 1920167789<56535472736F6D72656173616D706C6F> \"\"\n      >\n      FXID {1}",
        "      BYPASS 0 0 0\n      <VST \"VSTi: ReaSynth (Cockos)\" reasynth.vst.dylib 0 \"\" 1919251321<5653547265737972656173796E746800> \"\"\n      >\n      FXID {2}",
    ]
    .join("\n");
    std::fs::write(dir.path().join("Synths.RPP"), project(&instruments)).unwrap();
    let rendered = |file: &str| {
        let engine = engine(&effects);
        engine.open(&dir.path().join(file)).unwrap();
        (left(&engine), engine.effects().into_iter().map(|report| format!("{:?}", report.status)).collect::<Vec<_>>())
    };
    let (dry, _) = rendered("Dry.RPP");
    let (through, statuses) = rendered("Synths.RPP");
    assert_eq!(statuses, ["Ready { name: \"silent no-op\", latency: 0 }"; 2]);
    assert_eq!(through, dry, "the track's sound, as it is");
}

/// The silent no-op keeps the processor contract's promises.
mod silent {
    processor_conformance::suite!(crate::effects::SilentNoOp::new);
}
