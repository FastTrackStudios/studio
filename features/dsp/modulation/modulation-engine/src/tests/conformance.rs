// The processor contract's promises, kept by the modulation effects.
processor_conformance::suite!(|| crate::Modulation::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Modulation::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]).expect("taken"),
        &modulation::parameters(),
        &[("mix", 1.0), ("output", 0.2)],
        &["profile"],
    );
}
