//! Live taps through the engine, by the `listen.*` names: a point copied out
//! of playback while the song plays and measured over its last seconds.
//! A tap after the fader of a strip at -6 dB playing a full-scale 1 kHz sine
//! reads the level worked out by hand; opening and closing taps while it
//! plays changes nothing heard, sample for sample, and allocates nothing
//! where the song is rendered; a tap no one reads keeps only its last
//! seconds and counts what it wrote over.

use super::studio_parts;

use std::path::Path;

use crate::{Config, Engine, EngineAction, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::ProjectAction;
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;
const BLOCK: u32 = 480;

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// Track 1 holding four seconds of a full-scale 1 kHz sine (48 frames a
/// cycle: its crest falls on a frame), its fader at -6 dB, playing.
fn sine_track(dir: &Path) -> Engine {
    sine_with_guard(dir, None)
}

fn sine_with_guard(dir: &Path, buffer_guard: Option<crate::BufferGuard>) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        buffer_guard,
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
    for n in 0..4 * RATE {
        writer
            .write_sample((f64::from(n) / 48.0 * std::f64::consts::TAU).sin() as f32)
            .expect("write");
    }
    writer.finalize().expect("finish the wav");
    let project = |action: ProjectAction| engine.execute(EngineAction::Project(action)).expect("a project action");
    project(ProjectAction::Track(TrackAction::AddTrack {
        track: Track::new(TrackId(1), "Sine"),
    }));
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 4.0);
    project(ProjectAction::Item(ItemAction::AddItem { item }));
    project(ProjectAction::Mixer(MixerAction::SetVolume {
        id: StripId::Track(TrackId(1)),
        gain: 10_f64.powf(-6.0 / 20.0),
    }));
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    // Its media in (loaded in the background), as a session is before it plays.
    engine.wait_for_media();
    engine
}

fn post_fader() -> Value {
    json!({"track": 1, "at": "post_fader"})
}

#[test]
fn a_tap_after_the_fader_of_a_strip_at_minus_6_db_reads_the_level_worked_out_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    run(&engine, "listen.open_live_tap", json!({"point": post_fader(), "keep_s": 2.0})).unwrap();
    engine.render_wav(u64::from(RATE)).unwrap();
    let read = run(&engine, "listen.read_live_taps", json!({"seconds": 0.5})).unwrap().unwrap();
    let [reading] = read.as_array().expect("a list").as_slice() else {
        panic!("{read}")
    };
    // By hand: the sine at gain g on both sides (centred, the balance law's
    // 1 a side): its mean square g²/2, so RMS 20·log10(g/√2); its crest g.
    let gain = 10_f64.powf(-6.0 / 20.0);
    let rms = 20.0 * (gain / 2_f64.sqrt()).log10();
    let figures = &reading["figures"];
    assert!((figures["rms_dbfs"].as_f64().unwrap() - rms).abs() < 1e-3, "{figures}");
    assert!(
        (figures["crest_db"].as_f64().unwrap() - 20.0 * 2_f64.sqrt().log10()).abs() < 0.1,
        "{figures}"
    );
    assert!(
        (figures["correlation"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "the same on both sides"
    );
    assert_eq!(reading["seconds"], json!(0.5));
    let state = &reading["state"];
    assert_eq!(state["receiving"], json!(true));
    assert!((state["heard_s"].as_f64().unwrap() - 1.0).abs() < 0.02, "{state}");
    assert_eq!(state["dropped_blocks"], json!(0));
}

#[test]
fn opening_and_closing_taps_while_it_plays_changes_nothing_heard_and_allocates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let plain = sine_track(dir.path());
    let tapped = sine_track(dir.path());
    let points = [
        post_fader(),
        json!({"track": 1, "at": "pre_fx"}),
        json!({"track": 1, "at": "input"}),
        json!({"track": 1, "at": "post_fx"}),
    ];
    let (mut heard, mut tapped_heard) = (Vec::with_capacity(2 * BLOCK as usize), Vec::with_capacity(2 * BLOCK as usize));
    for block in 0..40 {
        // Between blocks, as a front end would: one opens, later it closes.
        if block % 5 == 1 {
            let point = &points[(block / 5) % points.len()];
            run(&tapped, "listen.open_live_tap", json!({"point": point, "keep_s": 1.0})).unwrap();
        }
        if block % 5 == 4 {
            let point = &points[(block / 5) % points.len()];
            run(&tapped, "listen.close_live_tap", json!({"point": point})).unwrap();
        }
        heard.clear();
        tapped_heard.clear();
        plain.render_into(u64::from(BLOCK), &mut heard).unwrap();
        // Where the tap goes in (or out) is this block: nothing allocated.
        architect::rt::assert_no_alloc(|| tapped.render_into(u64::from(BLOCK), &mut tapped_heard).unwrap());
        assert_eq!(heard, tapped_heard, "block {block}: the same, sample for sample");
    }
}

