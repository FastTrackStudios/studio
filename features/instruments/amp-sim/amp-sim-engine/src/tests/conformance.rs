//! The processor contract's promises, kept by the amp simulator with no rig
//! and with one.

use super::support;

processor_conformance::suite!(|| crate::AmpSim::new(time::SampleRate::constant(48_000), 512).1);

mod with_a_rig {
    use super::support;

    processor_conformance::suite!(|| {
        let (controller, processor) = crate::AmpSim::new(time::SampleRate::constant(support::RATE), 512);
        controller.play(support::models(0, true, 512)).expect("room");
        // The rig is in the command queue: the first block takes it.
        processor
    });
}

#[test]
fn it_plays_on_after_a_broken_sample() {
    let stopped = dsp_core::golden::stopped_by_a_broken_sample(
        || {
            let (controller, processor) = crate::AmpSim::new(time::SampleRate::constant(support::RATE), 512);
            controller.play(support::models(0, true, 512)).expect("room");
            playing(processor)
        },
        0.25,
    );
    assert!(stopped.is_empty(), "stopped by {stopped:?}");
}

/// `processor` as what it does with a block given to its sound input.
fn playing(mut processor: impl processor::Processor) -> impl FnMut(&[f32]) -> Vec<f32> {
    let mut rig = processor::Rig::new(
        &processor,
        &processor::Format {
            max_frames: 512,
            channels: 2,
            events: 8,
        },
    );
    let mut block = time::Block::new(0, 512, time::SampleRate::constant(48_000));
    move |sound| {
        rig.clear_inputs(512);
        let input = rig.input::<audio::Audio>(0).expect("a sound in");
        input.channels_mut().for_each(|channel| channel.copy_from_slice(sound));
        rig.run(&mut processor, &block);
        block = block.next();
        rig.output::<audio::Audio>(0)
            .expect("a sound out")
            .iter_channels()
            .flatten()
            .copied()
            .collect()
    }
}

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::its_envelopes_are_heard(
        || {
            let (controller, processor) = crate::AmpSim::new(time::SampleRate::constant(support::RATE), 512);
            controller.play(support::models(0, true, 512)).expect("room");
            (controller, processor)
        },
        |controller, index, value| controller.set_all([(index, value)]),
        &amp_sim::parameters(),
        &[("output_db", 0.2), ("input_db", 0.2)],
    );
}
