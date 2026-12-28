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
