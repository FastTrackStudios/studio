use super::*;
fn make() -> Channel {
    Channel::new(48000., [[None, None], [None, None]]).unwrap()
}
#[test]
fn quiet_low_band_is_mono_and_bypasses_both_mics() {
    let mut channel = make();
    let mut v = DEFAULTS;
    for i in [2, 7, 9, 10, 13, 25, 32] {
        v[i] = 0.;
    }
    v[39] = 1.;
    channel.configure(v);
    let mut energy = 0.;
    for i in 0..48000 {
        let x = 0.001 * (std::f64::consts::TAU * 100. * i as f64 / 48000.).sin();
        let [a, b] = channel.frame([2. * x, 0.]);
        assert_eq!(a, b);
        if i >= 24000 {
            energy += a * a;
        }
    }
    let gain = 10. * (energy / 0.012).log10();
    assert!((gain - 18.73).abs() < 0.15, "{gain}");
}
#[test]
fn bypass_is_stereo_at_unity() {
    let mut channel = make();
    let mut v = DEFAULTS;
    v[39] = 1.;
    v[2] = 0.;
    v[5] = 0.;
    v[24] = 0.;
    channel.configure(v);
    for _ in 0..channel.base_latency() {
        assert_eq!(channel.frame([0.25, -0.5]), [0., 0.]);
    }
    assert_eq!(channel.frame([0., 0.]), [0.25, -0.5]);
}
#[test]
fn every_equalizer_band_has_its_named_gain() {
    for (i, hz) in low::CENTRES.into_iter().enumerate() {
        let mut gains = [0.; 6];
        gains[i] = 9.;
        let response = low::equalizer(48000., gains).unwrap().magnitude_db(hz).unwrap();
        let target = if i == 0 || i == 5 { 4.5 } else { 9. };
        assert!((response - target).abs() < 1e-7);
    }
}

#[test]
fn matched_microphones_cancel_with_one_polarity_reversed() {
    let mut v = DEFAULTS;
    v[2] = 0.;
    v[6] = 0.;
    v[33] = v[26];
    v[38] = 1.;
    let mut channel = make();
    channel.configure(v);
    for i in 0..2048 {
        assert_eq!(channel.frame([if i == 0 { 0.25 } else { 0. }; 2]), [0.; 2]);
    }
}

#[test]
fn compression_enters_gradually_below_the_threshold() {
    // Peak levels straddle the knee at half compression. A hard knee
    // would leave the middle tone entirely untouched.
    for rate in [44100, 48000, 96000] {
        let reduction = [-26., -22., -18.].map(|db| {
            let mut low = low::Low::new(rate as f64, 200., 0.5).unwrap();
            let amplitude = 10_f64.powf(db / 20.);
            for i in 0..rate / 2 {
                low.process(amplitude * (std::f64::consts::TAU * 60. * i as f64 / rate as f64).sin());
            }
            low.gain_reduction()
        });
        assert_eq!(reduction[0], 0.);
        assert!((0.05..0.5).contains(&reduction[1]), "{rate} {reduction:?}");
        assert!(reduction[2] > 1.);
    }
}

#[test]
fn compression_releases_after_a_loud_tone_at_each_rate() {
    for rate in [44100, 48000, 96000] {
        let mut low = low::Low::new(rate as f64, 200., 0.75).unwrap();
        let mut energy = [0.; 3];
        for i in 0..rate * 3 {
            let section = i / rate;
            let x = (std::f64::consts::TAU * 100. * i as f64 / rate as f64).sin() * if section == 1 { 0.25 } else { 0.001 };
            let y = low.process(x);
            if i % rate >= rate * 3 / 4 {
                energy[section] += y * y;
            }
        }
        let gain = 10. * (energy[0] / (rate as f64 * 0.000000125)).log10();
        assert!((gain - 27.73).abs() < 0.2, "{rate} {gain}");
        let after = 10. * (energy[2] / energy[0]).log10();
        assert!((-0.8..-0.05).contains(&after), "{rate} {after}");
    }
}

#[test]
fn transpose_moves_a_bass_note_by_the_requested_interval() {
    for rate in [44100, 48000, 96000] {
        for (semitones, splice) in [
            (-12., 0.),
            (-3., 0.),
            (5., 0.),
            (12., 0.),
            (-12., 1.),
            (-4., 1.),
            (-5., 1.),
            (5., 1.),
            (12., 1.),
        ] {
            let mut v = DEFAULTS;
            v[2] = 0.;
            v[5] = 0.;
            v[24] = 0.;
            v[4] = semitones;
            v[40] = splice;
            let mut channel = Channel::new(rate as f64, [[None, None], [None, None]]).unwrap();
            channel.configure(v);
            assert_eq!(channel.pitch_latency() == 0, splice == 1.);
            let mut crossings = 0;
            let mut last = 0.;
            for i in 0..2 * rate {
                let x = 0.05 * (std::f64::consts::TAU * 100. * i as f64 / rate as f64).sin();
                let y = channel.frame([x; 2])[0];
                if i >= rate && last <= 0. && y > 0. {
                    crossings += 1;
                }
                last = y;
            }
            let hz = 100. * 2_f64.powf(semitones / 12.);
            assert!((crossings as f64 - hz).abs() < 2., "{rate} {semitones} {crossings} {hz}");
        }
    }
}

