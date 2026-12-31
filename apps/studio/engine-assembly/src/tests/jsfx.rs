//! A REAPER project's JSFX, hosted (`jsfx-host`): opened with its state
//! (its sliders, and the `@serialize` data REAPER keeps in the `<JS_SER`
//! block beside its `<JS` block), heard as its code plays it, and the same
//! after the session is saved and opened again.

use std::{path::Path, sync::Arc};

use effect_chains::Owner;
use effect_making::Hosting;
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
        sound: Box::new(move |instance, rate, _| sound.sound(instance, rate)),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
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
    hound::WavReader::new(std::io::Cursor::new(wav))
        .unwrap()
        .into_samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect()
}

/// A track of `Media/tone.wav`, its chain `chain` (REAPER's text of it),
/// its effects on (`FX 1`, as REAPER always writes it).
fn project(chain: &str) -> String {
    let item = "    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"Media/tone.wav\"\n      >\n    >\n";
    let chain = if chain.is_empty() {
        String::new()
    } else {
        format!("    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n{chain}\n    >\n")
    };
    format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n  SAMPLERATE 48000 0 0\n  <TRACK\n    NAME T\n    FX 1\n{chain}{item}  >\n>\n")
}

#[test]
fn a_projects_jsfx_plays_with_its_sliders_and_serialized_state_and_keeps_them_through_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(effects.join("test")).unwrap();
    std::fs::write(effects.join("test/level.jsfx"), LEVEL).unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    write_wav(
        &dir.path().join("Media/tone.wav"),
        &(0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>(),
    );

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
        let chain = engine
            .project
            .state()
            .effects
            .chain(Owner::Track(TrackId(1)))
            .cloned()
            .expect("the track's chain");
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

/// A script's slider turned here, another automated here, beside envelopes
/// of the track and the master (one timed in beats, playing an automation
/// item): written as a REAPER project and opened again, it sounds the same,
/// sample for sample, and nothing is left out.
#[test]
fn a_song_changed_here_sounds_the_same_after_a_reaper_round_trip() {
    use automation::{
        AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, Envelope, EnvelopeId, EnvelopeTime, Pool, PoolId, Target,
    };
    use curve::Point;
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(effects.join("test")).unwrap();
    std::fs::write(
        effects.join("test/level.jsfx"),
        LEVEL
            .replace("@init", "slider2:0<-24,24,0.1>Trim (dB)\n@init")
            .replace("slider1 / 20", "(slider1 + slider2) / 20"),
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    let tone: Vec<f32> = (0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect();
    write_wav(&dir.path().join("Media/tone.wav"), &tone);
    let js = "      BYPASS 0 0 0\n      <JS test/level \"\"\n        -6 0 - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - -\n      >\n      <JS_SER\n        AAAAPw==\n      >\n      FXID {1}";
    std::fs::write(dir.path().join("Level.RPP"), project(js)).unwrap();
    let first = engine(&effects);
    first.open(&dir.path().join("Level.RPP")).unwrap();
    let before = left(&first);
    let state = first.project.state();
    let block = state.effects.chain(Owner::Track(TrackId(1))).unwrap().lanes[0].blocks[0].clone();
    let slot = effect_chains::BlockId(block.id.parse().unwrap());
    let envelope = |id: u64, target: parameters::Address, points: &[(f64, f64)]| Envelope {
        points: points.iter().map(|(at, value)| Point::new(*at, *value)).collect(),
        ..Envelope::new(EnvelopeId(id), target)
    };
    let master = |parameter: &str| parameters::Address::new(parameters::Holder::Master, parameter);
    let volume = Envelope {
        time: EnvelopeTime::Beats,
        ..envelope(91, Target::Volume(TrackId(1)).address(), &[(0.0, 0.2), (2.0, 0.9)])
    };
    let slider = envelope(92, Target::Parameter { slot, index: 1 }.address(), &[(0.1, 0.4), (0.9, 0.55)]);
    let trim = envelope(93, master(parameters::strip::TRIM_VOLUME), &[(0.0, 1.0), (1.0, 0.5)]);
    let pool = Pool {
        id: PoolId(94),
        length: 1.0,
        points: vec![Point::new(0.0, 0.3), Point::new(1.0, 0.6)],
    };
    let item = AutomationItem::new(AutomationItemId(95), EnvelopeId(91), PoolId(94), 0.5, 1.0);
    let turned = effect_chains::EffectsAction {
        owner: Owner::Track(TrackId(1)),
        action: signal::ChainAction::SetBlockParameter {
            layer: signal::MAIN.into(),
            block: block.id.clone(),
            parameter: "0".into(),
            value: 0.8,
        },
    };
    let mut actions: Vec<project::ProjectAction> = vec![turned.into()];
    actions.extend([volume, slider, trim].map(|envelope| AutomationAction::AddEnvelope { envelope }.into()));
    actions.push(AutomationItemAction::AddPool { pool }.into());
    actions.push(AutomationItemAction::AddAutomationItem { item }.into());
    first.project.execute_all(actions).unwrap();
    let changed = left(&first);
    assert!(
        changed.iter().zip(&before).any(|(a, b)| (a - b).abs() > 0.05),
        "the changes are heard"
    );

    let exported = first
        .run(
            actions::Request::from_value(serde_json::from_value(serde_json::json!({"action": "project_export.export_project"})).unwrap())
                .unwrap(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(exported["not_written"], serde_json::json!([]));
    let file = exported["file"].as_str().unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.contains("<PARMENV 1 -24 24 0"), "the slider's own range:\n{text}");
    let again = engine(&effects);
    again.open(Path::new(file)).unwrap();
    let heard = left(&again);
    assert_eq!(heard.len(), changed.len());
    let worst = heard.iter().zip(&changed).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-5, "{worst:e} off after the round trip:\n{text}");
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
    write_wav(
        &dir.path().join("Media/tone.wav"),
        &(0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>(),
    );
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
        (
            left(&engine),
            engine
                .effects()
                .into_iter()
                .map(|report| format!("{:?}", report.status))
                .collect::<Vec<_>>(),
        )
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

/// A track of four channels (REAPER's NCHAN 4) runs its chain over all of
/// them, as REAPER does: a send from another track into its channels 3
/// and 4 reaches its JSFX's sidechain (pins 2 and 3, by REAPER's default),
/// the JSFX adding ten times that to its sound, and nothing else hears it.
#[test]
fn a_wide_tracks_chain_hears_what_is_sent_into_its_channels_3_and_4() {
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(effects.join("test")).unwrap();
    std::fs::write(
        effects.join("test/keyed.jsfx"),
        "desc:Test Keyed\nin_pin:left\nin_pin:right\nin_pin:key left\nin_pin:key right\nout_pin:left\nout_pin:right\n@init\next_nodenorm = 1;\n@sample\nspl0 = spl0 + 10 * spl2;\nspl1 = spl1 + 10 * spl3;\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    write_wav(
        &dir.path().join("Media/tone.wav"),
        &(0..48_000).map(|n| 0.1 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>(),
    );
    write_wav(
        &dir.path().join("Media/key.wav"),
        &(0..48_000).map(|n| 0.01 * (n as f32 * 0.003).sin()).collect::<Vec<f32>>(),
    );
    let item = |file: &str| {
        format!("    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"Media/{file}\"\n      >\n    >\n")
    };
    let js = "    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n      BYPASS 0 0 0\n      <JS test/keyed \"\"\n        - - - -\n      >\n      FXID {1}\n    >\n";
    let rpp = |wide: bool| {
        let (nchan, recv) = if wide {
            ("    NCHAN 4\n", "    AUXRECV 1 0 1 0 0 0 0 0 2 -1:U 0 -1 ''\n")
        } else {
            ("", "")
        };
        format!(
            "<REAPER_PROJECT 0.1 \"7.0\" 0\n  SAMPLERATE 48000 0 0\n  <TRACK\n    NAME Bus\n    FX 1\n{nchan}{recv}{js}{}  >\n  <TRACK\n    NAME Key\n    MAINSEND 0 0\n{}  >\n>\n",
            item("tone.wav"),
            item("key.wav")
        )
    };
    let render = |name: &str, wide: bool| {
        std::fs::write(dir.path().join(name), rpp(wide)).unwrap();
        let engine = engine(&effects);
        engine.open(&dir.path().join(name)).unwrap();
        left(&engine)
    };
    let keyed = render("Wide.RPP", true);
    let alone = render("Stereo.RPP", false);
    let tone = |n: usize| 0.1 * (n as f32 * 0.01).sin();
    let key = |n: usize| 0.01 * (n as f32 * 0.003).sin();
    let worst = |heard: &[f32], want: &dyn Fn(usize) -> f32| (1_000..40_000).map(|n| (heard[n] - want(n)).abs()).fold(0f32, f32::max);
    assert!(worst(&alone, &tone) < 1e-6, "a stereo track: its sound alone");
    assert!(
        worst(&keyed, &|n| tone(n) + 10.0 * key(n)) < 1e-5,
        "its sidechain heard channels 3 and 4: {}",
        worst(&keyed, &|n| tone(n) + 10.0 * key(n))
    );
}

/// An engine rendering offline runs the effects of a track nobody hears, as
/// REAPER renders every track: a render taps a stem with no master send,
/// and the source of a sidechain only that stem hears. Live play parks
/// them a second after they go quiet (`quiet`); a render running longer
/// than that lost them partway.
#[test]
fn an_offline_engine_runs_the_effects_of_a_track_nobody_hears() {
    let dir = tempfile::tempdir().unwrap();
    let effects = dir.path().join("Effects");
    std::fs::create_dir_all(effects.join("test")).unwrap();
    std::fs::write(effects.join("test/level.jsfx"), LEVEL).unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    write_wav(
        &dir.path().join("Media/tone.wav"),
        &(0..48_000).map(|n| 0.5 * (n as f32 * 0.01).sin()).collect::<Vec<f32>>(),
    );
    let js = "      BYPASS 0 0 0\n      <JS test/level \"\"\n        -6 -\n      >\n      FXID {1}";
    // Its master send off: nobody hears it.
    std::fs::write(
        dir.path().join("Unheard.RPP"),
        project(js).replace("    FX 1\n", "    FX 1\n    MAINSEND 0 0\n"),
    )
    .unwrap();
    let engine = engine(&effects);
    engine.open(&dir.path().join("Unheard.RPP")).unwrap();
    let unheard = || engine.mix.lock().unwrap().unheard.len();
    assert_eq!(unheard(), 1, "its level is on a track nobody hears");
    std::thread::sleep(crate::quiet::QUIET_AFTER + std::time::Duration::from_millis(500));
    assert!(engine.mix.lock().unwrap().parked_effects.is_empty(), "and runs on, a while after");
}
