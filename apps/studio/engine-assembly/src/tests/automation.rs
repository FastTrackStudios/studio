//! Automation through the assembly: an envelope added with the project's
//! own actions plays in the render on its frames, whatever the engine's
//! block size. A volume ramp from 0 to -12 dB over a second on a track of a
//! steady level is the curve sample for sample at blocks of 32 to 1024; a
//! step lands on its frame.

use super::studio_parts;
use std::path::Path;

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
use curve::{Point, Shape};

/// A strip's fader's automation block, seconds (`strip_fader::BLOCK_FRAMES`).
const FADER_BLOCK: f64 = strip_fader::BLOCK_FRAMES as f64 / RATE as f64;
use crate::{Config, Engine, EngineAction, Output};
use item::{ItemAction, ItemId};
use project::{Project, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;
const LEVEL: f32 = 0.5;

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// An offline engine of `block` frames playing from its first frame, the
/// metronome off, nothing faded in: a curve is heard whole from frame 0.
fn playing(block: u32) -> Engine {
    let config = Config {
        output: Output::Offline,
        block_frames: block,
        ..Config::default()
    };
    studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .expect("the offline output always opens")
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
    left_of(&steady(dir, block, envelope, mode), frames)
}

/// The next `frames` `engine` plays, left.
fn left_of(engine: &Engine, frames: u64) -> Vec<f32> {
    let wav = engine.render_wav(frames).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// [`render_in`]'s engine, with nothing rendered yet.
fn steady(dir: &Path, block: u32, envelope: Envelope, mode: Mode) -> Engine {
    let engine = playing(block);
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
    engine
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

/// A square's step is REAPER's: a straight line over the 192 frames
/// (`curve::STEP_RAMP_SECONDS`) before its point, at its new value from the
/// point's frame on, at every block size.
#[test]
fn a_step_ramps_over_the_4_ms_before_it_and_lands_on_its_frame() {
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
        assert_eq!(heard[24_000 - 193], LEVEL, "blocks of {block}: full until the ramp");
        for k in 1..192 {
            let want = LEVEL * (1.0 - 0.75 * k as f32 / 192.0);
            assert!(
                (heard[24_000 - 192 + k] - want).abs() < 1e-6,
                "blocks of {block}, ramp frame {k}: {} against {want}",
                heard[24_000 - 192 + k]
            );
        }
        assert_eq!(heard[24_000], LEVEL * 0.25, "blocks of {block}: on its frame");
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
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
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
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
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

/// A trim envelope (REAPER's `VOLENV3`) turns the track down on top of its
/// volume envelope, in read as in trim-read: it never replaces the fader.
#[test]
fn a_trim_envelope_multiplies_the_volume_whatever_the_mode() {
    let dir = tempfile::tempdir().expect("a folder");
    let trim = Envelope {
        points: vec![Point::new(0.0, 0.5)],
        ..Envelope::new(
            EnvelopeId(1),
            parameters::Address::new(parameters::Holder::Track(1), parameters::strip::TRIM_VOLUME),
        )
    };
    for mode in [Mode::TrimRead, Mode::Read] {
        let heard = render_in(dir.path(), 128, trim.clone(), mode, 4_800);
        assert!(heard.iter().all(|s| (s - LEVEL * 0.5).abs() < 1e-6), "{mode:?}: {:?}", &heard[..4]);
    }
}

/// A mix snapshot placed in the song is the curve sample for sample, at
/// every block size, offline as in playback: both play the strip's lanes.
#[test]
fn a_placed_snapshot_glides_from_its_own_frame_at_every_block_size() {
    let dir = tempfile::tempdir().expect("a folder");
    let id = mix_snapshot::SnapshotId(1);
    let place = |at, glide| ProjectAction::Snapshot(mix_snapshot::SnapshotAction::PlaceSnapshot { id, at, glide });
    let fader = |gain| {
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain,
        })
    };
    let expected: Vec<f32> = (0..48_000)
        .map(|n| {
            let there = ((f64::from(n) / 48_000.0 - 0.25) / 0.5).clamp(0.0, 1.0);
            LEVEL * (1.0 - 0.75 * there) as f32
        })
        .collect();
    for block in [64, 333, 1024] {
        // A bypassed envelope plays nothing: the snapshot has the fader.
        let bypassed = Envelope {
            bypassed: true,
            points: vec![Point::new(0.0, 0.1)],
            ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
        };
        let engine = steady(dir.path(), block, bypassed, Mode::Read);
        run(&engine, fader(0.25));
        let take = mix_snapshot::SnapshotAction::TakeSnapshot {
            id,
            name: "Low".into(),
            scope: None,
            only: None,
            parent: None,
        };
        run(&engine, ProjectAction::Snapshot(take));
        run(&engine, fader(1.0));
        run(&engine, place(0.25, 0.5));
        let heard = left_of(&engine, 48_000);
        let off = heard.iter().zip(&expected).position(|(a, b)| (a - b).abs() > 1e-6);
        if let Some(k) = off {
            panic!("blocks of {block}: frame {k}: {} against {}", heard[k], expected[k]);
        }
    }
}

/// A volume envelope multiplies its fader. Bypassed, it isn't played but
/// isn't gone either: the fader alone is heard, its points stay, and
/// switched on again it plays them.
#[test]
fn a_bypassed_envelope_keeps_its_points_and_plays_the_control() {
    const FADER: f32 = 0.25;
    let dir = tempfile::tempdir().expect("a folder");
    let envelope = Envelope {
        points: vec![Point::new(0.0, 0.5)],
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    let engine = steady(dir.path(), 128, envelope, Mode::Read);
    run(
        &engine,
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain: f64::from(FADER),
        }),
    );
    let points = || {
        engine
            .project
            .state()
            .automation
            .get(EnvelopeId(1))
            .expect("the envelope is there")
            .points
            .clone()
    };
    // Each stretch is read from its middle on: the fader has landed by then.
    let plays = |gain: f32, when: &str| {
        let heard = left_of(&engine, 9_600);
        assert!(
            heard[4_800..].iter().all(|s| (s - LEVEL * gain).abs() < 1e-6),
            "{when}: {} against {}",
            heard[9_599],
            LEVEL * gain
        );
    };
    plays(0.5 * FADER, "the envelope, times the fader");
    run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetEnvelopeBypassed {
            id: EnvelopeId(1),
            bypassed: true,
        }),
    );
    plays(FADER, "bypassed, the fader alone");
    assert_eq!(points(), [Point::new(0.0, 0.5)], "its points are kept");
    run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetEnvelopeBypassed {
            id: EnvelopeId(1),
            bypassed: false,
        }),
    );
    plays(0.5 * FADER, "played again, the envelope times the fader");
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
    let engine = playing(block);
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
/// rendered through the engine, minus what the curve says as a strip's
/// fader draws it (`value_at_in_blocks` on REAPER's 512-frame grid: a
/// square ramped into its step, a slow or fast shape straight through each
/// block) leaves a residual under −140 dBFS at every block size.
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
                    let gain = curve::value_at_in_blocks(points, n as f64 / f64::from(RATE), FADER_BLOCK).expect("points") as f32;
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
    use automation::generate::Generator;
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, PoolId};
    use curve::Wave;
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
            let engine = playing(block);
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
    let engine = studio_parts::start(Config {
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

/// A track in touch with no envelope: a hand on its fader while it plays
/// makes one from the fader's own value and writes the pass on it, one
/// undo step for both. In trim/read, or stopped, a touch makes none.
#[test]
fn a_touch_on_a_fader_never_automated_writes_an_envelope_of_its_own_as_one_step() {
    use automation_writing::WritingAction;
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let run = |engine: &Engine, action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    let ride = |engine: &Engine| {
        let touch = run(
            engine,
            WritingAction::BeginTouch {
                address: volume.clone(),
                at: Some(0.2),
            },
        )
        .expect("a touch");
        let touch: automation_writing::Touch = serde_json::from_value(touch).expect("a touch");
        run(
            engine,
            WritingAction::TouchValue {
                touch,
                value: 0.25,
                at: Some(0.3),
            },
        );
        run(engine, WritingAction::EndTouch { touch, at: Some(0.4) });
    };
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .expect("offline opens");
    super_run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    super_run(
        &engine,
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain: 0.5,
        }),
    );
    engine.transport.execute(TransportAction::Play).unwrap();
    ride(&engine);
    assert!(engine.project.state().automation.envelopes().is_empty(), "read writes nothing");
    assert_eq!(
        engine.project.state().mixer.strip(TrackId(1)).gain,
        0.5,
        "nor edits the strip as it's held"
    );
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Touch,
        }),
    );
    let before = engine.project.state().automation.clone();
    ride(&engine);
    let after = engine.project.state().automation.clone();
    let written = after.on(&volume).expect("an envelope of its own");
    assert_eq!(written.value_at(0.1), Some(0.5), "the fader's own value before the hand");
    assert_eq!(written.value_at(0.3), Some(0.25), "the hand's");
    assert_eq!(written.value_at(1.0), Some(0.5), "and back after it");
    assert_eq!(
        engine.project.state().mixer.strip(TrackId(1)).gain,
        1.0,
        "played times the strip: its level is the envelope's now"
    );
    super_run(&engine, ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(engine.project.state().automation, before, "one undo takes both back");
    assert_eq!(engine.project.state().mixer.strip(TrackId(1)).gain, 0.5, "and the strip's level");
}

