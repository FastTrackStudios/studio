//! Every parameter of every built-in effect, moved by an envelope in the
//! middle of a block: heard from that frame on, never sooner, exactly as if
//! a block had begun there.

use audio::Audio;
use curve::{Point, Shape};
use effect_making::{Making, Rendering};
use effect_slot::{EffectSlot, Lanes};
use processor::{Direction, Format, Processor as _, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

use super::studio_parts;
use crate::{Config, Engine, Output};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 1024;
const BLOCKS: u32 = 6;
/// The frame it moves on: in the middle of the fourth block.
const MOVES: u32 = 3 * FRAMES + 333;

/// The effects a song's sound goes through. What's played by notes takes no
/// envelopes; the microphones' models are files a test hasn't got.
const EFFECTS: &[&str] = &[
    "reverb",
    "delay",
    "eq",
    "comp",
    "de-esser",
    "gate",
    "bass-channel",
    "limiter",
    "master-limiter",
    "saturation",
    "modulation",
    "pitch",
    "unison",
    "pitch-correction",
    "transient",
    "bass-enhancer",
    "nam",
    "amp-sim",
];

fn engine() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// A loud note with a hit every 1,500 frames.
fn input(n: u32, channel: usize) -> f32 {
    let phase = f64::from(n) / 48_000.0 * std::f64::consts::TAU;
    let hit = (-f64::from(n % 1_500) / 200.0).exp();
    let tone = (phase * 196.0).sin() + 0.5 * (phase * (2_500.0 + 300.0 * channel as f64)).sin();
    (0.6 * tone * (0.15 + 0.85 * hit)) as f32
}

/// `BLOCKS` blocks of built-in `name` at its defaults, with parameter
/// `index` held at `from` and, from frame [`MOVES`] on, at `to`. `cut`: a
/// block begins on that frame.
fn play(engine: &Engine, name: &str, index: u32, from: f64, to: f64, cut: bool) -> Vec<f32> {
    let made = engine
        .built_ins()
        .make(
            name,
            &signal::Block::signal("1", name),
            Making {
                rate: RATE,
                max_frames: FRAMES,
                channels: 2,
                rendering: Rendering::Offline,
            },
        )
        .unwrap_or_else(|why| panic!("{name}: {why}"));
    let (controller, mut slot) = EffectSlot::with_most_latency(made.processor, RATE, 2, true, 1.0, made.most_latency);
    let mut held = Point::new(0.0, from);
    held.shape = Shape::Square;
    let moved = Point::new(f64::from(MOVES) / 48_000.0, to);
    controller.play(Lanes::new([(index, vec![held, moved])]));
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 64,
    };
    let mut rig = Rig::new(&slot, &format);
    let inputs = || slot.ports().iter().filter(|port| port.direction == Direction::Input);
    let sound = inputs().position(|port| port.name == "in").expect("a sound in");
    let timeline = inputs().position(|port| port.name == "timeline").expect("a timeline");
    let out = slot
        .ports()
        .iter()
        .filter(|port| port.direction == Direction::Output)
        .position(|port| port.name == "out")
        .expect("a sound out");
    let mut heard = Vec::new();
    let mut at = 0;
    while at < BLOCKS * FRAMES {
        let next = (at / FRAMES + 1) * FRAMES;
        let end = if cut && (at + 1..next).contains(&MOVES) { MOVES } else { next };
        let frames = end - at;
        rig.clear_inputs(frames);
        for channel in 0..2 {
            let into = rig.input::<Audio>(sound).unwrap().channel_mut(channel);
            into.iter_mut()
                .take(frames as usize)
                .zip(at..)
                .for_each(|(sample, n)| *sample = input(n, channel));
        }
        rig.input::<Timeline>(timeline).unwrap().push(TimelineEvent {
            position: Samples(at.into()),
            playing: true,
            ..TimelineEvent::default()
        });
        rig.run(&mut slot, &Block::new(at.into(), frames, RATE));
        let sound = rig.output::<Audio>(out).unwrap();
        for n in 0..frames as usize {
            heard.extend([sound.channel(0)[n], sound.channel(1)[n]]);
        }
        at = end;
    }
    heard
}

/// The first frame `a` and `b` differ on by more than `by`.
fn apart(a: &[f32], b: &[f32], by: f32) -> Option<usize> {
    a.iter().zip(b).position(|(a, b)| (a - b).abs() > by).map(|n| n / 2)
}

