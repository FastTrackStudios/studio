//! Automation through the assembly: an envelope added with the project's
//! own actions plays in the render on its frames, whatever the engine's
//! block size. A volume ramp from 0 to -12 dB over a second on a track of a
//! steady level is the curve sample for sample at blocks of 32 to 1024; a
//! step lands on its frame.

use std::path::Path;

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
use curve::{Point, Shape};
use item::{ItemAction, ItemId};
use project::{Project, ProjectAction};
use studio_engine::{Config, Engine, EngineAction, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction, TransportState};

const RATE: u32 = 48_000;
const LEVEL: f32 = 0.5;

/// Playing from 0 on the engine's first block, the metronome off, as a
/// render's copy starts (0f5877d33): sample-exact checks of what plays,
/// with no `Play` and so no play fade-in (`transport::DECLICK_FRAMES`,
/// which is for what's heard live).
fn playing() -> TransportState {
    let config = Config::default();
    TransportState::new(config.rate, config.bpm)
        .apply(TransportAction::SetMetronome { on: false }, 0)
        .and_then(|state| state.apply(TransportAction::Play, 0))
        .expect("a stopped transport plays")
}

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// Track 1 playing two seconds of a steady `LEVEL`, its volume moved by
/// `points` (read), in an engine of `block` frames: the first `frames`
/// played, left.
fn render(dir: &Path, block: u32, points: &[Point], frames: u64) -> Vec<f32> {
    let envelope = Envelope {
        points: points.to_vec(),
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    render_in(dir, block, envelope, Mode::Read, frames)
}

/// [`render`] with `envelope` (any target) instead of a volume envelope,
/// track 1 in trim-read.
fn render_with(dir: &Path, block: u32, envelope: Envelope, frames: u64) -> Vec<f32> {
    render_in(dir, block, envelope, Mode::TrimRead, frames)
}

/// [`render_with`], track 1 in `mode`.
fn render_in(dir: &Path, block: u32, envelope: Envelope, mode: Mode, frames: u64) -> Vec<f32> {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: block,
        transport: Some(playing()),
        ..Config::default()
    })
    .expect("the offline output always opens");
    let path = dir.join("steady.wav");
    if !path.exists() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
        for _ in 0..2 * RATE {
            writer.write_sample(LEVEL).expect("write");
        }
        writer.finalize().expect("finish the wav");
    }
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode,
        }),
    );
    let wav = engine.render_wav(frames).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

#[test]
fn a_volume_ramp_to_minus_12_db_over_a_second_is_the_curve_sample_for_sample_at_every_block_size() {
    let dir = tempfile::tempdir().expect("a folder");
    let low = 10_f64.powf(-12.0 / 20.0);
    let points = [Point::new(0.0, 1.0), Point::new(1.0, low)];
    // By hand: the contract's value at each frame, centred (1 a side), in f32.
    let expected: Vec<f32> = (0..48_000)
        .map(|n| LEVEL * (1.0 + (low - 1.0) * (f64::from(n) / 48_000.0)) as f32)
        .collect();
    for block in [32, 64, 256, 333, 512, 1024] {
        let heard = render(dir.path(), block, &points, 48_000);
        if let Some(k) = heard.iter().zip(&expected).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("blocks of {block}: frame {k}: {} against {}", heard[k], expected[k]);
        }
    }
}

#[test]
fn a_step_lands_on_its_frame() {
    let dir = tempfile::tempdir().expect("a folder");
    let points = [
        Point {
            shape: Shape::Square,
            ..Point::new(0.0, 1.0)
        },
        Point::new(0.5, 0.25),
    ];
    for block in [64, 333, 1024] {
        let heard = render(dir.path(), block, &points, 30_000);
        assert_eq!((heard[23_999], heard[24_000]), (LEVEL, LEVEL * 0.25), "blocks of {block}");
    }
}

#[test]
fn an_item_s_volume_envelope_is_heard_sample_for_sample_at_every_block_size() {
    // The item's own volume, 1 to 0.25 over its first second (from the
    // item's start): the curve at each frame times the level, centred.
    let dir = tempfile::tempdir().expect("a folder");
    let points = [Point::new(0.0, 1.0), Point::new(1.0, 0.25)];
    let expected: Vec<f32> = (0..48_000)
        .map(|n| LEVEL * curve::value_at(&points, f64::from(n) / f64::from(RATE)).unwrap() as f32)
        .collect();
    for block in [32, 256, 1_024] {
        let envelope = Envelope {
            points: points.to_vec(),
            ..Envelope::new(EnvelopeId(1), Target::ItemVolume(ItemId(1)))
        };
        let heard = render_with(dir.path(), block, envelope, 48_000);
        assert_eq!(heard, expected, "block {block}");
    }
}