/// A track whose envelopes were shown before it was ever ridden, one with
/// nothing in it: the ride is the first of it, from the fader's own value,
/// one undo step. And one counted in beats is written where it's played.
#[test]
fn a_ride_is_written_in_an_envelope_shown_with_nothing_in_it_and_in_one_that_counts_beats() {
    use automation_writing::WritingAction;
    let volume: parameters::Address = Target::Volume(TrackId(1)).into();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .expect("offline opens");
    let run = |action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    let ride = |from: f64, value: f64| {
        let begin = WritingAction::BeginTouch {
            address: volume.clone(),
            at: Some(from),
        };
        let touch: automation_writing::Touch = serde_json::from_value(run(begin).expect("a touch")).expect("a touch");
        for (at, value) in [(from, value), (from + 0.1, value)] {
            run(WritingAction::TouchValue {
                touch,
                value,
                at: Some(at),
            });
        }
        run(WritingAction::EndTouch {
            touch,
            at: Some(from + 0.2),
        });
    };
    let heard = |at: f64| {
        let state = engine.project.state();
        let points = state.automation.on(&volume).expect("its envelope").points_in_seconds(&state.tempo);
        curve::value_at(&points, at).expect("a value")
    };
    super_run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    super_run(
        &engine,
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain: 0.5,
        }),
    );
    // Unarmed, as it was made before: nothing in it to keep.
    let envelope = Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)));
    super_run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Touch,
        }),
    );
    let before = engine.project.state().automation.clone();
    engine.transport.execute(TransportAction::Play).unwrap();
    ride(1.0, 0.25);
    let written = engine.project.state();
    assert_eq!(written.automation.envelopes().len(), 1, "in the one shown");
    assert!(written.automation.get(EnvelopeId(1)).unwrap().armed);
    assert_eq!((heard(0.5), heard(1.1), heard(3.0)), (0.5, 0.25, 0.5));
    assert_eq!(written.mixer.strip(TrackId(1)).gain, 1.0, "its level is the envelope's now");
    super_run(&engine, ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(engine.project.state().automation, before, "one undo takes the ride back");
    super_run(&engine, ProjectAction::History(project::HistoryAction::Redo));

    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetEnvelopeTime {
            id: EnvelopeId(1),
            time: automation::EnvelopeTime::Beats,
            tempo: written.tempo.clone(),
        }),
    );
    ride(4.0, 0.125);
    assert_eq!((heard(1.1), heard(3.9), heard(4.1), heard(8.0)), (0.25, 0.5, 0.125, 0.5));
}

