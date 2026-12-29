use super::*;

const RATE: f64 = 48_000.0;

fn chain(set: impl FnOnce(&mut PhaserChain)) -> PhaserChain {
    let mut chain = PhaserChain::new();
    set(&mut chain);
    chain.update(AudioConfig {
        sample_rate: RATE,
        max_buffer_size: 512,
    });
    chain
}

/// Its gain at each of `hz`, from what it makes of a click, on either side.
fn gains(chain: &mut PhaserChain, hz: &[f64]) -> [Vec<f64>; 2] {
    let (mut l, mut r) = (vec![0.0; 1 << 15], vec![0.0; 1 << 15]);
    (l[0], r[0]) = (1.0, 1.0);
    chain.process(&mut l, &mut r);
    let at = |out: &[f64], hz: f64| {
        let step = TAU * hz / RATE;
        let (re, im) = out.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, x)| {
            let (sin, cos) = (step * n as f64).sin_cos();
            (re + x * cos, im - x * sin)
        });
        f64::hypot(re, im)
    };
    [l, r].map(|out| hz.iter().map(|hz| at(&out, *hz)).collect())
}

/// Standing still, every number of notches is silent where [`notch`] says,
/// whatever comes round again.
#[test]
fn its_notches_are_where_they_are_said_to_be() {
    for notches in 1..=NOTCHES {
        for feedback in [0.0, 0.5, 0.9] {
            let mut still = chain(|c| {
                c.depth = 0.0;
                c.feedback = feedback;
                c.centre_hz = 1_000.0;
                c.notches = notches;
            });
            let hz: Vec<f64> = (0..notches).map(|n| notch(n, notches, 1_000.0, RATE)).collect();
            assert!(hz.is_sorted() && (hz[0]..=hz[notches - 1]).contains(&1_000.0) || notches == 1);
            for side in gains(&mut still, &hz) {
                assert!(
                    side.iter().all(|gain| *gain < 1.0e-3),
                    "{notches} at {hz:.0?} Hz, {feedback} fed back: {side:?}"
                );
            }
        }
    }
}

/// Between its notches it lets everything through, louder with feedback, but
/// never by more than it says.
#[test]
fn its_peaks_stay_within_bounds() {
    for (feedback, most_db) in [(0.0, 0.1), (0.5, 3.0), (0.9, 8.1)] {
        let mut still = chain(|c| {
            c.depth = 0.0;
            c.feedback = feedback;
            c.notches = 4;
        });
        let hz: Vec<f64> = (0..200).map(|i| 30.0 * 1.03f64.powi(i)).collect();
        let peak = gains(&mut still, &hz)[0].iter().copied().fold(0.0, f64::max);
        let db = 20.0 * peak.log10();
        assert!((most_db - 3.0..=most_db).contains(&db), "{feedback} fed back: {db:.2} dB");
    }
}

#[test]
fn without_its_mix_it_is_the_sound_that_came() {
    let mut dry = chain(|c| c.mix = 0.0);
    let sound: Vec<f64> = (0..2_000).map(|n| ((n * 37 % 101) as f64 / 50.5 - 1.0) * 0.5).collect();
    let (mut l, mut r) = (sound.clone(), sound.clone());
    dry.process(&mut l, &mut r);
    assert_eq!((&l, &r), (&sound, &sound));
}

/// The right side runs ahead by [`apart`], and with no width the sides are one.
#[test]
fn its_width_sets_the_sides_apart() {
    let sound: Vec<f64> = (0..48_000).map(|n| (n as f64 * 0.11).sin() * 0.3).collect();
    let play = |width: f64| {
        let mut chain = chain(|c| c.width = width);
        let (mut l, mut r) = (sound.clone(), sound.clone());
        chain.process(&mut l, &mut r);
        l.iter().zip(&r).map(|(l, r)| (l - r).abs()).fold(0.0, f64::max)
    };
    assert_eq!(play(0.0), 0.0);
    assert!(play(1.0) > 0.05);
    assert_eq!(apart(1.0), 0.5);
}

/// Turning anything while it plays, the number of notches too, never steps
/// the sound: a low tone's own steepest rise, and a little for the sweep.
#[test]
fn turning_it_never_clicks() {
    const HZ: f64 = 110.0;
    let mut chain = chain(|c| c.rate_hz = 0.3);
    let mut before = None;
    let mut most = 0.0f64;
    for block in 0..400 {
        match block {
            100 => chain.notches = 4,
            150 => chain.feedback = 0.9,
            200 => chain.centre_hz = 2_400.0,
            250 => chain.notches = 1,
            300 => (chain.depth, chain.width) = (1.0, 1.0),
            350 => chain.mix = 0.2,
            _ => {}
        }
        let mut l: Vec<f64> = (0..128).map(|n| ((block * 128 + n) as f64 * TAU * HZ / RATE).sin()).collect();
        let mut r = l.clone();
        chain.process(&mut l, &mut r);
        for x in l {
            most = most.max(before.map_or(0.0, |before: f64| (x - before).abs()));
            before = Some(x);
        }
    }
    // 8 dB of peak on the tone's own slope.
    let own = TAU * HZ / RATE * 2.6;
    assert!(most < own, "a step of {most:.4}, where the tone has {own:.4}");
    assert_eq!(chain.playing, 1);
}

/// Synced, its cycle starts on the beat, wherever it was when the song began.
#[test]
fn synced_it_finds_the_beat() {
    let mut chain = chain(|c| c.cycle_quarters = Some(1.0));
    let mut beat = 0.37;
    for _ in 0..4_000 {
        chain.set_transport(TransportInfo {
            position_qn: beat,
            tempo_bpm: 120.0,
            playing: true,
        });
        chain.process(&mut [0.0; 128], &mut [0.0; 128]);
        beat += 128.0 / RATE * 2.0;
    }
    let off = (chain.moment().phase - beat).rem_euclid(1.0);
    assert!(off.min(1.0 - off) < 0.01, "{off} of a cycle off the beat");
}

/// The filters stand where the picture has them at the phase it tells.
#[test]
fn its_filters_follow_its_phase() {
    let mut chain = chain(|c| (c.rate_hz, c.depth) = (3.0, 1.0));
    for _ in 0..300 {
        chain.process(&mut [0.0; 160], &mut [0.0; 160]);
        let drawn = Side::coefficient(swept(700.0, 1.0, chain.moment().phase), RATE);
        assert!((chain.sides[0].at - drawn).abs() < 2.0e-3, "{} and {drawn}", chain.sides[0].at);
    }
}
