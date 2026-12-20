use super::*;
use std::f64::consts::TAU;
dsp_core::install_counting_allocator!();

#[test]
fn exact_latency_and_flat_reconstruction() {
    for factor in [
        OversampleFactor::Off,
        OversampleFactor::X2,
        OversampleFactor::X4,
        OversampleFactor::X8,
    ] {
        for ms in [0., 3.7, 15.] {
            let mut p = Config {
                range_db: 0.,
                lookahead_ms: ms,
                band: Band::Split(factor),
                ..Default::default()
            }
            .prepare(44100.)
            .processor();
            let delay = (ms * 44.1).round() as usize + factor.latency_samples();
            assert_eq!(p.latency(), delay);
            let frame = |i: usize| [(i as f64 * 0.37).cos(), (i as f64 * 1.53).sin()];
            for i in 0usize..2048 {
                assert_eq!(p.process(frame(i), None), i.checked_sub(delay).map_or([0.; 2], frame));
            }
        }
    }
}

fn vowel(i: usize) -> f64 {
    let t = i as f64 * TAU * 200. / 48000.;
    0.25 * t.sin() + 0.15 * (t * 4.).sin() + 0.08 * (t * 32.).sin()
}

#[test]
fn vocal_rejects_bright_vowels_and_reduces_both_fricatives() {
    for (lo, hi) in [(4000., 6500.), (6500., 10000.)] {
        let mut p = Config {
            lookahead_ms: 0.,
            ..Default::default()
        }
        .prepare(48000.)
        .processor();
        let mut seed = 2367_u32;
        let mut input = 0.;
        let mut output = 0.;
        // Equal-amplitude partials with seeded random phases across each noise band.
        let phases: [f64; 96] = std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            TAU * f64::from(seed) / f64::from(u32::MAX)
        });
        for i in 0..24000 {
            let noise = if (8000..14000).contains(&i) {
                phases
                    .iter()
                    .enumerate()
                    .map(|(j, phase)| {
                        let hz = lo + (hi - lo) * (j as f64 + 0.5) / 96.;
                        (i as f64 * TAU * hz / 48000. + phase).sin()
                    })
                    .sum::<f64>()
                    * 0.038
            } else {
                0.
            };
            let x = vowel(i) + noise;
            let y = p.process([x; 2], None)[0];
            if (3000..8000).contains(&i) {
                assert!((x - y).abs() < 1e-5, "vowel GR {}", p.reduction_db());
            }
            if (9000..14000).contains(&i) {
                input += x * x;
                output += y * y;
            }
        }
        assert!(10. * (input / output).log10() > 4.);
    }
}

#[test]
fn external_key_and_listen_preserve_the_unselected_component() {
    for channel in [StereoLinkMode::MidOnly, StereoLinkMode::SideOnly] {
        let c = Config {
            mode: Mode::Allround,
            channel,
            external: true,
            lookahead_ms: 0.,
            ..Default::default()
        };
        let mut wet = c.prepare(48000.).processor();
        let mut listen = Config {
            monitor: Monitor::Listen,
            ..c
        }
        .prepare(48000.)
        .processor();
        for i in 0..3000 {
            let v = (i as f64 * 0.92).sin();
            let key = Some([v, if channel == StereoLinkMode::MidOnly { v } else { -v }]);
            let x = [0.6, 0.2];
            let y = wet.process(x, key);
            let removed = listen.process(x, key);
            for j in 0..2 {
                assert!((x[j] - y[j] - removed[j]).abs() < 1e-12);
            }
            assert_eq!(
                removed[0],
                if channel == StereoLinkMode::MidOnly {
                    removed[1]
                } else {
                    -removed[1]
                }
            );
        }
        assert!(wet.reduction_db() > 5.);
    }
}
#[test]
fn realtime_changes_do_not_allocate() {
    let mut p = Config::default().prepare(48000.).processor();
    dsp_core::golden::assert_no_alloc(|| {
        for f in [OversampleFactor::X8, OversampleFactor::Off] {
            p.apply(Config {
                band: Band::Split(f),
                lookahead_ms: 15.,
                ..Default::default()
            });
            for i in 0..2048 {
                std::hint::black_box(p.process([vowel(i); 2], None));
            }
        }
    });
}

#[test]
fn vocal_discounts_a_bright_metallic_decay_that_keys_allround() {
    let mut vocal = Config::default().prepare(48000.).processor();
    let mut bus = Config {
        mode: Mode::Allround,
        ..Default::default()
    }
    .prepare(48000.)
    .processor();
    let mut peaks = [0f64; 2];
    for i in 0..12000 {
        let t = TAU * i as f64 / 48000.;
        let sample = [6100., 8347., 11934., 14129., 16051., 18331., 19693.]
            .into_iter()
            .map(|hz| (t * hz).sin())
            .sum::<f64>()
            * 0.09
            * (-t * 1.8).exp();
        for (j, p) in [&mut vocal, &mut bus].into_iter().enumerate() {
            p.process([sample; 2], None);
            peaks[j] = peaks[j].max(p.reduction_db());
        }
    }
    assert!(peaks[0] < 0.5 && peaks[1] > 5., "{peaks:?}");
}
#[test]
fn independent_link_and_key_audition() {
    let c = Config {
        external: true,
        lookahead_ms: 0.,
        mode: Mode::Allround,
        ..Default::default()
    };
    let mut independent = Config { link: 0., ..c }.prepare(48000.).processor();
    let mut linked = c.prepare(48000.).processor();
    let mut audition = Config {
        monitor: Monitor::Detection,
        ..c
    }
    .prepare(48000.)
    .processor();
    let mut peak = 0f64;
    for i in 0..3000 {
        let key = Some([(i as f64 * 0.87).sin(), 0.]);
        let out = independent.process([0.4; 2], key);
        assert_eq!(out[1], 0.4);
        let pair = linked.process([0.4; 2], key);
        assert_eq!(pair[0], pair[1]);
        let detected = audition.process([0.; 2], key);
        assert_eq!(detected[1], 0.);
        peak = peak.max(detected[0].abs());
    }
    assert!(peak > 0.5 && linked.reduction_db() > 5.);
}

#[test]
fn split_reduces_highs_more_than_lows_and_obeys_range() {
    for factor in [
        OversampleFactor::Off,
        OversampleFactor::X2,
        OversampleFactor::X4,
        OversampleFactor::X8,
    ] {
        let mut p = Config {
            external: true,
            lookahead_ms: 0.,
            mode: Mode::Allround,
            band: Band::Split(factor),
            ..Default::default()
        }
        .prepare(48000.)
        .processor();
        let mut energy = [0.; 2];
        for i in 0..12000 {
            let t = TAU * i as f64 / 48000.;
            let x = [(200. * t).sin(), (12000. * t).sin()];
            let y = p.process(x, Some([(7000. * t).sin(); 2]));
            assert!(p.reduction_db() <= 6.00001);
            if i >= 6000 {
                for j in 0..2 {
                    energy[j] += y[j] * y[j];
                }
            }
        }
        assert!((energy[0] / 3000. - 1.).abs() < 0.01, "{factor:?} {energy:?}");
        assert!(energy[1] < 1500., "{factor:?} {energy:?}");
    }
}