#[test]
fn a_tap_no_one_reads_keeps_its_last_seconds_and_counts_what_it_wrote_over() {
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    run(&engine, "listen.open_live_tap", json!({"point": post_fader(), "keep_s": 1.0})).unwrap();
    // Three seconds and no reader: the ring went round twice.
    engine.render_wav(3 * u64::from(RATE)).unwrap();
    let read = run(&engine, "listen.read_live_taps", json!({"point": post_fader(), "seconds": 5.0}))
        .unwrap()
        .unwrap();
    let reading = &read[0];
    assert_eq!(reading["seconds"], json!(1.0), "what it keeps, the newest");
    let dropped = reading["state"]["dropped_blocks"].as_u64().unwrap();
    assert_eq!(
        dropped,
        2 * u64::from(RATE / BLOCK),
        "the blocks of the second and third seconds wrote over unread frames"
    );
    // Closed, it reads nothing; a track the song hasn't can't be tapped.
    assert_eq!(
        run(&engine, "listen.close_live_tap", json!({"point": post_fader()})).unwrap(),
        Some(json!(true))
    );
    assert_eq!(run(&engine, "listen.read_live_taps", json!({})).unwrap(), Some(json!([])));
    assert!(run(&engine, "listen.open_live_tap", json!({"point": {"track": 9, "at": "post_fader"}})).is_err());
}

/// The trim is heard before the chain: a tap at the input hears the sine as
/// it plays, one before the effects hears it trimmed, one after the fader
/// hears the trim and the fader both. Set while playing (the trim's node
/// joins the graph then), by its action's name, as an agent would.
#[test]
fn trim_is_applied_before_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    run(&engine, "mixer.set_trim", json!({"id": 1, "db": -12.0})).unwrap();
    let points = [
        json!({"track": 1, "at": "input"}),
        json!({"track": 1, "at": "pre_fx"}),
        post_fader(),
    ];
    for point in &points {
        run(&engine, "listen.open_live_tap", json!({"point": point, "keep_s": 2.0})).unwrap();
    }
    engine.render_wav(u64::from(RATE)).unwrap();
    let read = run(&engine, "listen.read_live_taps", json!({"seconds": 0.5})).unwrap().unwrap();
    let rms = |at: &str| {
        let reading = read
            .as_array()
            .expect("a list")
            .iter()
            .find(|r| r["state"]["tap"]["point"]["at"] == json!(at))
            .unwrap_or_else(|| panic!("{at}: {read}"));
        reading["figures"]["rms_dbfs"].as_f64().expect("measured")
    };
    // A full-scale sine's RMS is -3.01 dBFS; then -12 dB, then -6 dB more.
    let sine = 20.0 * (1.0 / 2_f64.sqrt()).log10();
    assert!((rms("input") - sine).abs() < 1e-3, "the input is untrimmed: {}", rms("input"));
    assert!(
        (rms("pre_fx") - (sine - 12.0)).abs() < 1e-3,
        "trimmed before the chain: {}",
        rms("pre_fx")
    );
    assert!(
        (rms("post_fader") - (sine - 18.0)).abs() < 1e-2,
        "trim and fader both: {}",
        rms("post_fader")
    );
}

