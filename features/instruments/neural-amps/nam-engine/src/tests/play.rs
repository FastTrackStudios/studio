//! `process`, called by hand: the NAM on the engine plays exactly what
//! amp-sim-dsp's capture plays called directly, through trim changes and a
//! capture swapped in; it passes its sound through before it has one; its
//! declared latency is what an impulse measures; a parameter it doesn't
//! have is refused; and a slot's list of values is the whole truth.

use super::support;

use crate::{NamError, NeuralAmp, Values};
use amp_sim_dsp::NamProcessor;
use audio::Audio;
use nam::id;
use parameters::{Normalized, ParameterId};
use plugin_instance::{PluginEvents, PluginInstance as _};
use processor::{Format, Processor, Rig};
use support::{RATE, capture, input};
use time::{Block, SampleRate};

const FRAMES: u32 = 256;
const BLOCKS: usize = 80;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Trim changes before their block, and the second capture swapped in on block 40.
const CHANGES: &[(usize, &str, f64)] = &[
    (10, id::INPUT, 0.8),
    (20, id::OUTPUT, 0.3),
    (50, id::INPUT, 0.1),
    (60, id::OUTPUT, 0.9),
];
const SWAP: usize = 40;

fn rate() -> SampleRate {
    SampleRate::constant(RATE)
}

fn through_the_engine() -> [Vec<f32>; 2] {
    through(false)
}

/// The same, a panel that looks at it now and then or none.
fn through(look: bool) -> [Vec<f32>; 2] {
    let (controller, mut nam) = NeuralAmp::new(rate(), FRAMES);
    controller.play(capture(0, FRAMES)).expect("room for a capture");
    let mut rig = Rig::new(&nam, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, rate());
    for n in 0..BLOCKS {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("a NAM parameter");
        }
        if n == SWAP {
            controller.play(capture(1, FRAMES)).expect("room for a capture");
        }
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        if look && n % 5 == 2 {
            drop(controller.reader().feeds());
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut nam, &block));
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    if look {
        let feeds = controller.reader().feeds();
        for name in ["spectrum_input", "spectrum"] {
            let (_, levels) = feeds.iter().find(|(feed, _)| feed == name).expect("a side");
            assert!(levels.iter().any(|db| *db > -40.0), "{name}: it was heard");
        }
    }
    out
}

/// The same through amp-sim-dsp's capture called directly: the trims
/// written in where they change, the second capture from block 40.
fn by_hand() -> [Vec<f32>; 2] {
    let parameters = nam::parameters();
    let mut values = Values::default();
    let mut capture_now: NamProcessor = capture(0, FRAMES);
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..BLOCKS {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            let at = nam::position(name).expect("a NAM parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if n == SWAP {
            capture_now = capture(1, FRAMES);
        }
        crate::sync(&mut capture_now, &values);
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let left: Vec<f32> = range.clone().map(|k| input(k, 0)).collect();
        let right: Vec<f32> = range.map(|k| input(k, 1)).collect();
        let (mut out_left, mut out_right) = (vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]);
        capture_now
            .process_block(&left, &right, &mut out_left, &mut out_right, &PluginEvents::EMPTY)
            .expect("it plays");
        out[0].extend(out_left);
        out[1].extend(out_right);
    }
    out
}

/// Looking at it changes no sample of the sound, and allocates nothing on
/// the audio thread.
#[test]
fn a_panel_that_looks_changes_no_sample_and_allocates_nothing() {
    let bits = |look: bool| through(look).map(|side| side.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    assert!(bits(false) == bits(true));
}

#[test]
fn it_plays_what_the_capture_plays_called_directly_through_trim_changes_and_a_new_capture() {
    let engine = through_the_engine();
    let direct = by_hand();
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    for channel in 0..2 {
        if let Some(k) = engine[channel]
            .iter()
            .zip(&direct[channel])
            .position(|(a, b)| a.to_bits() != b.to_bits())
        {
            panic!(
                "channel {channel}: first difference at frame {k}: {} against {}",
                engine[channel][k], direct[channel][k]
            );
        }
    }
    // And each change was heard.
    let quiet = through_the_engine_with_no_changes();
    for (block, ..) in CHANGES {
        let from = block * FRAMES as usize;
        assert_ne!(
            engine[0][from..from + FRAMES as usize],
            quiet[0][from..from + FRAMES as usize],
            "block {block}"
        );
    }
}

fn through_the_engine_with_no_changes() -> [Vec<f32>; 2] {
    let (controller, mut nam) = NeuralAmp::new(rate(), FRAMES);
    controller.play(capture(0, FRAMES)).expect("room for a capture");
    let mut rig = Rig::new(&nam, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, rate());
    for n in 0..BLOCKS {
        rig.clear_inputs(FRAMES);
        let sound = rig.input::<Audio>(0).expect("a sound in");
        for channel in 0..2 {
            for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + k, channel);
            }
        }
        rig.run(&mut nam, &block);
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
    }
    out
}