#[test]
fn both_drives_keep_their_own_even_and_odd_harmonics() {
    for (high, target) in [(false, [-65.39, -80.15, -80.27]), (true, [-53.60, -93.31, -108.29])] {
        let mut drive = drive::Drive::new(48000., high);
        drive.update(0.5, if high { 800. } else { 400. }, 0.);
        let mut bins = [[0.; 2]; 3];
        for i in 0..24000 {
            let angle = std::f64::consts::TAU * i as f64 / 480.;
            let sample = drive.process(angle.sin() * 10_f64.powf(-1.2));
            if i >= 12000 {
                for (index, bin) in bins.iter_mut().enumerate() {
                    let (sin, cos) = (angle * (index + 1) as f64).sin_cos();
                    bin[0] += sample * sin;
                    bin[1] += sample * cos;
                }
            }
        }
        for ([a, b], expected) in bins.into_iter().zip(target) {
            let actual = 20. * (a.hypot(b) / 6000.).log10();
            assert!((actual - expected).abs() < 0.1, "{high}: {actual} vs {expected}");
        }
    }
}

#[test]
fn gate_expands_quiet_notes_and_recovers_the_same_gain_from_above() {
    let mut gate = Gate::new(48000.);
    for (db, expected) in [(-72., -27.), (-36., 0.), (-72., -27.), (-63., -14.7), (-60., -11.8)] {
        for i in 0..14400 {
            gate.tick(10_f64.powf(db / 20.) * (std::f64::consts::TAU * i as f64 / 48.).sin(), -60.);
        }
        let gain = 20. * gate.gain.log10();
        assert!((gain - expected).abs() < 0.5, "{gain}");
    }
}

#[test]
fn crossover_compensation_delays_the_dry_path_by_the_announced_frames() {
    for rate in [44100., 48000., 96000.] {
        let mut channel = Channel::new(rate, [[None, None], [None, None]]).unwrap();
        let mut v = DEFAULTS;
        for i in [2, 5, 24] {
            v[i] = 0.;
        }
        channel.configure(v);
        for i in 0..channel.base_latency() + 10 {
            let sample = channel.frame([if i == 0 { 1. } else { 0. }; 2]);
            assert_eq!(sample, [if i == channel.base_latency() { 1. } else { 0. }; 2]);
        }
    }
}

#[test]
fn input_gain_cannot_open_the_gate() {
    let mut quiet = make();
    let mut boosted = make();
    let mut v = DEFAULTS;
    v[2] = 1.;
    v[3] = -60.;
    v[5] = 0.;
    v[24] = 0.;
    v[0] = 0.;
    quiet.configure(v);
    v[0] = 9.;
    boosted.configure(v);
    let gain = 10_f64.powf(9. / 20.);
    for i in 0..24000 {
        let level = if i < 4800 { 0.02 } else { 0.0004 };
        let x = level * (std::f64::consts::TAU * i as f64 / 48.).sin();
        let a = quiet.frame([x; 2])[0];
        let b = boosted.frame([x; 2])[0];
        assert!((a * gain - b).abs() < 1e-12);
    }
    assert!(boosted.meters()[1] < 0.1);
}

#[test]
fn changing_drive_at_silence_does_not_charge_the_coupling_filter() {
    for high in [true, false] {
        let mut drive = drive::Drive::new(48000., high);
        for i in 0..101 {
            drive.update(i as f64 / 100., 400., 0.);
            assert_eq!(drive.process(0.), 0.);
        }
    }
}

#[test]
fn dynamic_drive_is_silent_at_rest_and_stable_at_full_drive() {
    for rate in [44100., 48000., 96000.] {
        let mut c = Channel::new(rate, [[None, None], [None, None]]).unwrap();
        let mut v = DEFAULTS;
        v[41] = 1.;
        v[11] = 1.;
        v[14] = 1.;
        c.configure(v);
        for _ in 0..256 {
            assert_eq!(c.frame([0.; 2]), [0.; 2]);
        }
        let mut peak = 0f64;
        for i in 0..8192 {
            let y = c.frame([(i as f64 * 0.04).sin(); 2]);
            assert!(y[0].is_finite());
            peak = peak.max(y[0].abs());
        }
        assert!(peak > 0.);
    }
}

#[test]
fn linked_cabinet_uses_active_mic_levels_on_the_dry_low_band() {
    let mut channel = make();
    let mut v = DEFAULTS;
    v[29] = -8.;
    v[36] = 2.;
    v[30] = 1.;
    v[38] = 1.;
    for (linked, a, b, trim) in [
        (0., 1., 1., 0.),
        (1., 1., 1., -3.),
        (1., 0., 1., 2.),
        (1., 1., 0., -8.),
        (1., 0., 0., 0.),
    ] {
        v[42] = linked;
        v[25] = a;
        v[32] = b;
        channel.configure(v);
        assert!((channel.levels[2] - 10_f64.powf((v[9] + trim) / 20.)).abs() < 1e-12);
    }
    v[25] = 1.;
    channel.set_cabinet(None);
    channel.configure(v);
    assert_eq!(channel.levels[2], 10_f64.powf(v[9] / 20.));
}

#[test]
fn only_linked_cabinets_pass_upper_bands_with_both_mics_off() {
    let mut v = DEFAULTS;
    for i in [2, 6, 25, 32] {
        v[i] = 0.;
    }
    let mut legacy = make();
    legacy.configure(v);
    v[42] = 1.;
    let mut linked = make();
    linked.configure(v);
    v[24] = 0.;
    let mut bypass = make();
    bypass.configure(v);
    let mut heard = false;
    for i in 0..2048 {
        let input = [(i as f64 * 0.1).sin() * 0.1; 2];
        let out = linked.frame(input);
        assert_eq!(out, bypass.frame(input));
        assert_eq!(legacy.frame(input), [0.; 2]);
        heard |= out[0].abs() > 1e-6;
    }
    assert!(heard);
}