#[test]
fn an_item_s_mute_lands_on_its_frame_and_old_saved_envelopes_still_load() {
    // Saved before the curve moved to its own contract, in the target's
    // old form (`{"item_mute": 1}`): it reads, and mutes from frame 12,000
    // (0.25 s) on.
    let dir = tempfile::tempdir().expect("a folder");
    let saved = r#"{"id": 1, "target": {"item_mute": 1}, "points": [{"at": 0.0, "value": 0.0, "shape": "square"}, {"at": 0.25, "value": 1.0, "shape": "square"}], "mode": "read"}"#;
    let envelope: Envelope = serde_json::from_str(saved).expect("an old saved envelope reads");
    assert_eq!(
        envelope.points[1],
        Point {
            at: 0.25,
            value: 1.0,
            shape: Shape::Square,
            tension: 0.0
        }
    );
    let heard = render_with(dir.path(), 256, envelope, 24_000);
    assert!(heard[..12_000].iter().all(|s| *s == LEVEL));
    assert!(heard[12_000..].iter().all(|s| *s == 0.0));
}

/// Track 1 playing two seconds of a 220 Hz sine of amplitude `level` through `effect` (an
/// `fts:` effect, when given, at its defaults), with `envelope` on it (track 1 in read): the
/// first `frames` played, left.
fn through(dir: &Path, level: f32, effect: Option<&str>, envelope: Option<Envelope>, frames: u64) -> Vec<f32> {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 256,
        transport: Some(playing()),
        ..Config::default()
    })
    .expect("offline opens");
    let path = dir.join(format!("sine-{level}.wav"));
    if !path.exists() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
        for n in 0..2 * RATE {
            let phase = 2.0 * std::f64::consts::PI * 220.0 * f64::from(n) / f64::from(RATE);
            writer.write_sample(level * phase.sin() as f32).expect("write");
        }
        writer.finalize().expect("finish the wav");
    }
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Sine"),
        }),
    );
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    if let Some(effect) = effect {
        let processor = plugin_host::PluginId::parse(effect).expect("format:id");
        let block = signal::Block::new(String::from("10"), signal::BlockKind::from_processor(&processor, String::new()));
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        };
        run(
            &engine,
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TrackId(1)),
                action,
            }),
        );
    }
    if let Some(envelope) = envelope {
        run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
        run(
            &engine,
            ProjectAction::Automation(AutomationAction::SetTrackMode {
                owner: automation::ModeOwner::Track(TrackId(1)),
                mode: Mode::Read,
            }),
        );
    }
    let wav = engine.render_wav(frames).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// A pre-FX volume envelope is applied before the effects: a sine of 0.9
/// halved by a pre-FX envelope into a saturation is exactly a sine of 0.45
/// into it; the same envelope after the effects (the volume) is not.
#[test]
fn pre_fx_volume_is_heard_before_a_saturation() {
    let dir = tempfile::tempdir().expect("a folder");
    let half = |target: Target| Envelope {
        points: vec![Point::new(0.0, 0.5)],
        ..Envelope::new(EnvelopeId(1), target)
    };
    let frames = 24_000;
    let pre = through(
        dir.path(),
        0.9,
        Some("fts:saturation"),
        Some(half(Target::VolumePreFx(TrackId(1)))),
        frames,
    );
    let quieter = through(dir.path(), 0.45, Some("fts:saturation"), None, frames);
    let post = through(
        dir.path(),
        0.9,
        Some("fts:saturation"),
        Some(half(Target::Volume(TrackId(1)))),
        frames,
    );
    let differs = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(pre.iter().any(|s| s.abs() > 0.01), "it plays");
    assert!(
        differs(&pre, &quieter) <= 1e-6,
        "pre-FX: {} off a quieter source",
        differs(&pre, &quieter)
    );
    assert!(
        differs(&post, &quieter) > 1e-3,
        "post-FX isn't the same through a saturation: {}",
        differs(&post, &quieter)
    );
    // Through no effect, pre and post are one gain: both the halved level.
    let pre_dry = through(dir.path(), 0.9, None, Some(half(Target::VolumePreFx(TrackId(1)))), frames);
    let post_dry = through(dir.path(), 0.9, None, Some(half(Target::Volume(TrackId(1)))), frames);
    assert!(differs(&pre_dry, &post_dry) <= 1e-7, "{}", differs(&pre_dry, &post_dry));
}

