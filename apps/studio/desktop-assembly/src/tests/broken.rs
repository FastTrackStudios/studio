//! One broken sample (not a number, infinite, or as large as an `f32`
//! goes) at a built-in effect's sound or key: it plays on soon after.

use crate::effects::*;
use audio::Audio;
use dsp_core::golden::{FRAMES, stopped_by_a_broken_sample};
use effect_making::{BuiltIns as _, Making, Rendering};
use processor::{Direction, Format, Processor, Rig};
use time::{Block, SampleRate};

/// The settings that make an effect listen to its key.
const KEYED: &[(&str, &[(&str, f64)])] = &[
    ("comp", &[("scsrc", 1.0)]),
    ("de-esser", &[("key", 1.0)]),
    ("gate", &[("key", 1.0)]),
];

fn made(name: &str, set: &[(&str, f64)]) -> Option<Box<dyn Processor>> {
    let effects = StudioEffects::<false>::default();
    let making = Making {
        rate: SampleRate::constant(48_000),
        max_frames: FRAMES as u32,
        channels: 2,
        rendering: Rendering::Live,
    };
    // One that needs a file it hasn't (a capture, a model) is checked by its own crate.
    let made = effects.make(name, &signal::Block::signal("1", name), making).ok()?;
    let parameters = effects.parameters(name).expect("its parameters");
    let values = set.iter().map(|(id, value)| {
        let at = parameters.iter().position(|p| p.id == parameters::ParameterId::name(*id));
        (at.unwrap_or_else(|| panic!("{name} has no {id}")).to_string(), *value)
    });
    (made.parameters)(&values.collect());
    Some(made.processor)
}

/// The audio inputs among `processor`'s inputs: its sound, then its key.
fn audio_inputs(processor: &dyn Processor) -> Vec<usize> {
    let inputs = processor
        .ports()
        .iter()
        .filter(|port| port.direction == Direction::Input)
        .enumerate();
    inputs.filter(|(_, port)| port.kind.is::<Audio>()).map(|(n, _)| n).collect()
}

/// `processor`, given each block at `input`, and at its other audio inputs
/// with nothing broken in it.
fn playing(mut processor: Box<dyn Processor>, input: usize) -> impl FnMut(&[f32]) -> Vec<f32> {
    let frames = FRAMES as u32;
    let inputs = audio_inputs(&*processor);
    let mut rig = Rig::new(
        &*processor,
        &Format {
            max_frames: frames,
            channels: 2,
            events: 64,
        },
    );
    let mut block = Block::new(0, frames, SampleRate::constant(48_000));
    move |sound| {
        rig.clear_inputs(frames);
        for port in &inputs {
            for channel in rig.input::<Audio>(*port).expect("an audio input").channels_mut() {
                channel.copy_from_slice(sound);
                if *port != input {
                    channel
                        .iter_mut()
                        .filter(|sample| dsp_core::playable(**sample) != **sample)
                        .for_each(|sample| *sample = 0.0);
                }
            }
        }
        rig.run(&mut *processor, &block);
        block = block.next();
        rig.output::<Audio>(0)
            .expect("a sound out")
            .iter_channels()
            .flatten()
            .copied()
            .collect()
    }
}

#[test]
fn every_built_in_effect_plays_on_after_a_broken_sample() {
    let plain = StudioEffects::<false>::default().names().into_iter().map(|name| (name, &[][..]));
    let stopped: Vec<String> = std::thread::scope(|scope| {
        let checks: Vec<_> = plain
            .chain(KEYED.iter().copied())
            // An instrument has no sound in.
            .filter(|(name, _)| !matches!(*name, "synth" | "guide" | "sampler") && made(name, &[]).is_some())
            .flat_map(|(name, set)| {
                let inputs = audio_inputs(&*made(name, set).expect("made before"));
                inputs.into_iter().map(move |input| (name, set, input))
            })
            .map(|(name, set, input)| {
                scope.spawn(move || {
                    let by = stopped_by_a_broken_sample(|| playing(made(name, set).expect("made before"), input), 1.0);
                    (!by.is_empty()).then(|| format!("{name} {set:?}, input {input}: {by:?}"))
                })
            })
            .collect();
        checks.into_iter().filter_map(|check| check.join().expect("it ran")).collect()
    });
    assert!(stopped.is_empty(), "stopped by a broken sample:\n{}", stopped.join("\n"));
}
