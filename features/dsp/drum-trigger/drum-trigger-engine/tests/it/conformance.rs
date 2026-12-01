// The processor contract's promises, kept by the drum trigger.
processor_conformance::suite!(|| drum_trigger_engine::Trigger::new(time::SampleRate::constant(48_000), 512).1);
