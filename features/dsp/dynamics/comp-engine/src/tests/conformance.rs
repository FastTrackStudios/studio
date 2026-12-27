// The processor contract's promises, kept by the compressor.
processor_conformance::suite!(|| crate::Comp::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Comp::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]),
        &comp::parameters(),
        &[("threshold", 0.3), ("makeup", 0.9), ("mix", 0.0)],
        &["lookahead", "oversample"],
    );
}