/// A fader at a half, ridden to a quarter: before, under and after the hand
/// the track is heard at what the fader showed, never at the two multiplied;
/// and a second ride, over the envelope of a strip not at unity, is held at
/// what the pass plays back.
#[test]
fn a_ride_is_heard_as_the_fader_showed_it_and_plays_back_the_same() {
    use automation_writing::WritingAction;
    let dir = tempfile::tempdir().expect("a folder");
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let run = |engine: &Engine, action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    let level = |samples: &[f32]| (f64::from(*samples.last().expect("samples") / LEVEL) * 1_000.0).round() / 1_000.0;
    // An envelope on another control: the volume has none.
    let elsewhere = Envelope::new(EnvelopeId(9), Target::Width(TrackId(1)));
    let engine = steady(dir.path(), 256, elsewhere, Mode::Touch);
    let strip = |gain: f64| {
        super_run(
            &engine,
            ProjectAction::Mixer(mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(TrackId(1)),
                gain,
            }),
        )
    };
    strip(0.5);
    assert_eq!(level(&left_of(&engine, 9_600)), 0.5, "0.2 s: the fader's own");
    let ride = |value: f64| {
        let touch: automation_writing::Touch = serde_json::from_value(
            run(
                &engine,
                WritingAction::BeginTouch {
                    address: volume.clone(),
                    at: None,
                },
            )
            .expect("a touch"),
        )
        .expect("a touch");
        run(&engine, WritingAction::TouchValue { touch, value, at: None });
        let held = level(&left_of(&engine, 9_600));
        run(&engine, WritingAction::EndTouch { touch, at: None });
        held
    };
    assert_eq!(ride(0.25), 0.25, "under the hand");
    assert_eq!(
        level(&left_of(&engine, 24_000)),
        0.5,
        "let go: back where the fader was, not half of it"
    );
    // The strip trimmed under its envelope: a hand on it is heard as written.
    strip(0.5);
    let at = engine.playhead();
    let held = ride(0.8);
    assert_eq!(held, 0.4, "0.8 of the envelope through a strip at a half");
    engine
        .transport
        .execute(TransportAction::Seek { seconds: at + 0.05 })
        .expect("back");
    assert_eq!(level(&left_of(&engine, 2_400)), held, "played back as it was heard");
}

/// A window that collects its passes is handed its hand's ride to write
/// itself (its person's step to undo); another person's isn't given to it,
/// and with no window asking the engine writes it.
#[test]
fn a_ride_is_left_for_the_window_whose_hand_it_was() {
    use automation_writing::WritingAction;
    let someone = |n| session::Author {
        person: session::PersonId(n),
        device: session::DeviceId(n),
    };
    let (rider, other) = (session::Author::LOCAL, someone(77));
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let ride = |engine: &Engine, by: session::Author| {
        let run = |action: WritingAction| {
            engine
                .run(actions::Request {
                    by,
                    action: actions::Action::AutomationWriting(action),
                })
                .expect("writes")
        };
        let touch: automation_writing::Touch = serde_json::from_value(
            run(WritingAction::BeginTouch {
                address: volume.clone(),
                at: Some(0.2),
            })
            .expect("a touch"),
        )
        .expect("a touch");
        run(WritingAction::TouchValue {
            touch,
            value: 0.25,
            at: Some(0.3),
        });
        // Its window is told while the hand is on it, with the lane to draw it on.
        let mut seen = Vec::new();
        let made = engine.riding(&mut seen).expect("something new");
        assert_eq!((seen.len(), &seen[0].address, seen[0].held), (1, &volume, Some(0.25)));
        assert_eq!(seen[0].values.last().map(|(_, value)| *value), Some(0.25));
        let song = engine.project.state().automation;
        assert!(song.on(&volume).is_some() || made.iter().any(|envelope| envelope.target == volume));
        assert!(engine.riding(&mut seen).is_none(), "told once");
        run(WritingAction::EndTouch { touch, at: Some(0.4) });
    };
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 256,
        ..Config::default()
    })
    .expect("offline opens");
    super_run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Touch,
        }),
    );
    engine.transport.execute(TransportAction::Play).unwrap();

    assert!(engine.take_passes(rider).is_empty(), "nothing ridden yet");
    ride(&engine, rider);
    assert!(engine.project.state().automation.on(&volume).is_none(), "left for its window");
    assert!(engine.take_passes(other).is_empty(), "not another person's");
    let passes = engine.take_passes(rider);
    assert_eq!(passes.len(), 1, "one ride, one step: {passes:?}");
    assert!(engine.take_passes(rider).is_empty(), "handed over once");
    engine
        .project
        .execute_all(passes.into_iter().next().expect("one"))
        .expect("the step runs");
    assert_eq!(
        engine.project.state().automation.on(&volume).expect("written").value_at(0.3),
        Some(0.25),
        "the hand's"
    );

    let agent = someone(5);
    ride(&engine, agent);
    assert!(
        engine.take_passes(agent).is_empty(),
        "no window of theirs was asking: the engine wrote it"
    );
}

/// Volume lanes shown and not yet drawn on, their tracks in Touch, two
/// faders ridden together: each ride is written on its lane from the
/// fader's own level, and one undo takes both back. With one of the tracks
/// deleted under the hands, the other's ride is still written.
#[test]
fn rides_let_go_of_together_are_written_on_the_lanes_shown_as_one_step() {
    use automation_writing::WritingAction;
    let volume = |track: u64| {
        parameters::Address::new(
            parameters::Holder::Track(track),
            parameters::ParameterId::from(parameters::strip::VOLUME),
        )
    };
    let engine = playing(256);
    for track in [1, 2] {
        super_run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(track), "Steady"),
            }),
        );
        super_run(
            &engine,
            ProjectAction::Mixer(mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(TrackId(track)),
                gain: 0.5,
            }),
        );
        // As the track's envelope button leaves it, and an older song's: not armed.
        let envelope = Envelope {
            armed: track == 1,
            visible: true,
            ..Envelope::new(EnvelopeId(track), Target::Volume(TrackId(track)))
        };
        super_run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
        super_run(
            &engine,
            ProjectAction::Automation(AutomationAction::SetTrackMode {
                owner: automation::ModeOwner::Track(TrackId(track)),
                mode: Mode::Latch,
            }),
        );
    }
    let run = |action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    // Both latched a quarter down; what's left of them is written at the stop.
    let ride = || {
        engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
        // The first time it plays already.
        let _ = engine.transport.execute(TransportAction::Play);
        for track in [1, 2] {
            let begun = run(WritingAction::BeginTouch {
                address: volume(track),
                at: Some(0.2),
            });
            let touch: automation_writing::Touch = serde_json::from_value(begun.expect("a touch")).expect("a touch");
            run(WritingAction::TouchValue {
                touch,
                value: 0.25,
                at: Some(0.2),
            });
            run(WritingAction::EndTouch { touch, at: Some(0.3) });
        }
        engine.render_wav(24_000).expect("renders");
    };
    let before = engine.project.state();
    ride();
    engine.transport.execute(TransportAction::Stop).unwrap();
    engine.writing_tick();
    let after = engine.project.state();
    for track in [1, 2] {
        let written = after.automation.on(&volume(track)).expect("its lane");
        assert!(written.armed, "track {track}");
        assert_eq!(
            (written.value_at(0.1), written.value_at(0.25)),
            (Some(0.5), Some(0.25)),
            "track {track}"
        );
        assert_eq!(after.mixer.strip(TrackId(track)).gain, 1.0, "its level is the envelope's now");
    }
    super_run(&engine, ProjectAction::History(project::HistoryAction::Undo));
    let undone = engine.project.state();
    assert_eq!(
        (&undone.automation, &undone.mixer),
        (&before.automation, &before.mixer),
        "one undo, both back"
    );

    ride();
    super_run(&engine, ProjectAction::Track(TrackAction::RemoveTrack { id: TrackId(1) }));
    engine.transport.execute(TransportAction::Stop).unwrap();
    engine.writing_tick();
    let left = engine.project.state();
    let written = left.automation.on(&volume(2)).expect("its lane");
    assert_eq!(written.value_at(0.25), Some(0.25), "the other's is lost with it");
}

