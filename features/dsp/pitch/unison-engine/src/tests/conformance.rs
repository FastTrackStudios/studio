// The processor contract's promises, kept by the unison.
processor_conformance::suite!(|| crate::Unison::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::its_envelopes_are_heard(
        || crate::Unison::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]),
        &unison::parameters(),
        &[("wet", 0.1), ("detune", 0.9)],
    );
}
