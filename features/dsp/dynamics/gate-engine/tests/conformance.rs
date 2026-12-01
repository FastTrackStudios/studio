// The processor contract's promises, kept by the gate.
processor_conformance::suite!(|| gate_engine::Gate::new(time::SampleRate::constant(48_000)).1);
