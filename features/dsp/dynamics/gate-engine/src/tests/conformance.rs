// The processor contract's promises, kept by the gate.
processor_conformance::suite!(|| crate::Gate::new(time::SampleRate::constant(48_000)).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::its_envelopes_are_heard(
        || crate::Gate::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &gate::parameters(),
        &[("threshold", 0.9), ("range", 0.1), ("release", 0.9)],
    );
}