/// Track 1 playing a second of a 1 kHz sine of 0.5 with a volume envelope
/// of `points` (read), in an engine of `block` frames: left, and the sine.
fn sine_through(dir: &Path, block: u32, points: &[Point]) -> (Vec<f32>, Vec<f32>) {
    let path = dir.join("sine-1k.wav");
    let sine: Vec<f32> = (0..RATE)
        .map(|n| 0.5 * (2.0 * std::f64::consts::PI * 1_000.0 * f64::from(n) / f64::from(RATE)).sin() as f32)
        .collect();
    if !path.exists() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
        for sample in &sine {
            writer.write_sample(*sample).expect("write");
        }
        writer.finalize().expect("finish the wav");
    }
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: block,
        transport: Some(playing()),
        ..Config::default()
    })
    .expect("offline opens");
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Sine"),
        }),
    );
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    let envelope = Envelope {
        points: points.to_vec(),
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Read,
        }),
    );
    let wav = engine.render_wav(u64::from(RATE)).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    (
        reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect(),
        sine,
    )
}

/// What is drawn is what is heard: a ramp of every shape over a 1 kHz sine,
/// rendered through the engine, minus what the curve says (`value_at`, in
/// the test) leaves a residual under −140 dBFS at every block size.
#[test]
fn every_shape_over_a_sine_nulls_against_the_curve_at_every_block_size() {
    let dir = tempfile::tempdir().expect("a folder");
    let shaped = |shape: Shape, tension: f64| {
        vec![
            Point {
                shape,
                tension,
                ..Point::new(0.0, 0.0)
            },
            Point::new(0.8, 1.0),
        ]
    };
    let cases = [
        ("linear, -inf to 0 dB", shaped(Shape::Linear, 0.0)),
        ("bezier +1", shaped(Shape::Bezier, 1.0)),
        ("bezier -1", shaped(Shape::Bezier, -1.0)),
        (
            "square",
            vec![
                Point {
                    shape: Shape::Square,
                    ..Point::new(0.0, 0.25)
                },
                Point::new(0.5, 1.0),
            ],
        ),
        ("slow start and end", shaped(Shape::SlowStartEnd, 0.0)),
        ("fast start", shaped(Shape::FastStart, 0.0)),
        ("fast end", shaped(Shape::FastEnd, 0.0)),
    ];
    let floor = 10_f32.powf(-140.0 / 20.0);
    for block in [32, 333, 1024] {
        for (name, points) in &cases {
            let (heard, sine) = sine_through(dir.path(), block, points);
            let residual = heard
                .iter()
                .zip(&sine)
                .enumerate()
                .map(|(n, (heard, dry))| {
                    let gain = curve::value_at(points, n as f64 / f64::from(RATE)).expect("points") as f32;
                    (heard - dry * gain).abs()
                })
                .fold(0.0, f32::max);
            assert!(residual <= floor, "{name} at {block}: residual {residual} (above -140 dBFS)");
        }
    }
}

