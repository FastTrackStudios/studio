// The processor contract's promises, kept by the reverb.
processor_conformance::suite!(|| crate::Reverb::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Reverb::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]).expect("taken"),
        &reverb::parameters(),
        &[("mix", 0.9), ("decay", 0.9)],
        &["profile"],
    );
}
