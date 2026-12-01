//! The processor contract's promises, kept by the amp simulator with no rig
//! and with one.

use crate::support;

processor_conformance::suite!(|| amp_sim_engine::AmpSim::new(time::SampleRate::constant(48_000), 512).1);

mod with_a_rig {
    use super::support;

    processor_conformance::suite!(|| {
        let (controller, processor) = amp_sim_engine::AmpSim::new(time::SampleRate::constant(support::RATE), 512);
        controller.play(support::models(0, true, 512)).expect("room");
        // The rig is in the command queue: the first block takes it.
        processor
    });
}