/// The master's live meter and `listen.measure_mix` read the same
/// integrated loudness of the same three seconds, within 0.1 LU: one LUFS
/// in the tree (`dsp_core`'s `LoudnessMeter`), live and offline.
#[test]
fn the_live_meter_agrees_with_measure_mix() {
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    let measured = run(
        &engine,
        "listen.measure_mix",
        json!({"tracks": [1], "span": {"from": 0.0, "to": 3.0}}),
    )
    .unwrap()
    .unwrap();
    let master = measured["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["track"].is_null())
        .unwrap_or_else(|| panic!("the master's row: {measured}"));
    let offline = master["figures"]["loudness"]["integrated_lufs"].as_f64().expect("measured");
    engine.render_wav(3 * u64::from(RATE)).unwrap();
    let live = engine.levels().master().loudness.expect("the master measures loudness");
    assert!(
        (f64::from(live.integrated) - offline).abs() < 0.1,
        "live {} against offline {offline}",
        live.integrated
    );
    // By hand: a 1 kHz sine at -X dBFS on both sides reads -X LUFS (EBU
    // Tech 3341 case 1: K-weighting's gain at 1 kHz meets the -0.691
    // offset); the fader puts it at -6.02 dBFS a side.
    assert!((f64::from(live.integrated) + 6.0).abs() < 0.1, "{}", live.integrated);
}

/// The two meters of a reverb's or a delay's panel are the taps either side
/// of it, over the last 0.15 s. While the song plays into it both read; once
/// the song stops, what goes in is silence at once and what comes out rings
/// on: a panel reading nothing in and a tail out is right.
#[test]
fn either_side_of_a_reverb_and_a_delay_reads_what_goes_in_and_what_rings_on() {
    for effect in ["reverb", "delay"] {
        let dir = tempfile::tempdir().unwrap();
        let engine = sine_track(dir.path());
        let block = signal::Block::new("10", signal::BlockKind::Signal(effect.into()));
        engine
            .execute(EngineAction::Project(ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TrackId(1)),
                action: signal::ChainAction::ReplaceChain {
                    chain: signal::Chain::serial("Main", vec![block]),
                },
            })))
            .expect("the chain");
        let points = [
            json!({"track": 1, "at": "pre_fx"}),
            json!({"track": 1, "at": {"fx_out": {"place": 1}}}),
        ];
        for point in &points {
            run(&engine, "listen.open_live_tap", json!({"point": point, "keep_s": 1.0})).unwrap();
        }
        let levels = || {
            points.each_ref().map(|point| {
                let read = run(&engine, "listen.read_live_taps", json!({"point": point, "seconds": 0.15}))
                    .unwrap()
                    .unwrap();
                read[0]["figures"]["rms_dbfs"].as_f64().unwrap_or(-120.0).max(-120.0)
            })
        };
        // Four seconds of a full-scale sine: -3 dB RMS.
        for tenth in 1..=39 {
            engine.render_wav(u64::from(RATE) / 10).unwrap();
            if tenth >= 5 {
                let [into, out] = levels();
                assert!((into + 3.01).abs() < 0.1, "{effect}, {tenth} tenths in: {into} dB goes in");
                assert!(out > -20.0, "{effect}, {tenth} tenths in: {out} dB comes out");
            }
        }
        // 0.3 s after its end: the window has no song left in it.
        engine.render_wav(u64::from(RATE) * 4 / 10).unwrap();
        let [into, out] = levels();
        println!("{effect}: {into} dB in, {out} dB out after the end");
        assert_eq!(into, -120.0, "{effect}: nothing goes in");
        assert!(out > -60.0, "{effect}: {out} dB still rings");
    }
}

#[test]
fn freeze_aligns_post_fx_and_preserves_the_original_before_fader_and_master() {
    use project::Project;
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    engine.use_media_of(dir.path());
    run(&engine, "mixer.set_trim", json!({"id":1,"db":-12.0})).unwrap();
    run(&engine, "mixer.set_volume", json!({"id":"master","gain":0.0})).unwrap();
    for (owner, id) in [(json!({"track":1}), "4"), (json!("master"), "5")] {
        run(
            &engine,
            "effects.add_block",
            json!({"owner":owner,"layer":"Main","block":{"id":id,"kind":{"signal":"master-limiter"}}}),
        )
        .unwrap();
    }
    let before = engine.project.state();
    let action = engine.freeze_in(TrackId(1), 0.0, dir.path()).unwrap();
    let ItemAction::AddItem { ref item } = action else { panic!() };
    let file = AudioItem::from_data(&item.data).unwrap().source;
    let mut reader = hound::WavReader::open(dir.path().join(file.0)).unwrap();
    assert_eq!(reader.duration(), 4 * RATE);
    let gain = 10_f64.powf(-12.0 / 20.0);
    let mut worst = 0.0_f64;
    for (i, sample) in reader.samples::<f32>().step_by(2).enumerate() {
        let expected = gain * (i as f64 / 48.0 * std::f64::consts::TAU).sin();
        worst = worst.max((f64::from(sample.unwrap()) - expected).abs());
    }
    assert!(worst < 1e-5, "post-FX null {worst}");
    let id = item.id;
    engine.execute(EngineAction::Project(action.into())).unwrap();
    engine.wait_for_media();
    let saved = engine.project.state();
    assert_eq!(saved.effects, before.effects);
    assert_eq!(saved.items.get(ItemId(1)), before.items.get(ItemId(1)));
    assert!(
        engine.effects().iter().all(|node| node.slot != Some(4)),
        "track insert left the graph"
    );
    let heard = crate::freeze::playback(&saved, Some(dir.path())).unwrap();
    assert!(heard.effects.block(4).is_none());
    assert!(heard.effects.block(5).is_some());
    assert_eq!(heard.mixer.strip(TrackId(1)).trim, 0.0);
    assert_eq!(heard.items.all().len(), 1);
    engine.execute(EngineAction::Project(ItemAction::RemoveItem { id }.into())).unwrap();
    assert_eq!(engine.project.state(), before);
    assert!(
        engine.effects().iter().any(|node| node.slot == Some(4)),
        "unfreeze restores the processor"
    );
}