/// Played from a window (its transport, no action of the engine's), a
/// fader held in trim/read is heard at the value the hand holds, and back
/// at its own once let go, with nothing in the document.
#[test]
fn a_fader_held_while_it_plays_is_heard_at_the_hands_value() {
    use automation_writing::WritingAction;
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("steady.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut wav = hound::WavWriter::create(&path, spec).expect("create the wav");
    for _ in 0..4 * RATE {
        wav.write_sample(LEVEL).expect("write");
    }
    wav.finalize().expect("finish the wav");
    let engine = playing(256);
    super_run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Steady"),
        }),
    );
    super_run(
        &engine,
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain: 0.5,
        }),
    );
    super_run(
        &engine,
        ProjectAction::Item(ItemAction::AddItem {
            item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 4.0),
        }),
    );
    let level = |engine: &Engine| {
        let wav = engine.render_wav(u64::from(RATE / 2)).expect("renders");
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
        reader.samples::<f32>().last().expect("sound").expect("a sample")
    };
    let own = level(&engine);
    let writing = |action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let touch = writing(WritingAction::BeginTouch { address: volume, at: None }).expect("a touch");
    let touch: automation_writing::Touch = serde_json::from_value(touch).expect("a touch");
    writing(WritingAction::TouchValue {
        touch,
        value: 0.25,
        at: None,
    });
    let held = level(&engine);
    writing(WritingAction::EndTouch { touch, at: None });
    let after = level(&engine);
    assert!((held / own - 0.5).abs() < 1e-3, "heard at the hand's: {held} against {own}");
    assert!((after / own - 1.0).abs() < 1e-3, "and back: {after}");
    assert_eq!(engine.project.state().mixer.strip(TrackId(1)).gain, 0.5);
}

fn super_run(engine: &Engine, action: ProjectAction) {
    run(engine, action);
}

