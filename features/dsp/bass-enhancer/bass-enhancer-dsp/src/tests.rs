use super::*;
use bass_enhancer::DEFAULTS;
use core::f64::consts::TAU;

#[test]
fn bass_enhancer_low_root_partial_levels() {
    let mut dsp = Enhancer::new(48000.);
    let mut s = DEFAULTS;
    s[..6].copy_from_slice(&[60.293396, 0.9, 0.67, 1., 1., 0.]);
    dsp.set(s);
    let mut sums = [[0.; 2]; 8];
    for i in 0..48000 {
        let phase = TAU * i as f64 / 800.;
        let (out, _) = dsp.tick([(phase.sin() * 0.25) as f32; 2]);
        if i >= 24000 {
            for (j, [a, b]) in sums.iter_mut().enumerate() {
                let (u, v) = (phase * (j + 1) as f64).sin_cos();
                *a += u * f64::from(out[0]);
                *b += v * f64::from(out[0]);
            }
        }
    }
    for ([a, b], db) in sums
        .into_iter()
        .zip([-2.48, -27.91, -49.28, -44.36, -63.84, -61.50, -70.56, -68.29])
    {
        assert!((20. * (a.hypot(b) / 12000.).log10() - db).abs() < 0.02);
    }
}

#[test]
fn bass_enhancer_note_and_midi_agree_and_only_the_return_is_delayed() {
    for rate in [44100., 48000., 96000.] {
        let mut note = Enhancer::new(rate);
        let mut midi = Enhancer::new(rate);
        let mut s = DEFAULTS;
        s[8] = 1.;
        s[9] = 1.;
        note.set(s);
        s[9] = 2.;
        s[6] = 10.;
        midi.set(s);
        midi.note_on(36);
        midi.lag = midi.target;
        let mut early = vec![[0.; 2]; (rate / 100.) as usize];
        for i in 0..5000 {
            let frame = [if i == 0 { 1. } else { 0. }, 0.];
            early.push(note.tick(frame).0);
            let late = midi.tick(frame).0;
            assert_eq!(late, early[i]);
            assert_eq!(late[0], late[1]);
        }
        assert!(early.iter().any(|x| x[0] != 0.));
    }
}

#[test]
fn bass_enhancer_pre_delay_glides_after_the_first_block() {
    let mut dsp = Enhancer::new(48000.);
    let mut s = DEFAULTS;
    s[6] = 11.;
    s[7] = 1.;
    dsp.set(s);
    dsp.begin_block(256);
    assert_eq!(dsp.latency(), 3);
    for _ in 0..256 {
        dsp.tick([0.; 2]);
    }
    assert_eq!(dsp.lag, 0.);
    for _ in 0..48000 {
        dsp.tick([0.; 2]);
    }
    assert!((dsp.lag - 528. * (1. - (-4.00957372f64).exp())).abs() < 1e-6);
}

#[test]
fn bass_enhancer_narrows_the_source_before_generating_partials() {
    let mut dsp = Enhancer::new(48000.);
    let mut s = DEFAULTS;
    s[8] = 1.;
    s[7] = 1.;
    dsp.set(s);
    for i in 0..4096 {
        let x = (TAU * i as f64 / 800.).sin() as f32;
        assert_eq!(dsp.tick([x, -x]).0, [0., 0.]);
    }
}