#[test]
fn freeze_reconnects_edits_and_missing_media_without_doubling() {
    use project::Project;
    let old = tempfile::tempdir().unwrap();
    let moved = tempfile::tempdir().unwrap();
    let engine = sine_track(old.path());
    engine.use_media_of(old.path());
    let original = engine.project.state();
    let action = engine.freeze_in(TrackId(1), 0., old.path()).unwrap();
    let frozen = original.apply(&action.into()).unwrap();
    let hear = |song: &project::ProjectState| crate::freeze::playback(song, Some(moved.path())).unwrap();
    assert_eq!(hear(&frozen), original, "a collaborator without the file hears the original");
    std::fs::rename(old.path().join("Media"), moved.path().join("Media")).unwrap();
    let replay: project::ProjectState = serde_json::from_slice(&serde_json::to_vec(&frozen).unwrap()).unwrap();
    assert!(hear(&replay).items.get(ItemId(1)).is_none(), "moved song still uses the cache");
    let fader = MixerAction::SetVolume {
        id: StripId::Track(TrackId(1)),
        gain: 0.25,
    };
    let quieter = hear(&replay.apply(&fader.into()).unwrap());
    assert_eq!(quieter.mixer.strip(TrackId(1)).gain, 0.25);
    assert!(quieter.items.get(ItemId(1)).is_none());
    for edit in [
        ProjectAction::Item(ItemAction::MoveItem {
            id: ItemId(1),
            track: TrackId(1),
            position: 0.25,
        }),
        tempo_map::TempoAction::SetSongTempo { bpm: 95. }.into(),
        MixerAction::SetTrim { id: TrackId(1), db: -3. }.into(),
    ] {
        let edited = replay.apply(&edit).unwrap();
        assert_eq!(hear(&edited), original.apply(&edit).unwrap());
        assert!(hear(&replay).items.get(ItemId(1)).is_none(), "undo reuses the cache");
    }
}

#[test]
fn freeze_uses_a_supplied_print_after_reopen_and_reconnects_when_missing() {
    use project::Project;
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    run(
        &engine,
        "effects.add_block",
        json!({"owner":{"track":1},"layer":"Main","block":{"id":"4","kind":{"signal":"eq"}}}),
    )
    .unwrap();
    let original = engine.project.state();
    let track = TrackId(1);
    let action = crate::freeze::supplied_print("sine.wav".into(), ItemId(2), track, 4.);
    let printed = original.apply(&action.into()).unwrap();
    let replay = serde_json::from_slice(&serde_json::to_vec(&printed).unwrap()).unwrap();
    let heard = crate::freeze::playback(&replay, Some(dir.path())).unwrap();
    assert!(heard.items.get(ItemId(1)).is_none());
    assert!(heard.items.get(ItemId(2)).is_some());
    assert!(heard.effects.block(4).is_none());
    let missing = tempfile::tempdir().unwrap();
    assert_eq!(crate::freeze::playback(&replay, Some(missing.path())).unwrap(), original);
    assert_eq!(replay.apply(&ItemAction::RemoveItem { id: ItemId(2) }.into()).unwrap(), original);
}