/// Heard where drawn (automation 13, rule 8): looping 0.5 to 1.0 s with a
/// step on the volume at 0.75 s (0.25 before, 1 after, ramped over the
/// 4 ms before it as REAPER's is), the value jumps back to the loop start's
/// on the wrap frame itself, with no glide.
#[test]
fn a_loop_wrap_jumps_on_the_frame() {
    let dir = tempfile::tempdir().expect("a folder");
    for block in [64, 333] {
        let engine = studio_parts::start(Config {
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
        assert_eq!(
            (heard[36_000 - 192], heard[36_000]),
            (low, high),
            "at {block}: the step ramped into, on its frame"
        );
        assert_eq!(
            (heard[47_999], heard[48_000]),
            (high, low),
            "at {block}: the wrap jumps on its frame"
        );
        assert_eq!(heard[48_000 + 12_000 - 192], low, "at {block}: 0.5 to 0.75 again");
        assert_eq!(heard[48_000 + 12_000], high, "at {block}: and the step again");
    }
}

/// What a VCA's lead (track 2, silent itself) is set to, for [`under_a_vca`].
#[derive(Default)]
struct Lead {
    gain: Option<f64>,
    pan: Option<f64>,
    muted: bool,
    volume: Vec<Point>,
    mute: Vec<Point>,
    /// Track 1 follows before its effects.
    pre_fx: bool,
    /// An `fts:` effect on track 1.
    effect: Option<&'static str>,
}

/// Track 1 playing two seconds of a steady `level`, following a VCA led by
/// track 2 as `lead` sets it, in an engine of 128 frames: the first
/// `frames` played, left and right.
fn under_a_vca(dir: &Path, level: f32, lead: &Lead, frames: u64) -> (Vec<f32>, Vec<f32>) {
    use group::{GroupAction, GroupId, Modifier};
    use mixer::{MixerAction, StripId};
    let engine = playing(128);
    let path = dir.join(format!("steady-{level}.wav"));
    if !path.exists() {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
        for _ in 0..2 * RATE {
            writer.write_sample(level).expect("write");
        }
        writer.finalize().expect("finish the wav");
    }
    for (id, name) in [(1, "Follower"), (2, "Lead")] {
        run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(id), name),
            }),
        );
    }
    let item = AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    if let Some(effect) = lead.effect {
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
    let group = GroupId(1);
    let lead_strip = StripId::Track(TrackId(2));
    let mut actions = vec![
        ProjectAction::Group(GroupAction::CreateGroup {
            id: group,
            name: "VCA".into(),
            linked: Some(Default::default()),
        }),
        ProjectAction::Group(GroupAction::AssignVca {
            id: group,
            track: TrackId(2),
            lead: true,
        }),
        ProjectAction::Group(GroupAction::AssignVca {
            id: group,
            track: TrackId(1),
            lead: false,
        }),
    ];
    if lead.pre_fx {
        actions.push(ProjectAction::Group(GroupAction::SetModifier {
            id: group,
            track: TrackId(1),
            modifier: Modifier::VcaPreFx,
            on: true,
        }));
    }
    actions.extend(
        lead.gain
            .map(|gain| ProjectAction::Mixer(mixer::MixerAction::SetVolume { id: lead_strip, gain })),
    );
    actions.extend(
        lead.pan
            .map(|pan| ProjectAction::Mixer(MixerAction::SetPan { id: lead_strip, pan })),
    );
    if lead.muted {
        actions.push(ProjectAction::Mixer(MixerAction::SetMute {
            id: lead_strip,
            muted: true,
        }));
    }
    for (n, (points, target)) in [(&lead.volume, Target::Volume(TrackId(2))), (&lead.mute, Target::Mute(TrackId(2)))]
        .into_iter()
        .enumerate()
    {
        if !points.is_empty() {
            let envelope = Envelope {
                points: points.clone(),
                ..Envelope::new(EnvelopeId(n as u64 + 1), target)
            };
            actions.push(ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
        }
    }
    for action in actions {
        run(&engine, action);
    }
    let wav = engine.render_wav(frames).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    let samples: Vec<f32> = reader.samples::<f32>().map(|sample| sample.expect("a sample")).collect();
    (
        samples.iter().step_by(2).copied().collect(),
        samples.iter().skip(1).step_by(2).copied().collect(),
    )
}

/// The level in the middle of `heard`.
fn middle(heard: &[f32]) -> f32 {
    heard[heard.len() / 2]
}

#[test]
fn a_vca_lead_s_fader_and_volume_envelope_both_reach_its_follower() {
    // REAPER 7, measured: a follower of a lead at 0.5 plays at 0.5, and
    // under a lead whose volume envelope is at 0.5 at 0.5 again; both, 0.25.
    let dir = tempfile::tempdir().expect("a folder");
    let level = |lead: Lead| middle(&under_a_vca(dir.path(), LEVEL, &lead, 4_800).0);
    let fader = level(Lead {
        gain: Some(2.0),
        ..Lead::default()
    });
    assert!((fader - LEVEL * 2.0).abs() < 1e-5, "the lead's fader: {fader}");
    let envelope = level(Lead {
        volume: vec![Point::new(0.0, 0.5)],
        ..Lead::default()
    });
    assert!((envelope - LEVEL * 0.5).abs() < 1e-5, "the lead's envelope: {envelope}");
    let both = level(Lead {
        gain: Some(0.5),
        volume: vec![Point::new(0.0, 0.5)],
        ..Lead::default()
    });
    assert!((both - LEVEL * 0.25).abs() < 1e-5, "both: {both}");
}

#[test]
fn a_vca_lead_s_pan_and_mute_button_leave_its_follower_as_it_was() {
    // REAPER 7, measured: a lead panned hard left, or muted (silent
    // itself), leaves its follower centred and playing.
    let dir = tempfile::tempdir().expect("a folder");
    let alone = under_a_vca(dir.path(), LEVEL, &Lead::default(), 4_800);
    let panned = under_a_vca(
        dir.path(),
        LEVEL,
        &Lead {
            pan: Some(-1.0),
            ..Lead::default()
        },
        4_800,
    );
    assert_eq!(
        (middle(&panned.0), middle(&panned.1)),
        (middle(&alone.0), middle(&alone.1)),
        "the lead's pan"
    );
    let muted = under_a_vca(
        dir.path(),
        LEVEL,
        &Lead {
            muted: true,
            ..Lead::default()
        },
        4_800,
    );
    assert_eq!(middle(&muted.0), middle(&alone.0), "the lead's mute button");
    assert!(middle(&alone.0) > 0.1, "it plays");
}

#[test]
fn a_vca_lead_s_mute_envelope_mutes_its_follower() {
    // REAPER 7, measured: a lead's mute envelope muting from 1 s silences
    // its follower from 1 s.
    let dir = tempfile::tempdir().expect("a folder");
    let mute = vec![
        Point {
            shape: Shape::Square,
            ..Point::new(0.0, 0.0)
        },
        Point {
            shape: Shape::Square,
            ..Point::new(0.05, 1.0)
        },
    ];
    let (heard, _) = under_a_vca(dir.path(), LEVEL, &Lead { mute, ..Lead::default() }, 4_800);
    assert!((heard[1_000] - LEVEL).abs() < 1e-6, "before: {}", heard[1_000]);
    assert!(heard[3_000..].iter().all(|s| *s == 0.0), "after: {}", heard[3_000]);
}

#[test]
fn a_pre_fx_vca_follower_takes_its_lead_s_volume_before_its_effects() {
    // REAPER 7, measured through a distortion: a pre-FX follower of a lead
    // at 0.5 is the source at half into the effect, not the effect halved.
    let dir = tempfile::tempdir().expect("a folder");
    let through = |level: f32, lead: Lead| {
        under_a_vca(
            dir.path(),
            level,
            &Lead {
                effect: Some("fts:saturation"),
                ..lead
            },
            4_800,
        )
        .0
    };
    let pre = through(
        0.9,
        Lead {
            gain: Some(0.5),
            pre_fx: true,
            ..Lead::default()
        },
    );
    let quieter = through(0.45, Lead::default());
    let post = through(
        0.9,
        Lead {
            gain: Some(0.5),
            ..Lead::default()
        },
    );
    let differs = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(middle(&pre).abs() > 0.01, "it plays");
    assert!(differs(&pre, &quieter) <= 1e-6, "pre-FX: {}", differs(&pre, &quieter));
    assert!(
        differs(&post, &quieter) > 1e-3,
        "post-FX isn't the same through a saturation: {}",
        differs(&post, &quieter)
    );
}

#[test]
fn several_vca_leads_envelopes_play_as_their_product() {
    use strip_fader::Lane;
    let half = Lane {
        points: vec![Point::new(0.0, 0.5)],
        scaling: curve::Scaling::Amplitude,
    };
    let ramp = Lane {
        points: vec![Point::new(0.0, 1.0), Point::new(1.0, 0.0)],
        scaling: curve::Scaling::Amplitude,
    };
    let alone = strip_fader::strips::multiplied(vec![ramp.clone()]).expect("one lane");
    assert_eq!(alone, ramp, "one lead's envelope plays as it is");
    let both = strip_fader::strips::multiplied(vec![half, ramp]).expect("a product");
    for (at, gain) in [(0.0, 0.5), (0.25, 0.375), (0.5, 0.25), (1.0, 0.0)] {
        let played = curve::value_at(&both.points, at).expect("a value");
        assert!((played - gain).abs() < 1e-9, "at {at}: {played}");
    }
    assert!(strip_fader::strips::multiplied(Vec::new()).is_none());
}

#[test]
fn several_vca_leads_mute_envelopes_mute_wherever_one_does() {
    use strip_fader::Lane;
    let steps = |points: &[(f64, f64)]| Lane {
        points: points
            .iter()
            .map(|(at, value)| Point {
                shape: Shape::Square,
                ..Point::new(*at, *value)
            })
            .collect(),
        scaling: curve::Scaling::Amplitude,
    };
    let early = steps(&[(0.0, 1.0), (1.0, 0.0)]);
    let late = steps(&[(0.0, 0.0), (2.0, 1.0)]);
    assert_eq!(
        strip_fader::strips::any_muting(vec![early.clone()]),
        Some(early.clone()),
        "one lead's as it is"
    );
    let both = strip_fader::strips::any_muting(vec![early, late]).expect("a lane");
    for (at, muted) in [(0.5, true), (1.5, false), (2.5, true)] {
        let value = curve::value_at(&both.points, at).expect("a value");
        assert_eq!(value > 0.5, muted, "at {at}");
    }
}

/// A person taking a track out of latch while it's written ends the pass
/// there: found by the tick, which reads the project only when it changed.
#[test]
fn a_mode_changed_while_a_ride_is_written_ends_it() {
    use automation_writing::WritingAction;
    let dir = tempfile::tempdir().expect("a folder");
    let volume = parameters::Address::new(
        parameters::Holder::Track(1),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let engine = steady(
        dir.path(),
        256,
        Envelope::new(EnvelopeId(9), Target::Width(TrackId(1))),
        Mode::Latch,
    );
    let run = |action: WritingAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    left_of(&engine, 4_800);
    let touch: automation_writing::Touch = serde_json::from_value(
        run(WritingAction::BeginTouch {
            address: volume.clone(),
            at: None,
        })
        .expect("a touch"),
    )
    .expect("a touch");
    run(WritingAction::TouchValue {
        touch,
        value: 0.25,
        at: None,
    });
    left_of(&engine, 4_800);
    run(WritingAction::EndTouch { touch, at: None });
    engine.writing_tick();
    left_of(&engine, 4_800);
    engine.writing_tick();
    let written = |engine: &Engine| engine.project.state().automation.on(&volume).is_some();
    assert!(!written(&engine), "latched: written on");
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Read,
        }),
    );
    engine.writing_tick();
    assert!(written(&engine), "the pass ended and is in the song");
}