#[test]
fn before_it_has_a_capture_its_sound_passes_through() {
    let (_controller, mut nam) = NeuralAmp::new(rate(), FRAMES);
    let mut rig = Rig::new(&nam, &FORMAT);
    rig.clear_inputs(FRAMES);
    let sound = rig.input::<Audio>(0).expect("a sound in");
    for channel in 0..2 {
        for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
            *sample = input(k, channel);
        }
    }
    rig.run(&mut nam, &Block::new(0, FRAMES, rate()));
    let out = rig.output::<Audio>(0).expect("a sound out");
    for channel in 0..2 {
        assert!(
            out.channel(channel).iter().enumerate().all(|(k, s)| *s == input(k, channel)),
            "channel {channel}"
        );
    }
}

/// The first frame `heard` differs from `silent`.
fn first_difference(heard: &[f32], silent: &[f32]) -> Option<usize> {
    heard.iter().zip(silent).position(|(a, b)| a != b)
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    // A capture plays something even on silence (its bias): the impulse is
    // where its sound first differs from silence's.
    let run = |impulse: bool| {
        let (controller, mut nam) = NeuralAmp::new(rate(), FRAMES);
        controller.play(capture(0, FRAMES)).expect("room");
        let mut rig = Rig::new(&nam, &FORMAT);
        let mut heard = Vec::new();
        let mut block = Block::new(0, FRAMES, rate());
        for n in 0..4 {
            rig.clear_inputs(FRAMES);
            if impulse && n == 1 {
                for channel in 0..2 {
                    rig.input::<Audio>(0).expect("in").channel_mut(channel)[100] = 1.0;
                }
            }
            rig.run(&mut nam, &block);
            heard.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(0));
            block = block.next();
        }
        (heard, nam.latency())
    };
    let ((heard, latency), (silent, _)) = (run(true), run(false));
    let at = first_difference(&heard, &silent).expect("the impulse was heard");
    assert_eq!(at as u32 - (FRAMES + 100), latency);
    assert_eq!(latency, 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = NeuralAmp::new(rate(), FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("gain"), Normalized::new(0.5)),
        Err(NamError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(nam::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(NamError::NoSuchParameter { .. })
    ));
    controller
        .set_index(nam::number::OUTPUT, Normalized::new(0.25))
        .expect("a NAM parameter");
    assert_eq!(controller.values().get(id::OUTPUT), -12.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = NeuralAmp::new(rate(), FRAMES);
    let (input, output) = (nam::number::INPUT, nam::number::OUTPUT);
    controller.set_all([
        (input, Normalized::new(1.0)),
        (output, Normalized::new(0.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::INPUT), controller.values().get(id::OUTPUT)),
        (24.0, -24.0)
    );
    controller.set_all([(output, Normalized::new(0.0))]);
    assert_eq!(controller.values().get(id::INPUT), 0.0, "the contract's default input");
}

#[test]
fn a_file_that_isnt_a_capture_is_refused_and_one_that_is_plays() {
    let (controller, _) = NeuralAmp::new(rate(), FRAMES);
    let folder = std::env::temp_dir().join(format!("nam-engine-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let (bad, good) = (folder.join("bad.nam"), folder.join("good.nam"));
    std::fs::write(&bad, b"{\"not\": \"a capture\"}").expect("write");
    std::fs::write(&good, support::capture_bytes(0)).expect("write");
    assert!(matches!(controller.load(&bad), Err(NamError::NotACapture { .. })));
    controller.load(&good).expect("a capture");
    let _ = std::fs::remove_dir_all(&folder);
}
