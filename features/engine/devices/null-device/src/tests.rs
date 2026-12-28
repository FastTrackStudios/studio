mod conformance;

#[test]
fn late_silence_stays_in_the_clock_diagnostics() {
    let heard = super::Heard::default();
    let counts = &heard.counts;
    counts.finished(true, 0., 0.);
    counts.finished(false, 0., 0.8);
    assert_eq!(heard.late_audio(), 0);
    counts.finished(true, 0.8, 0.);
    counts.finished(true, 0., 0.01);
    counts.finished(true, 0.1, 0.01);
    assert_eq!(heard.late_audio(), 3);
    assert_eq!(counts.xruns.load(super::Relaxed), 4);
}

#[test]
fn fading_tails_use_the_processor_silence_floor() {
    let heard = super::Heard::default();
    let counts = &heard.counts;
    let floor = processor::sleep::SILENCE;
    counts.finished(true, floor, 1.887_754_5e-8);
    counts.finished(true, 3.182_436e-9, floor);
    assert_eq!(heard.late_audio(), 0);
    counts.finished(true, floor.next_up(), 0.);
    counts.finished(true, 0., floor.next_up());
    assert_eq!(heard.late_audio(), 2);
    assert_eq!(counts.xruns.load(super::Relaxed), 4);
}
