// The processor contract's promises, kept by the transient designer.
processor_conformance::suite!(|| crate::Transient::new(time::SampleRate::constant(48_000)).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::its_envelopes_are_heard(
        || crate::Transient::new(time::SampleRate::constant(48_000)),
        |controller, index, value| controller.set_all([(index, value)]),
        &transient::parameters(),
        &[("attack", 0.9), ("output", 0.2)],
    );
}