/// [`steady`] through an equaliser (block 10) in `mode`, and its output gain.
fn through_an_equaliser(dir: &Path, mode: Mode) -> (Engine, parameters::Parameter) {
    let elsewhere = Envelope::new(EnvelopeId(9), Target::Width(TrackId(1)));
    let engine = steady(dir, 256, elsewhere, mode);
    let eq = plugin_host::PluginId::parse("fts:eq").expect("an id");
    let block = signal::Block::new("10", signal::BlockKind::from_processor(&eq, String::new()));
    let listed = crate::effects::parameters_of(&block, &engine.built_ins()).expect("the equaliser's");
    on_track_1(
        &engine,
        signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        },
    );
    let id = parameters::ParameterId::name("output_gain");
    let gain = listed.into_iter().find(|each| each.id == id).expect("its output gain");
    (engine, gain)
}

fn on_track_1(engine: &Engine, action: signal::ChainAction) {
    let owner = effect_chains::Owner::Track(TrackId(1));
    super_run(engine, ProjectAction::Effects(effect_chains::EffectsAction { owner, action }));
}

/// What [`steady`] is heard at `frames` on, dB from its own level.
fn heard_after(engine: &Engine, frames: u64) -> f64 {
    20.0 * f64::from(*left_of(engine, frames).last().expect("samples") / LEVEL).log10()
}

/// The equaliser's output gain swung by a square, a second up and a second
/// down, `depth` each way.
fn swung(depth: f64) -> signal::ChainAction {
    signal::ChainAction::SetModulation {
        layer: signal::MAIN.into(),
        block: "10".into(),
        route: parameter_modulation::Route {
            id: 1,
            source: parameter_modulation::Source::Wave {
                wave: curve::Wave::Square,
                rate: parameter_modulation::Rate::Hertz(1.0),
                phase: 0.0,
            },
            parameter: "output_gain".into(),
            depth,
            bipolar: true,
            enabled: true,
        },
    }
}

/// A route on a block swings its parameter around what it's set to, from
/// where the song is; taken off, the parameter is where it was set.
#[test]
fn a_wave_swings_a_knob_around_where_it_is_set() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, gain) = through_an_equaliser(dir.path(), Mode::Read);
    let six = gain.normalize(0.0).get() - gain.normalize(-6.0).get();
    on_track_1(&engine, swung(six));
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("back");
    let up = heard_after(&engine, 19_200);
    let down = heard_after(&engine, 24_000);
    assert!((up - 6.0).abs() < 0.1 && (down + 6.0).abs() < 0.1, "{up} dB, then {down} dB");
    let rings = engine.rings_on(10);
    let [(id, ring)] = &rings[..] else { panic!("one: {rings:?}") };
    assert_eq!(*id, gain.id);
    assert!(
        (f64::from(ring.base) - gain.normalize(0.0).get()).abs() < 1e-6,
        "around 0 dB: {ring:?}"
    );
    let block = |engine: &Engine| engine.project.state().effects.block(10).expect("the equaliser").2.clone();
    assert!(block(&engine).params.is_empty(), "nothing is written in it");
    on_track_1(
        &engine,
        signal::ChainAction::RemoveModulation {
            layer: signal::MAIN.into(),
            block: "10".into(),
            id: 1,
        },
    );
    let still = heard_after(&engine, 9_600);
    assert!(still.abs() < 0.1, "back where it was set: {still} dB");
}

/// A hand on a swung knob sets what it swings around: that is what is
/// written, never the swing.
#[test]
fn modulation_is_never_written_by_a_touch_pass() {
    use automation_writing::WritingAction;
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, gain) = through_an_equaliser(dir.path(), Mode::Touch);
    on_track_1(&engine, swung(0.05));
    let address = parameters::Address::new(parameters::Holder::Slot(10), gain.id.clone());
    let run = |action: WritingAction| {
        let action = actions::Action::AutomationWriting(action);
        let by = session::Author::LOCAL;
        engine.run(actions::Request { by, action }).expect("writes")
    };
    left_of(&engine, 4_800);
    let begun = run(WritingAction::BeginTouch {
        address: address.clone(),
        at: None,
    });
    let touch: automation_writing::Touch = serde_json::from_value(begun.expect("a touch")).expect("a touch");
    let value = gain.normalize(-12.0).get();
    run(WritingAction::TouchValue { touch, value, at: None });
    left_of(&engine, 24_000);
    run(WritingAction::EndTouch { touch, at: None });
    left_of(&engine, 9_600);
    let state = engine.project.state();
    let written = state.automation.on(&address).expect("written");
    let set = gain.normalize(0.0).get();
    for point in &written.points {
        let is = |wanted: f64| (point.value - wanted).abs() < 1e-9;
        assert!(is(value) || is(set), "{point:?}: neither the hand's {value} nor the knob's {set}");
    }
}