/// What's wrong with how `name`'s parameters move, how many are heard to and
/// how many it has.
fn moves_on_its_frame(engine: &Engine, name: &str) -> (Vec<String>, usize, usize) {
    let mut wrong = Vec::new();
    let parameters = engine
        .built_ins()
        .parameters(name)
        .unwrap_or_else(|| panic!("{name} has parameters"));
    let mut heard = 0;
    for (index, parameter) in parameters.iter().enumerate().filter(|(_, parameter)| parameter.automatable) {
        let index = index as u32;
        let from = parameter.normalize(parameter.default).get();
        let to = if from < 0.5 { 0.95 } else { 0.05 };
        let still = play(engine, name, index, from, from, false);
        let with = play(engine, name, index, from, to, false);
        let begun_there = play(engine, name, index, from, to, true);
        if let Some(early) = apart(&still, &with, 0.0).filter(|frame| *frame < MOVES as usize) {
            wrong.push(format!("{name} {}: heard on frame {early}, not from {MOVES}", parameter.name));
        }
        if let Some(frame) = apart(&with, &begun_there, 1e-5) {
            wrong.push(format!(
                "{name} {}: from frame {frame} not as if a block began there",
                parameter.name
            ));
        }
        heard += usize::from(apart(&still, &with, 1e-6).is_some());
    }
    (wrong, heard, parameters.len())
}

#[test]
fn every_built_in_parameter_is_heard_from_the_frame_its_envelope_moves_it() {
    let engine = engine();
    // Each effect on a thread of its own: they're hundreds of parameters.
    let checked: Vec<_> = std::thread::scope(|scope| {
        let all: Vec<_> = EFFECTS
            .iter()
            .map(|name| (name, scope.spawn(|| moves_on_its_frame(&engine, name))))
            .collect();
        all.into_iter().map(|(name, one)| (*name, one.join().unwrap())).collect()
    });
    let wrong: Vec<_> = checked.iter().flat_map(|(_, (wrong, ..))| wrong.clone()).collect();
    let moved: Vec<_> = checked.iter().map(|(name, (_, heard, of))| (*name, *heard, *of)).collect();
    println!("heard to move, of how many: {moved:?}");
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    let silent: Vec<_> = moved
        .iter()
        .filter(|(name, heard, _)| *heard == 0 && !matches!(*name, "nam" | "amp-sim"))
        .collect();
    assert!(silent.is_empty(), "nothing of it heard to move: {silent:?}");
}

/// A chain of two layers is one effect to the graph: an envelope on a block
/// in it is addressed as that block's own, and heard on its frame.
#[test]
fn a_block_in_a_layered_chain_plays_its_envelope_on_its_frame() {
    use audio_item::AudioItem;
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use effect_chains::{EffectsAction, Owner};
    use item::{ItemAction, ItemId};
    use parameters::{Address, Holder, ParameterId};
    use project::{Project as _, ProjectAction};
    use signal::{ChainAction, Layer};
    use track::{Track, TrackAction, TrackId};
    use transport::{Transport as _, TransportAction};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    (0..48_000).for_each(|n| writer.write_sample(input(n, 0)).unwrap());
    writer.finalize().unwrap();
    let heard = |block_frames: u32, moves: Option<u32>| {
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            block_frames,
            ..Config::default()
        })
        .unwrap();
        let chain = |action| {
            let owner = Owner::Track(TrackId(1));
            ProjectAction::Effects(EffectsAction { owner, action })
        };
        let gain = signal::Block::signal("10", "gain");
        let silent = Layer {
            name: "Beside".into(),
            mute: true,
            ..Layer::default()
        };
        let mut actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Song"),
            }
            .into(),
            ItemAction::AddItem {
                item: AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
            chain(ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: gain,
                at: None,
            }),
            chain(ChainAction::AddLayer { layer: silent, at: None }),
        ];
        if let Some(moves) = moves {
            let address = Address::new(Holder::Slot(10), ParameterId::name("gain"));
            // From 0 dB, of -60 to 24, down.
            let unity = 60.0 / 84.0;
            let step = |at: f64, value: f64| Point {
                shape: Shape::Square,
                ..Point::new(at, value)
            };
            let envelope = Envelope {
                points: vec![step(0.0, unity), step(f64::from(moves) / 48_000.0, 0.3)],
                ..Envelope::new(EnvelopeId(1), address)
            };
            actions.push(AutomationAction::AddEnvelope { envelope }.into());
        }
        engine.project.execute_all(actions).unwrap();
        engine.wait_for_media();
        let state = engine.project.state();
        let whole = state.effects.chain(Owner::Track(TrackId(1))).unwrap();
        assert!(whole.plain().is_none(), "one effect");
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        let wav = engine.render_wav(24_000).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
        reader.samples::<f32>().map(Result::unwrap).collect::<Vec<f32>>()
    };
    let still = heard(512, None);
    assert!(still.iter().any(|sample| sample.abs() > 0.1), "the song is heard");
    for block in [256, 512, 1024] {
        let moved = heard(block, Some(10_333));
        let first = apart(&still, &moved, 1e-6).expect("its envelope is heard");
        assert!((10_333..10_340).contains(&first), "from frame {first}, in blocks of {block}");
    }
}
