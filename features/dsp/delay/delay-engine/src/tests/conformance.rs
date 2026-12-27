// The processor contract's promises, kept by the delay.
processor_conformance::suite!(|| crate::Delay::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Delay::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]).expect("taken"),
        &delay::parameters(),
        &[("mix", 0.9), ("time_l", 0.1)],
        &["profile"],
    );
}