/// An envelope on a macro knob plays what turning the knob would set, on
/// everything it moves; the knob and what it moves stay as they were set.
#[test]
fn a_macro_knob_can_be_automated_and_still_drives_its_targets() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = through_an_equaliser(dir.path(), Mode::Read);
    let full = parameters::Normalized::new(1.0);
    let target = signal::MacroTarget {
        lane: signal::MAIN.into(),
        block: "10".into(),
        param: "output_gain".into(),
        min: -12.0,
        max: 0.0,
        middle: Some(signal::Middle { knob: full, value: 0.0 }),
        ..Default::default()
    };
    let knob = signal::Macro {
        name: "Down".into(),
        targets: vec![target],
        value: full,
        ..Default::default()
    };
    on_track_1(&engine, signal::ChainAction::PutMacro { knob, at: None });
    let address = parameters::Address::new(parameters::Holder::Track(1), parameters::names::macro_knob(1));
    let points = vec![Point::new(0.0, 1.0), Point::new(1.0, 0.0)];
    let envelope = Envelope {
        points,
        ..Envelope::new(EnvelopeId(20), address)
    };
    run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("back");
    let half = heard_after(&engine, 24_000);
    assert!((half + 6.0).abs() < 0.3, "half way down: {half} dB");
    let end = heard_after(&engine, 36_000);
    assert!((end + 12.0).abs() < 0.1, "all the way: {end} dB");
    // Turned by hand, the knob is still what drives it.
    let turn = signal::ChainAction::SetMacro {
        name: "Down".into(),
        value: parameters::Normalized::new(0.5),
    };
    on_track_1(&engine, turn);
    let state = engine.project.state();
    let (_, _, block) = state.effects.block(10).expect("the equaliser");
    assert!((block.params["output_gain"] + 6.0).abs() < 1e-3, "{:?}", block.params);
}

/// A patch change's named values turn the track's macro knobs of those names
/// from its start to the next that sets them (#1145): the knob stays as set.
#[test]
fn a_patch_changes_values_turn_the_tracks_knobs_from_its_start() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = through_an_equaliser(dir.path(), Mode::Read);
    let target = signal::MacroTarget {
        lane: signal::MAIN.into(),
        block: "10".into(),
        param: "output_gain".into(),
        min: -12.0,
        max: 0.0,
        middle: Some(signal::Middle {
            knob: parameters::Normalized::new(1.0),
            value: 0.0,
        }),
        ..Default::default()
    };
    let knob = signal::Macro {
        name: "Down".into(),
        targets: vec![target],
        value: parameters::Normalized::new(1.0),
        ..Default::default()
    };
    on_track_1(&engine, signal::ChainAction::PutMacro { knob, at: None });
    let change = |id: u64, position: f64, value: f64| {
        let change = patch_change::PatchChange {
            sound: "Verse".into(),
            values: vec![("Down".into(), value)],
        };
        let item = change.item(item::ItemId(id), TrackId(1), position, 0.5);
        run(&engine, item::ItemAction::AddItem { item }.into());
    };
    change(800, 0.5, 0.0);
    change(801, 1.0, 0.5);
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("back");
    for (db, when) in [(0.0, "before the first"), (-12.0, "from the first"), (-6.0, "from the second")] {
        let heard = heard_after(&engine, 23_000);
        assert!((heard - db).abs() < 0.3, "{when}: {heard} dB, not {db}");
    }
    let state = engine.project.state();
    let chain = state.effects.chain(effect_chains::Owner::Track(TrackId(1))).expect("its chain");
    assert_eq!(chain.macros[0].value.get(), 1.0, "the knob as it was set");
}

/// A knob of one of our own effects turned while the song plays, its track
/// in touch: heard under the hand, back at its own value once let go, and
/// played back where it was written, with the block's own value as it was.
#[test]
fn a_knob_of_our_own_effect_is_ridden_as_a_fader_is() {
    use automation_writing::WritingAction;
    let dir = tempfile::tempdir().expect("a folder");
    // An envelope on another control: the knob has none.
    let elsewhere = Envelope::new(EnvelopeId(9), Target::Width(TrackId(1)));
    let engine = steady(dir.path(), 256, elsewhere, Mode::Touch);
    let eq = plugin_host::PluginId::parse("fts:eq").expect("an id");
    let block = signal::Block::new("10", signal::BlockKind::from_processor(&eq, String::new()));
    let parameters = crate::effects::parameters_of(&block, &engine.built_ins()).expect("the equaliser's");
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    let owner = effect_chains::Owner::Track(TrackId(1));
    super_run(&engine, ProjectAction::Effects(effect_chains::EffectsAction { owner, action }));
    let id = parameters::ParameterId::name("output_gain");
    let gain = parameters.iter().find(|each| each.id == id).expect("its output gain");
    let output = parameters::Address::new(parameters::Holder::Slot(10), id);
    let run = |action: WritingAction| {
        let action = actions::Action::AutomationWriting(action);
        let by = session::Author::LOCAL;
        engine.run(actions::Request { by, action }).expect("writes")
    };
    let level = |frames: u64| f64::from(*left_of(&engine, frames).last().expect("samples") / LEVEL);
    let is = |heard: f64, db: f64, when: &str| {
        let wanted = 10f64.powf(db / 20.0);
        assert!((heard - wanted).abs() < 0.01, "{when}: {heard}, not {wanted}");
    };
    is(level(9_600), 0.0, "before");
    let named = |id: &str| parameters::Address::new(parameters::Holder::Slot(10), parameters::ParameterId::name(id));
    assert!(engine.rides(&output), "a knob");
    assert!(!engine.rides(&named(eq::id::PHASE_MODE)), "a switch is not");
    assert!(!engine.rides(&named("nothing")), "nor what it hasn't");
    let at = engine.playhead();
    let begun = run(WritingAction::BeginTouch {
        address: output.clone(),
        at: None,
    });
    let touch: automation_writing::Touch = serde_json::from_value(begun.expect("a touch")).expect("a touch");
    let value = gain.normalize(-12.0).get();
    run(WritingAction::TouchValue { touch, value, at: None });
    is(level(12_000), -12.0, "under the hand");
    assert_eq!(engine.held_on(10), [(output.parameter.clone(), value)], "shown so");
    run(WritingAction::EndTouch { touch, at: None });
    is(level(24_000), 0.0, "let go");
    assert_eq!(engine.held_on(10), []);
    let state = engine.project.state();
    let written = state.automation.on(&output).expect("written");
    assert_eq!(written.value_at(0.0), Some(gain.normalize(0.0).get()), "from the knob's own value");
    let (_, _, block) = state.effects.block(10).expect("the equaliser");
    assert!(block.params.is_empty(), "its own values as they were: {:?}", block.params);
    let back = TransportAction::Seek { seconds: at + 0.05 };
    engine.transport.execute(back).expect("back");
    is(level(4_800), -12.0, "played back");
}

