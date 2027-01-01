//! The panel: looking changes no sample of the sound and allocates nothing
//! on the audio thread, and what it reads is what was played.

use super::play::{FORMAT, FRAMES, RATE, input};
use crate::{Limiter, MasterLimiter, Values};
use audio::Audio;
use parameters::Normalized;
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
    let (_, mut alone) = Limiter::new(RATE, FRAMES);
    let (controller, mut watched) = Limiter::new(RATE, FRAMES);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    assert_eq!(played(&mut alone, None), played(&mut watched, Some(&look)));

    let (_, mut alone) = MasterLimiter::new(RATE, FRAMES);
    let (controller, mut watched) = MasterLimiter::new(RATE, FRAMES);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    assert_eq!(played(&mut alone, None), played(&mut watched, Some(&look)));
}

#[test]
fn it_reads_the_drive_the_ceiling_and_the_true_peak() {
    let mut values = Values::default();
    values.0[0] = 6.0;
    values.0[1] = -2.0;
    let (controller, mut limiter) = Limiter::with_values(values, RATE, FRAMES);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    let _ = played(&mut limiter, Some(&look));
    let feeds = reader.feeds();
    let last = |name: &str| *feed(&feeds, name).iter().rev().nth(3).expect("points");
    assert!(last("input_trace") > 4.0, "0.9 and 6 dB more: {}", last("input_trace"));
    assert!(last("output_trace") <= -1.99 && last("output_trace") > -4.0);
    assert!(last("gain_reduction_trace") < -5.0);
    for db in feed(&feeds, "output_true_peak") {
        assert!(db <= -1.7 && db > -4.0, "under the ceiling between the samples too: {db}");
    }
}

#[test]
fn the_true_peak_limiter_reads_too() {
    let (controller, mut limiter) = MasterLimiter::new(RATE, FRAMES);
    controller.set_all([(0, Normalized::new(1.0))]);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    let _ = played(&mut limiter, Some(&look));
    let feeds = reader.feeds();
    assert!(feed(&feeds, "gain_reduction")[0] < -3.0);
    assert!(feed(&feeds, "output_true_peak").iter().all(|db| *db <= -0.7));
}