/// An automation item is heard as its curve says: a triangle generated into
/// a pool, looped four times a second by an item on the volume from 0.1 s
/// to 0.9 s (levelled: baseline 0.5, amplitude 0.5), over a 1 kHz sine,
/// nulls against `AutomationItems::value_at` at every block size.
#[test]
fn a_looped_triangle_item_on_the_volume_nulls_at_every_block_size() {
    use automation::generate::{Generator, Wave};
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, PoolId};
    let dir = tempfile::tempdir().expect("a folder");
    let floor = 10_f32.powf(-140.0 / 20.0);
    for block in [32, 333, 1024] {
        // The envelope at unity, then the item's actions on the same engine.
        let engine_points = [Point::new(0.0, 1.0)];
        let (heard, sine, expected) = {
            let path = dir.path().join("sine-1k.wav");
            let sine: Vec<f32> = (0..RATE)
                .map(|n| 0.5 * (2.0 * std::f64::consts::PI * 1_000.0 * f64::from(n) / f64::from(RATE)).sin() as f32)
                .collect();
            if !path.exists() {
                let spec = hound::WavSpec {
                    channels: 1,
                    sample_rate: RATE,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                };
                let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
                for sample in &sine {
                    writer.write_sample(*sample).expect("write");
                }
                writer.finalize().expect("finish the wav");
            }
            let engine = studio_engine::start(Config {
                output: Output::Offline,
                block_frames: block,
                transport: Some(playing()),
                ..Config::default()
            })
            .expect("offline opens");
            run(
                &engine,
                ProjectAction::Track(TrackAction::AddTrack {
                    track: Track::new(TrackId(1), "Sine"),
                }),
            );
            run(
                &engine,
                ProjectAction::Item(ItemAction::AddItem {
                    item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.0),
                }),
            );
            let envelope = Envelope {
                points: engine_points.to_vec(),
                ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
            };
            run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
            run(
                &engine,
                ProjectAction::Automation(AutomationAction::SetTrackMode {
                    owner: automation::ModeOwner::Track(TrackId(1)),
                    mode: Mode::Read,
                }),
            );
            let generator = Generator {
                wave: Wave::Triangle,
                cycles: 1,
                phase: 0.0,
                skew: 0.0,
            };
            run(
                &engine,
                ProjectAction::AutomationItems(AutomationItemAction::GeneratePool {
                    pool: PoolId(1),
                    generator,
                    length: 0.25,
                }),
            );
            let item = AutomationItem {
                baseline: 0.5,
                amplitude: 0.5,
                ..AutomationItem::new(AutomationItemId(1), EnvelopeId(1), PoolId(1), 0.1, 0.8)
            };
            run(
                &engine,
                ProjectAction::AutomationItems(AutomationItemAction::AddAutomationItem { item }),
            );
            let state = engine.project.state();
            let envelope = state.automation.get(EnvelopeId(1)).unwrap().clone();
            let expected: Vec<f32> = (0..RATE)
                .map(|n| state.automation_items.value_at(&envelope, f64::from(n) / f64::from(RATE)).unwrap() as f32)
                .collect();
            let wav = engine.render_wav(u64::from(RATE)).unwrap();
            let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
            let heard: Vec<f32> = reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect();
            (heard, sine, expected)
        };
        // The triangle's 0 to 1 is a quarter of the 0 to 4 range: levelled
        // to baseline 0.5, amplitude 0.5, the gain moves from 2 to 2.5.
        assert!(
            expected.iter().any(|g| *g > 2.45) && expected.iter().any(|g| (*g - 2.0).abs() < 0.01),
            "the item moves the volume"
        );
        let residual = heard
            .iter()
            .zip(&sine)
            .zip(&expected)
            .map(|((heard, dry), gain)| (heard - dry * gain).abs())
            .fold(0.0, f32::max);
        assert!(residual <= floor, "at {block}: residual {residual} (above -140 dBFS)");
    }
}

