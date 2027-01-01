//! The panel: looking changes no sample of the sound and allocates nothing
//! on the audio thread, and what it reads is what was played.

use super::play::{FORMAT, FRAMES, RATE, drum, input};
use crate::{Gate, Values};
use audio::Audio;
use gate::id;
use processor::{Processor, Rig};
use time::Block;

/// What `processor` plays of `input`, with a panel that `look`s or none.
fn played(processor: &mut impl Processor, look: Option<&dyn Fn()>) -> [Vec<f32>; 2] {
    let mut rig = Rig::new(processor, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..200 {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            let samples = rig.input::<Audio>(0).expect("in").channel_mut(channel);
            for (i, sample) in samples.iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + i, channel);
            }
        }
        if let Some(look) = look.filter(|_| n % 5 == 2) {
            look();
        }
        architect::rt::assert_no_alloc(|| rig.run(processor, &block));
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(channel));
        }
        block.start += u64::from(FRAMES);
    }
    out
}

fn feed(feeds: &[(String, Vec<f64>)], name: &str) -> Vec<f64> {
    feeds
        .iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .1
        .clone()
}

#[test]
fn looking_changes_no_sample_and_allocates_nothing() {
    for values in [Values::default(), drum()] {
        let (_, mut alone) = Gate::with_values(values, RATE);
        let (controller, mut watched) = Gate::with_values(values, RATE);
        let reader = controller.reader();
        let look = || drop(reader.feeds());
        assert_eq!(played(&mut alone, None), played(&mut watched, Some(&look)));
    }
}

#[test]
fn it_reads_how_far_the_gate_is_shut() {
    for mut values in [Values::default(), drum()] {
        // Shut again well before the next hit.
        for (name, ms) in [(id::HOLD, 10.0), (id::RELEASE, 10.0), (id::LENGTH, 50.0)] {
            values.0[gate::position(name).expect("a gate parameter")] = ms;
        }
        let (controller, mut gate) = Gate::with_values(values, RATE);
        let reader = controller.reader();
        let look = || drop(reader.feeds());
        let _ = played(&mut gate, Some(&look));
        let feeds = reader.feeds();
        let (into, out, gain) = (
            feed(&feeds, "input_trace"),
            feed(&feeds, "output_trace"),
            feed(&feeds, "gain_reduction_trace"),
        );
        let heard = into.iter().filter(|db| **db > -90.0).count();
        assert!(heard > 50, "a second was played: {heard}");
        assert!(gain.iter().any(|db| *db < -20.0), "shut between the hits");
        assert!(into.iter().zip(&out).any(|(into, out)| into - out > 10.0));
        assert!(feed(&feeds, "gain_reduction")[0] <= 0.0);
    }
}