#[test]
fn master_volume_plays_the_same_ramp_as_the_track() {
    let dir = tempfile::tempdir().unwrap();
    let points = [Point::new(0., 1.), Point::new(1., 0.25)];
    for block in [128, 256, 1024] {
        let track = render(dir.path(), block, &points, 48_000);
        let master = render_with(
            dir.path(),
            block,
            Envelope {
                points: points.to_vec(),
                ..Envelope::new(EnvelopeId(1), Target::MasterVolume)
            },
            48_000,
        );
        assert_eq!(
            master.iter().zip(&track).position(|(m, t)| m != t),
            None,
            "{block} frames, last values {:?} {:?}",
            master.last(),
            track.last()
        );
    }
}

#[test]
fn master_mute_closes_and_returns_at_the_written_times() {
    let dir = tempfile::tempdir().unwrap();
    let address = parameters::Address::new(parameters::Holder::Master, parameters::strip::MUTE);
    let muted = render_with(
        dir.path(),
        256,
        Envelope {
            points: vec![Point::new(0., 0.), Point::new(0.25, 1.), Point::new(0.75, 0.)],
            ..Envelope::new(EnvelopeId(1), address)
        },
        48000,
    );
    assert!(muted[0] > 0. && muted[24000] == 0. && muted[47000] > 0.);
}

#[test]
fn choosing_a_mix_while_playing_leaves_other_tracks_alone_and_undo_restores_it() {
    use mix_snapshot::{SnapshotAction, SnapshotId};
    let engine = playing(256);
    for id in [1, 2] {
        run(
            &engine,
            TrackAction::AddTrack {
                track: Track::new(TrackId(id), "Track"),
            }
            .into(),
        );
    }
    let set = |id, gain| {
        run(
            &engine,
            mixer::MixerAction::SetVolume {
                id: TrackId(id).into(),
                gain,
            }
            .into(),
        )
    };
    let take = |id, track, name: &str| {
        run(
            &engine,
            SnapshotAction::TakeSnapshot {
                id: SnapshotId(id),
                name: name.into(),
                scope: Some([TrackId(track)].into()),
                only: None,
                parent: None,
            }
            .into(),
        )
    };
    take(1, 1, "Drums: first");
    set(1, 0.5);
    take(2, 1, "Drums: softer");
    take(3, 2, "Drums: other scope");
    set(2, 0.75);
    let choices = engine.project.state().choices();
    assert_eq!(choices.len(), 1);
    assert_eq!(
        choices[0].versions,
        [(SnapshotId(1), "first".into()), (SnapshotId(2), "softer".into())]
    );
    assert_eq!(choices[0].active, Some(SnapshotId(2)));
    set(1, 0.25);
    assert_eq!(engine.project.state().choices()[0].active, None);
    left_of(&engine, 256);
    run(
        &engine,
        SnapshotAction::RecallSnapshot {
            id: SnapshotId(1),
            scope: None,
            only: None,
        }
        .into(),
    );
    left_of(&engine, 256);
    assert!(engine.transport.state().playing);
    let gains = || {
        let song = engine.project.state();
        [1, 2].map(|id| song.mixer.strip(TrackId(id)).gain)
    };
    assert_eq!(gains(), [1.0, 0.75]);
    assert_eq!(engine.project.state().choices()[0].active, Some(SnapshotId(1)));
    run(&engine, ProjectAction::History(project::HistoryAction::Undo));
    assert_eq!(gains(), [0.25, 0.75]);
}

#[test]
fn automating_pan_while_volume_is_latched_keeps_both_rides() {
    use automation_writing::WritingAction;
    use parameters::{Address, Holder, ParameterId, strip};

    let dir = tempfile::tempdir().unwrap();
    let engine = steady(
        dir.path(),
        256,
        Envelope::new(EnvelopeId(1), Target::Width(TrackId(1))),
        Mode::Latch,
    );
    let volume = Address::new(Holder::Track(1), ParameterId::from(strip::VOLUME));
    let pan = Address::new(Holder::Track(1), ParameterId::from(strip::PAN));
    let write = |action| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .unwrap()
    };
    let ride = |address: &Address, value| {
        let begun = write(WritingAction::BeginTouch {
            address: address.clone(),
            at: None,
        });
        let touch = serde_json::from_value(begun.unwrap()).unwrap();
        write(WritingAction::TouchValue { touch, value, at: None });
        left_of(&engine, 4800);
        write(WritingAction::EndTouch { touch, at: None });
        engine.writing_tick();
    };
    left_of(&engine, 4800);
    ride(&volume, 0.25);
    assert!(engine.project.state().automation.on(&volume).is_none());
    // The menu sees only lane 1. Lane 2 is already in use by the unfinished pass.
    super_run(
        &engine,
        ProjectAction::Automation(AutomationAction::Automate {
            address: pan.clone(),
            new_id: EnvelopeId(2),
        }),
    );
    ride(&pan, -0.5);
    left_of(&engine, 4800);
    engine.transport.execute(TransportAction::Stop).unwrap();
    engine.writing_tick();
    let song = engine.project.state();
    assert_eq!(song.automation.on(&volume).unwrap().value_at(0.25), Some(0.25));
    assert_eq!(song.automation.on(&pan).unwrap().value_at(0.25), Some(-0.5));
}