/// Writing by hand through the engine (automation 07): track 1's volume
/// armed, in touch; a hand rides it from 1 down to 0.5 between 0.2 and
/// 0.4 s and lets go. The fader plays what the hand holds while it holds
/// it (heard from the next block); the pass becomes one write_points on
/// the envelope, which one undo takes back whole.
#[test]
fn a_touch_through_the_engine_is_heard_while_held_and_written_as_one_undo_step() {
    use action_call::Value as Body;
    use actions::{Action, Request};
    use serde_json::{Value, json};
    let run = |engine: &Engine, name: &str, mut value: Value| -> Option<Value> {
        value["action"] = json!(name);
        let body: Body = serde_json::from_value(value.clone()).expect("an object");
        let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
        engine
            .run(Request {
                by: session::Author::LOCAL,
                action,
            })
            .unwrap_or_else(|why| panic!("{name}: {why}"))
    };
    let dir = tempfile::tempdir().expect("a folder");
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .expect("offline opens");
    let path = dir.path().join("steady.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for _ in 0..2 * RATE {
        writer.write_sample(LEVEL).expect("write");
    }
    writer.finalize().expect("finish the wav");
    super_run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    super_run(
        &engine,
        ProjectAction::Item(ItemAction::AddItem {
            item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
        }),
    );
    let envelope = Envelope {
        points: vec![Point::new(0.0, 1.0)],
        armed: true,
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    super_run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Touch,
        }),
    );
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    run(&engine, "transport.play", json!({}));
    let volume = json!({"holder": {"track": 1}, "parameter": "volume"});
    let touch = run(&engine, "automation_writing.begin_touch", json!({"address": volume, "at": 0.2})).expect("a touch");
    for n in 0..=10 {
        let at = 0.2 + f64::from(n) * 0.02;
        run(
            &engine,
            "automation_writing.touch_value",
            json!({"touch": touch, "value": 1.0 - 0.05 * f64::from(n), "at": at}),
        );
    }
    // Held at 0.5 now: heard from the next block.
    let wav = engine.render_wav(2_048).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    let heard: Vec<f32> = reader.samples::<f32>().step_by(2).map(|s| s.expect("a sample")).collect();
    assert!(
        heard[512..].iter().all(|s| (s - LEVEL * 0.5).abs() < 1e-6),
        "the hand's value is heard: {:?}",
        &heard[500..520]
    );
    let before = engine.project.state().automation.clone();
    run(&engine, "automation_writing.end_touch", json!({"touch": touch, "at": 0.4}));
    let after = engine.project.state();
    let written = after.automation.get(EnvelopeId(1)).unwrap();
    assert!(written.points.len() > 2, "the pass is written: {:?}", written.points);
    assert!(
        written
            .points
            .iter()
            .any(|p| (p.at - 0.4).abs() < 1e-9 && (p.value - 0.5).abs() < 1e-9)
    );
    assert_eq!(written.value_at(1.0), Some(1.0), "and back to the envelope after the return");
    super_run(&engine, ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(engine.project.state().automation, before, "one undo takes the pass back whole");
}

fn super_run(engine: &Engine, action: ProjectAction) {
    run(engine, action);
}

/// Heard where drawn (automation 13, rule 8): looping 0.5 to 1.0 s with a
/// step on the volume at 0.75 s (0.25 before, 1 after), the value jumps
/// back to the loop start's on the wrap frame itself, with no glide.
#[test]
fn a_loop_wrap_jumps_on_the_frame() {
    let dir = tempfile::tempdir().expect("a folder");
    for block in [64, 333] {
        let engine = studio_engine::start(Config {
            output: Output::Offline,
            block_frames: block,
            ..Config::default()
        })
        .expect("offline opens");
        let path = dir.path().join("steady.wav");
        if !path.exists() {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            };
            let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
            for _ in 0..2 * RATE {
                writer.write_sample(LEVEL).expect("write");
            }
            writer.finalize().expect("finish the wav");
        }
        super_run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Steady"),
            }),
        );
        super_run(
            &engine,
            ProjectAction::Item(ItemAction::AddItem {
                item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
            }),
        );
        let step = vec![
            Point {
                shape: Shape::Square,
                ..Point::new(0.0, 0.25)
            },
            Point::new(0.75, 1.0),
        ];
        super_run(
            &engine,
            ProjectAction::Automation(AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points: step,
                    ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
                },
            }),
        );
        super_run(
            &engine,
            ProjectAction::Automation(AutomationAction::SetTrackMode {
                owner: automation::ModeOwner::Track(TrackId(1)),
                mode: Mode::Read,
            }),
        );
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        engine
            .transport
            .execute(TransportAction::SetLoopRange { start: 0.5, end: 1.0 })
            .unwrap();
        engine.transport.execute(TransportAction::SetLooping { on: true }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        let wav = engine.render_wav(u64::from(RATE) * 3 / 2).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
        let heard: Vec<f32> = reader.samples::<f32>().step_by(2).map(|s| s.expect("a sample")).collect();
        let (low, high) = (LEVEL * 0.25, LEVEL);
        // 0.75 s is frame 36,000; the wrap from 1.0 back to 0.5 is frame 48,000.
        assert_eq!((heard[35_999], heard[36_000]), (low, high), "at {block}: the step on its frame");
        assert_eq!(
            (heard[47_999], heard[48_000]),
            (high, low),
            "at {block}: the wrap jumps on its frame"
        );
        assert_eq!(heard[48_000 + 11_999], low, "at {block}: 0.5 to 0.75 again");
        assert_eq!(heard[48_000 + 12_000], high, "at {block}: and the step again");
    }
}
