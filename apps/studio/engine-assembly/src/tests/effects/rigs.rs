//! A live rig's patches that look ahead: what a track recorded through one
//! plays stays lined up with the tracks beside it, whichever patch plays,
//! and nobody who plays live waits for it.

use super::*;
use audio_device::Latency;
use mixer::{MixerAction, Monitoring};
use signal::{Chain, Patches};
use signal_performance::LiveRig;

/// The limiter's true-peak switch looks this far ahead, frames…
const LIMITER: usize = 47;
/// …and the compressor this far, at 8 ms.
const COMP: usize = 384;

fn limiter(on: bool) -> Block {
    let mut block = Block::signal("limiter", "limiter");
    block.params.insert("true_peak".into(), f64::from(u8::from(on)));
    block
}

/// A compressor that takes nothing down and looks `ms` ahead.
fn comp(ms: f64) -> Block {
    let mut block = Block::signal("comp", "comp");
    block.params.insert("ratio".into(), 1.0);
    block.params.insert("lookahead".into(), ms);
    block
}

/// Patches called `a/1`, `b/1`…, the first of them playing.
fn patches(blocks: Vec<Block>) -> Patches {
    let named = |(n, block): (usize, Block)| {
        let id = format!("{}/1", char::from(b'a' + n as u8));
        (id.clone(), Chain::serial(id, vec![block]))
    };
    Patches {
        patches: blocks.into_iter().enumerate().map(named).collect(),
        playing: "a/1".into(),
    }
}

/// The Signal fx holding `patches`, block 10.
fn holding(patches: &Patches) -> Block {
    Block {
        state: Some(serde_json::to_string(patches).expect("patches are plain data")),
        ..slot(10, "fts:signal")
    }
}

/// Four seconds of a recorded tone, swelling and dying away, too quiet for
/// a limiter to touch.
fn recording() -> (tempfile::TempDir, std::path::PathBuf) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("part.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for k in 0..4 * 48_000 {
        let (tone, swell) = ((f64::from(k) * 0.031).sin(), (f64::from(k) * 0.000_7).sin());
        writer.write_sample((0.1 * tone * swell) as f32).expect("write the wav");
    }
    writer.finalize().expect("finish the wav");
    (folder, path)
}

/// Track `track` playing the recording from the song's start.
fn part(engine: &Engine, track: u64, path: &std::path::Path) {
    let name = Track::new(TrackId(track), "Part");
    let item = audio_item::AudioItem::new(path.display().to_string()).item(ItemId(track), TrackId(track), 0.0, 4.0);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack { track: name }.into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
}

/// The recording on tracks 1 and 2, the first of them through `patches`.
fn beside(patches: &Patches) -> (tempfile::TempDir, Engine) {
    let (folder, path) = recording();
    let engine = engine(None);
    part(&engine, 1, &path);
    part(&engine, 2, &path);
    add(&engine, 1, holding(patches));
    (folder, engine)
}

/// The recording on one track with nothing on it.
fn dry(frames: u64) -> Vec<f32> {
    let (_folder, path) = recording();
    let engine = engine(None);
    part(&engine, 1, &path);
    from_the_start(&engine, frames)
}

fn close(what: &str, heard: &[f32], expected: impl Fn(usize) -> f32, within: f32) {
    assert!(heard.iter().any(|s| s.abs() > 0.1), "{what}: the part is heard");
    for (k, heard) in heard.iter().enumerate() {
        let expected = expected(k);
        assert!((heard - expected).abs() < within, "{what}: frame {k}: {heard} against {expected}");
    }
}

/// `sound` as it was `late` frames before frame `k`.
fn ago(sound: &[f32], k: usize, late: usize) -> f32 {
    k.checked_sub(late).and_then(|k| sound.get(k)).copied().unwrap_or(0.0)
}

/// Beside a track with no effects, played and written to a file.
#[test]
fn a_part_recorded_through_a_rig_that_looks_ahead_is_in_time_with_the_track_beside_it() {
    let dry = dry(48_000);
    for (what, block, late) in [("limiter", limiter(true), LIMITER), ("comp", comp(8.0), COMP)] {
        let patches = patches(vec![block]);
        let (_folder, both) = beside(&patches);
        let heard = from_the_start(&both, 48_000);
        assert_eq!(both.latency().unwrap() as usize, late, "{what}: the mix waits for it");
        close(what, &heard, |k| 2.0 * ago(&dry, k, late), 2e-3);

        let (file, _) = both.render_song_wav().expect("exported");
        let file = left(file);
        close(&format!("{what}, exported"), &file[..48_000], |k| 2.0 * dry[k], 2e-3);
    }
}

