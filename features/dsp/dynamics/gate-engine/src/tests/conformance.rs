// The processor contract's promises, kept by the gate.
processor_conformance::suite!(|| crate::Gate::new(time::SampleRate::constant(48_000)).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Gate::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &gate::parameters(),
        // The tone never falls below its default threshold.
        &[("threshold", 0.9)],
        &["style"],
    );
}
