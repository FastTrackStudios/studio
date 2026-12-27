// The processor contract's promises, kept by the saturator.
processor_conformance::suite!(|| crate::Saturation::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Saturation::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]),
        &saturation::parameters(),
        &[("drive", 0.9), ("output", 0.2), ("mix", 0.0)],
        &["profile", "mb_enabled"],
    );
}
