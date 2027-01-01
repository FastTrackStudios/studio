//! The panel: looking changes no sample of the sound and allocates nothing
//! on the audio thread, and it reads what is added to a hit and taken from
//! what is left of it.

use super::play::{FORMAT, FRAMES, RATE, input};
use crate::{Transient, TransientProcessor, Values};
use audio::Audio;
use processor::Rig;
use time::Block;

/// 9 dB more of the attack, 12 dB less of the rest, 3 dB down after it.
const SHAPED: Values = Values([9.0, -12.0, 10.0, 150.0, 250.0, -3.0]);

fn played(transient: &mut TransientProcessor, look: Option<&dyn Fn()>) -> [Vec<f32>; 2] {
    let mut rig = Rig::new(transient, &FORMAT);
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
        // From the first hit on: the ones after it come too soon to rise as far.
        if let Some(look) = look.filter(|_| n % 5 == 0) {
            look();
        }
        architect::rt::assert_no_alloc(|| rig.run(transient, &block));
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(channel));
        }
        block = block.next();
    }
    out
}

#[test]
fn looking_changes_no_sample_and_shows_what_is_added_and_taken_and_allocates_nothing() {
    let (_, mut alone) = Transient::with_values(SHAPED, RATE);
    let (controller, mut watched) = Transient::with_values(SHAPED, RATE);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    assert_eq!(played(&mut alone, None), played(&mut watched, Some(&look)));

    let feeds = reader.feeds();
    let (_, gain) = feeds.iter().find(|(name, _)| name == "gain_reduction_trace").expect("the gain");
    let most = gain.iter().copied().fold(0.0, f64::max);
    let least = gain.iter().copied().fold(0.0, f64::min);
    assert!(most > 6.0 && most <= 9.0, "a hit stands out: {most}");
    assert!(least < -6.0 && least >= -12.0, "what is left of it goes: {least}");
}
