//! The panel: looking changes no sample and no note and allocates nothing on
//! the audio thread, and it reads how loud the drum was and every hit.

use super::play::{FORMAT, FRAMES, RATE, input};
use crate::{Trigger, TriggerProcessor};
use audio::Audio;
use midi::Midi;
use processor::Rig;
use time::Block;

const BLOCKS: usize = 120;

/// The sound out, and each note's bytes with its frame.
fn played(trigger: &mut TriggerProcessor, look: Option<&dyn Fn()>) -> (Vec<u32>, Vec<(u32, [u8; 3])>) {
    let mut rig = Rig::new(trigger, &FORMAT);
    let (mut sound, mut notes) = (Vec::new(), Vec::new());
    let mut block = Block::new(0, FRAMES, RATE);
    for n in 0..BLOCKS {
        rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            let samples = rig.input::<Audio>(0).expect("in").channel_mut(channel);
            for (i, sample) in samples.iter_mut().enumerate() {
                *sample = input(n * FRAMES as usize + i, channel);
            }
        }
        if let Some(look) = look.filter(|_| n % 5 == 0) {
            look();
        }
        architect::rt::assert_no_alloc(|| rig.run(trigger, &block));
        let out = rig.output::<Audio>(0).expect("out");
        sound.extend((0..2).flat_map(|channel| out.channel(channel).iter().map(|sample| sample.to_bits())));
        let start = n as u32 * FRAMES;
        notes.extend(
            rig.output::<Midi>(1)
                .expect("notes")
                .iter()
                .map(|event| (start + event.offset, event.bytes)),
        );
        block = block.next();
    }
    (sound, notes)
}

#[test]
fn looking_changes_nothing_and_shows_every_hit_and_allocates_nothing() {
    let (_, mut alone) = Trigger::new(RATE, FRAMES);
    let (controller, mut watched) = Trigger::new(RATE, FRAMES);
    let reader = controller.reader();
    let look = || drop(reader.feeds());
    let heard = played(&mut alone, None);
    assert!(heard == played(&mut watched, Some(&look)));

    let feeds = reader.feeds();
    let feed = |name: &str| &feeds.iter().find(|(n, _)| n == name).expect("a feed").1;
    let velocities: Vec<u8> = feed("hit_velocities").iter().filter(|v| **v > 0.0).map(|v| *v as u8).collect();
    let ons: Vec<u8> = heard
        .1
        .iter()
        .filter(|(_, bytes)| bytes[0] == 0x90)
        .map(|(_, bytes)| bytes[2])
        .collect();
    assert_eq!(velocities, ons, "each hit once, as hard as its note");
    let (levels, input) = (feed("hit_levels"), feed("input_trace"));
    let silence = f64::from(dynamics_dsp::history::NO_LEVEL_DB);
    let hits = levels.iter().zip(input).filter(|(hit, _)| **hit > silence);
    assert!(hits.clone().count() == ons.len() && hits.clone().all(|(hit, level)| hit <= level));
}