/// From the one that looks ahead the most to one that doesn't, and on: the
/// mix waits as long as for the slowest patch, whichever plays.
#[test]
fn switching_a_rigs_patch_while_a_song_plays_moves_nothing_in_time() {
    let patches = patches(vec![comp(8.0), limiter(false), limiter(true)]);
    let (_folder, engine) = beside(&patches);
    let rig = engine.rig().expect("the track holds a rig");
    let mut heard = from_the_start(&engine, 12_000);
    for next in ["b/1", "c/1", "a/1"] {
        assert!(rig.play(next));
        heard.extend(left(engine.render_wav(24_000).unwrap()));
        assert_eq!(engine.latency().unwrap() as usize, COMP);
    }
    let dry = dry(heard.len() as u64);
    for (at, upto) in [(0, 12_000), (12_000, 36_000), (36_000, 60_000), (60_000, 84_000)] {
        // Past the switch's fade.
        let from = if at == 0 { 0 } else { at + 4_800 };
        close("switched", &heard[from..upto], |k| 2.0 * ago(&dry, from + k, COMP), 2e-3);
    }
}

/// A block's switch, and a look-ahead turned while the song plays.
#[test]
fn a_look_ahead_switched_or_turned_inside_a_patch_while_a_song_plays_stays_in_time() {
    let (_folder, engine) = beside(&patches(vec![comp(8.0), limiter(true)]));
    let rig = engine.rig().expect("the track holds a rig");
    let mut heard = from_the_start(&engine, 12_000);
    assert!(rig.bypass("a/1", "comp", true));
    heard.extend(left(engine.render_wav(24_000).unwrap()));
    assert!(rig.bypass("a/1", "comp", false));
    heard.extend(left(engine.render_wav(24_000).unwrap()));
    let dry = dry(4 * 48_000);
    close("switched off and on", &heard, |k| 2.0 * ago(&dry, k, COMP), 2e-3);

    // 2 ms is 96 frames, 10 ms 480.
    let mut from = heard.len();
    for (ms, late) in [(2.0, 96), (10.0, 480)] {
        assert!(rig.set("a/1", "comp", "lookahead", ms));
        engine.report();
        let heard = left(engine.render_wav(24_000).unwrap());
        assert_eq!(engine.latency().unwrap() as usize, late);
        let from_here = &heard[2 * COMP..];
        let at = from + 2 * COMP;
        close(&format!("{ms} ms"), from_here, |k| 2.0 * ago(&dry, at + k, late), 2e-3);
        from += heard.len();
    }
}

const DEVICE: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};

/// The rig on track 1 armed and monitored, its input 0 hearing `input`;
/// with a `recorded` part, that on it too, and on track 2.
fn armed(patches: &Patches, input: Vec<f32>, recorded: Option<&std::path::Path>) -> Arc<Engine> {
    let config = Config {
        output: Output::Offline,
        block_frames: 128,
        loopback: Some(DEVICE),
        ..Config::default()
    };
    let engine = Arc::new(studio_parts::start(config).expect("the offline output always opens"));
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.play_at_inputs(vec![input]).expect("offline: its inputs can be fed");
    if let Some(path) = recorded {
        part(&engine, 1, path);
        part(&engine, 2, path);
    } else {
        let track = Track::new(TrackId(1), "Bass");
        engine.project.execute(TrackAction::AddTrack { track }.into()).unwrap();
    }
    add(&engine, 1, holding(patches));
    let id = TrackId(1);
    let input = Some(mixer::Input::Audio { channel: 0 });
    engine
        .project
        .execute_all(vec![
            MixerAction::SetInput { id, input, port: None }.into(),
            MixerAction::SetRecordArm { id, armed: true }.into(),
            MixerAction::SetMonitoring {
                id,
                monitoring: Monitoring::On,
            }
            .into(),
        ])
        .unwrap();
    engine
}

/// One sample every tenth of a second.
fn ticks() -> Vec<f32> {
    (0..4_800).map(|k| if k == 0 { 0.5 } else { 0.0 }).collect()
}

/// How late the ticks at the input are heard: the frame of the loudest
/// sample of the tenth of a second after two are gone.
fn heard_late(engine: &Engine) -> usize {
    left(engine.render_wav(9_600).unwrap());
    let heard = left(engine.render_wav(4_800).unwrap());
    let loudest = heard.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
    let (at, level) = loudest.expect("a tenth of a second");
    assert!(level.abs() > 0.1, "the input is heard: {level}");
    at
}

/// How late the rig says it is heard, beside the device.
fn round_trip(engine: &Arc<Engine>) -> usize {
    let said = engine
        .rig_handle(TrackId(1))
        .expect("the track holds a rig")
        .health()
        .round_trip_frames;
    (said - DEVICE.input_frames - DEVICE.output_frames) as usize
}

