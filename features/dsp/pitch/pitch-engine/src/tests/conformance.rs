// The processor contract's promises, kept by the pitch shifter.
processor_conformance::suite!(|| crate::Pitch::new(time::SampleRate::constant(48_000), 512).1);

#[test]
fn its_envelopes_are_heard() {
    processor_conformance::check_rides(
        || crate::Pitch::new(time::SampleRate::constant(48_000), 512),
        |controller, index, value| controller.set_all([(index, value)]).expect("taken"),
        &pitch::parameters(),
        &[("mix", 0.0), ("semitones", 0.9)],
        &["algo"],
    );
}
