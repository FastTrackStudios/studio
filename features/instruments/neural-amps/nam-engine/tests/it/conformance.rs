//! The processor contract's promises, kept by the NAM with no capture and
//! with one.

use crate::support;

processor_conformance::suite!(|| nam_engine::NeuralAmp::new(time::SampleRate::constant(48_000), 512).1);

mod with_a_capture {
    use super::support;

    processor_conformance::suite!(|| {
        let (controller, processor) = nam_engine::NeuralAmp::new(time::SampleRate::constant(support::RATE), 512);
        controller.play(support::capture(0, 512)).expect("room");
        // The capture is in the command queue: the first block takes it.
        processor
    });
}
