// The processor contract's promises, kept by the mic modeller.
use super::common;

processor_conformance::suite!(|| crate::Mic::new(time::SampleRate::constant(48_000), common::models())
    .expect("the default mic")
    .1);

#[test]
fn it_plays_on_after_a_broken_sample() {
    let new = || {
        playing(
            crate::Mic::new(time::SampleRate::constant(48_000), common::models())
                .expect("the default mic")
                .1,
        )
    };
    let stopped = dsp_core::golden::stopped_by_a_broken_sample(new, 0.25);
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
    processor_conformance::check_rides(
        || crate::Mic::new(time::SampleRate::constant(48_000), common::models()).expect("the default mic"),
        |controller, index, value| controller.set_all([(index, value)]).expect("taken"),
        &mic_modeling::parameters(),
        &[("output", 0.2), ("proximity", 0.9)],
        &["type1", "dual", "type2", "source", "stereo180"],
    );
}
