//! Automation through the assembly: an envelope added with the project's
//! own actions plays in the render on its frames, whatever the engine's
//! block size. A volume ramp from 0 to -12 dB over a second on a track of a
//! steady level is the curve sample for sample at blocks of 32 to 1024; a
//! step lands on its frame.

use std::path::Path;

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Point, Shape, Target};
use item::{ItemAction, ItemId};
use project::ProjectAction;
use studio_engine::{Config, Engine, EngineAction, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;
const LEVEL: f32 = 0.5;

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// Track 1 playing two seconds of a steady `LEVEL`, its volume moved by
/// `points` (read), in an engine of `block` frames: the first `frames`
/// played, left.
fn render(dir: &Path, block: u32, points: &[Point], frames: u64) -> Vec<f32> {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: block,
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
    let envelope = Envelope {
        points: points.to_vec(),
        mode: Mode::Read,
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    run(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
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
