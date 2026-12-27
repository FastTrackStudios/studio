// The processor contract's promises, kept by the EQ.
processor_conformance::suite!(|| crate::Eq::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Eq::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]),
        &eq::parameters(),
        &[("output_gain", 0.2)],
        &["model", "character", "phase_mode"],
    );
}