#[test]
fn monitor_solo_hears_unattenuated_pfl_and_the_actual_fader_on_afl() {
    let dir = tempfile::tempdir().unwrap();
    let engine = sine_track(dir.path());
    // Compile the same graph as the audio card, clocked by hand.
    engine.mix.lock().unwrap().rendering = effect_making::Rendering::Live;
    for (mode, expected) in [("pfl", 1_f32), ("afl", 10_f32.powf(-6. / 20.))] {
        run(&engine, "mixer.set_solo_mode", json!({"mode":mode})).unwrap();
        run(&engine, "mixer.set_solo", json!({"id":1,"soloed":true})).unwrap();
        let mut heard = Vec::new();
        engine.render_into(u64::from(RATE), &mut heard).unwrap();
        let peak = heard[RATE as usize..].iter().copied().fold(0_f32, f32::max);
        assert!((peak - expected).abs() < 1e-5, "{mode}: {peak}");
    }
}

#[test]
fn opening_an_effect_face_keeps_its_track_live_until_the_last_tap_closes() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let plain = sine_track(other.path());
    let engine = sine_with_guard(dir.path(), Some(crate::BufferGuard::default()));
    let compare = || {
        let mut left = Vec::new();
        let mut right = Vec::new();
        plain.render_into(u64::from(BLOCK) * 32, &mut left).unwrap();
        engine.render_into(u64::from(BLOCK) * 32, &mut right).unwrap();
        assert_eq!(left.iter().zip(&right).position(|(a, b)| a != b), None);
        assert_eq!(left.len(), right.len());
    };
    run(&engine, "render_ahead.set_render_ahead", json!({"on":true})).unwrap();
    compare();
    assert!(engine.audio_health().unwrap().ahead_restarts > 0);
    let id = TrackId(1);
    assert!(!engine.live_tracks().contains(&id));
    let points = [post_fader(), json!({"track":1, "at":"pre_fx"})];
    for point in &points {
        run(&engine, "listen.open_live_tap", json!({"point":point, "keep_s":1.0})).unwrap();
    }
    for point in &points {
        compare();
        assert!(engine.live_tracks().contains(&id));
        run(&engine, "listen.close_live_tap", json!({"point": point})).unwrap();
    }
    assert!(!engine.live_tracks().contains(&id));
    compare();
}

#[test]
fn phase_gain_matches_with_guard_freeze_and_export() {
    fn capture(guard: bool, grouped: bool) -> (Vec<f32>, Vec<f32>, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let engine = sine_with_guard(dir.path(), guard.then(crate::BufferGuard::default));
        engine.use_media_of(dir.path());
        let mut block = signal::Block::signal("4", "gain").param("gain", -6.);
        if grouped {
            block.phase = Some(signal::Phase::Tone);
        }
        let owner = effect_chains::Owner::Track(TrackId(1));
        let change = |action| {
            engine
                .execute(EngineAction::Project(ProjectAction::Effects(effect_chains::EffectsAction {
                    owner,
                    action,
                })))
                .unwrap()
        };
        change(signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        });
        if grouped {
            change(signal::ChainAction::SetPhaseMakeup {
                layer: signal::MAIN.into(),
                phase: signal::Phase::Tone,
                gain_db: 0.,
            });
        }
        if guard {
            run(&engine, "render_ahead.set_render_ahead", json!({"on":true})).unwrap();
        }
        let mut live = Vec::new();
        engine.render_into(u64::from(BLOCK) * 32, &mut live).unwrap();
        if guard {
            assert!(engine.audio_health().unwrap().ahead_restarts > 0);
        }
        let (export, _) = engine.render_song_wav().unwrap();
        let ItemAction::AddItem { item } = engine.freeze_in(TrackId(1), 0., dir.path()).unwrap() else {
            panic!()
        };
        let file = AudioItem::from_data(&item.data).unwrap().source;
        let frozen = hound::WavReader::open(dir.path().join(file.0))
            .unwrap()
            .into_samples::<f32>()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        assert!(live.iter().any(|sample| sample.abs() > 0.01) && frozen.iter().any(|sample| sample.abs() > 0.01));
        (live, frozen, export)
    }
    let reference = capture(false, false);
    for guard in [false, true] {
        let grouped = capture(guard, true);
        assert!(reference.0 == grouped.0, "live, guard {guard}");
        assert!(reference.1 == grouped.1, "freeze, guard {guard}");
        assert!(reference.2 == grouped.2, "export, guard {guard}");
    }
}
