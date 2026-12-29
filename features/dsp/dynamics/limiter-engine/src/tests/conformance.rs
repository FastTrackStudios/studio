// The processor contract's promises, kept by the limiter.
processor_conformance::suite!(|| crate::Limiter::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Limiter::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]),
        &limiter::parameters(),
        &[("ceiling", 0.1), ("in_gain", 0.9)],
        // It moves the latency.
        &["true_peak"],
    );
}