/// Played live, a patch is as late as itself, never as another one, and
/// the readout says so.
#[test]
fn a_rig_played_live_waits_for_none_of_its_other_patches() {
    let engine = armed(&patches(vec![limiter(false), comp(8.0), limiter(true)]), ticks(), None);
    assert_eq!((heard_late(&engine), round_trip(&engine)), (0, 0));
    let rig = engine.rig_handle(TrackId(1)).expect("the track holds a rig");
    for (id, late) in [("c/1", LIMITER), ("b/1", COMP), ("a/1", 0)] {
        assert!(rig.play(id));
        assert_eq!((heard_late(&engine), round_trip(&engine)), (late, late), "{id}");
    }
    assert_eq!(engine.latency().unwrap(), 0, "nothing in the mix waits for it");
}

/// A part recorded on the rig's own track, played while somebody plays
/// through the rig: the part is lined up, and the playing isn't held back.
/// A switch made on the rig's screen reaches both.
#[test]
fn playing_live_over_a_part_recorded_through_the_same_rig_lines_up_the_part_and_delays_nobody() {
    let patches = patches(vec![limiter(false), limiter(true), comp(8.0)]);
    let (_folder, path) = recording();
    let live = armed(&patches, ticks(), Some(&path));
    assert!(live.monitor_route(TrackId(1)).direct, "{:?}", live.monitor_route(TrackId(1)));
    let rig = live.rig_handle(TrackId(1)).expect("the track holds a rig");
    for (id, late) in [("a/1", 0), ("b/1", LIMITER), ("c/1", COMP)] {
        assert!(rig.play(id));
        assert_eq!((heard_late(&live), round_trip(&live)), (late, late), "{id}");
    }

    let silent = armed(&patches, vec![0.0; 4_800], Some(&path));
    let heard = from_the_start(&silent, 48_000);
    let dry = dry(48_000);
    assert_eq!(silent.latency().unwrap() as usize, COMP);
    close("the part", &heard[1_000..], |k| 2.0 * ago(&dry, k + 1_000, COMP), 2e-3);
}

/// The rig's track armed while its recorded part plays: the song doesn't
/// move, and the playing is as late as its patch.
#[test]
fn arming_a_rigs_track_while_its_part_plays_moves_nothing() {
    let (_folder, path) = recording();
    let engine = armed(&patches(vec![limiter(true), comp(8.0)]), vec![0.0; 4_800], Some(&path));
    let arm = |armed| {
        let id = TrackId(1);
        engine.project.execute(MixerAction::SetRecordArm { id, armed }.into()).unwrap();
    };
    arm(false);
    let mut heard = from_the_start(&engine, 24_000);
    arm(true);
    heard.extend(left(engine.render_wav(24_000).unwrap()));
    let dry = dry(48_000);
    close("the part", &heard[1_000..], |k| 2.0 * ago(&dry, k + 1_000, COMP), 2e-3);
    assert!(engine.monitor_route(TrackId(1)).direct);
    assert_eq!(round_trip(&engine), LIMITER);
}

/// With a plug-in after the rig the player can't be given a way past the
/// mix: they aren't held up, the part is late, and the engine says so for as
/// long as the track is armed.
#[test]
fn a_part_that_gives_way_to_somebody_playing_live_is_said_to_be_late() {
    let (_folder, path) = recording();
    let engine = armed(&patches(vec![comp(8.0)]), vec![0.0; 4_800], Some(&path));
    assert_eq!(engine.parts_late(), Ok(vec![]), "the player has a way past the mix");
    add(&engine, 1, slot(11, "clap:com.example.gone"));
    let route = engine.monitor_route(TrackId(1));
    assert!(!route.direct, "{route:?}");
    // How late a patch is, is known once it has played a block.
    engine.render_wav(4_800).unwrap();
    let late = crate::PartLate {
        on: Owner::Track(TrackId(1)),
        frames: COMP as u32,
        why: route.reason.expect("why it isn't"),
    };
    assert_eq!(engine.parts_late(), Ok(vec![late]));
    let dry = dry(24_000);
    let heard = from_the_start(&engine, 24_000);
    close(
        "one late, one not",
        &heard[1_000..],
        |k| dry[k + 1_000] + ago(&dry, k + 1_000, COMP),
        2e-3,
    );

    let arm = |armed| {
        let id = TrackId(1);
        engine.project.execute(MixerAction::SetRecordArm { id, armed }.into()).unwrap();
    };
    engine.transport.execute(TransportAction::Stop).unwrap();
    engine.render_wav(4_800).unwrap();
    arm(false);
    assert_eq!(engine.parts_late(), Ok(vec![]), "disarmed, it's in time");
}
