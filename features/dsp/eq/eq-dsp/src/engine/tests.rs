use super::*;

const SR: f64 = 48_000.0;
const BLOCK: usize = 512;

/// A bell at 1 kHz that rides down to −12 dB when its detector hears level,
/// at a fixed −40 dB threshold so the ride does not wait on learning.
fn ducking_band(external_key: bool) -> FtsEq {
    let mut eq = FtsEq::new(SR);
    eq.prepare(SR, BLOCK as u32);
    eq.set_canonical_band(
        0,
        BandConfig {
            used: true,
            enabled: true,
            freq_hz: 1_000.0,
            gain_db: 0.0,
            q: 1.0,
            shape: 0,
            ..BandConfig::default()
        },
        BandDynamics {
            range_db: -12.0,
            threshold_db: -40.0,
            auto: false,
            attack_pct: 10.0,
            external_key,
            ..BandDynamics::default()
        },
    );
    eq
}

/// Run a second of near-silent programme with a loud 1 kHz key beside it,
/// and say where the band's gain ended up.
fn gain_after_a_loud_key(eq: &mut FtsEq, keyed: bool) -> f64 {
    let quiet = 1.0e-4;
    let mut phase = 0.0f64;
    for _ in 0..(SR as usize / BLOCK) {
        let mut l = [quiet; BLOCK];
        let mut r = [quiet; BLOCK];
        let mut key = [0.0; BLOCK];
        for k in &mut key {
            *k = 0.5 * phase.sin();
            phase += std::f64::consts::TAU * 1_000.0 / SR;
        }
        let key = keyed.then_some((&key[..], &key[..]));
        eq.process_keyed(&mut l, &mut r, key);
    }
    eq.live_dyn_gain_db(0).unwrap_or(0.0)
}

#[test]
fn a_keyed_band_rides_on_the_side_chain() {
    let mut eq = ducking_band(true);
    let g = gain_after_a_loud_key(&mut eq, true);
    assert!(g < -6.0, "a loud key should duck a keyed band: {g:.2} dB");
}

#[test]
fn a_band_that_is_not_keyed_ignores_the_side_chain() {
    let mut eq = ducking_band(false);
    let g = gain_after_a_loud_key(&mut eq, true);
    assert!(g > -1.0, "an unkeyed band hears only its own quiet input: {g:.2} dB");
}

#[test]
fn a_keyed_band_with_no_key_routed_hears_its_own_input() {
    let mut eq = ducking_band(true);
    let g = gain_after_a_loud_key(&mut eq, false);
    assert!(g > -1.0, "with no key, a keyed band hears its own quiet input: {g:.2} dB");
}

#[test]
fn returning_to_linear_phase_does_not_replay_a_previous_take() {
    let mut eq = FtsEq::new(SR);
    eq.prepare(SR, BLOCK as u32);
    let mode = crate::PhaseMode::LinearPhase(crate::LinearPhaseResolution::Low);
    eq.set_phase_mode(mode);
    let (mut l, mut r) = ([0.; BLOCK], [0.; BLOCK]);
    l[0] = 1.;
    eq.process(&mut l, &mut r);
    eq.set_phase_mode(crate::PhaseMode::ZeroLatency);
    eq.set_phase_mode(mode);
    for _ in 0..10 {
        l.fill(0.);
        r.fill(0.);
        eq.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.abs() < 1e-8));
    }
}

#[test]
fn audition_respects_stereo_placement() {
    use crate::Placement;
    let mut eq = FtsEq::new(SR);
    eq.prepare(SR, BLOCK as u32);
    for placement in [Placement::Left, Placement::Right, Placement::Mid, Placement::Side] {
        eq.set_band(
            0,
            BandConfig {
                used: true,
                placement,
                ..Default::default()
            },
        );
        eq.set_listen(Some((0, 1)));
        let mut l = [0.; BLOCK];
        let mut r = [0.; BLOCK];
        l[0] = 1.;
        r[0] = 0.5;
        eq.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).any(|x| x.abs() > 0.01));
        assert!(l.iter().zip(r).all(|(&a, b)| match placement {
            Placement::Left => b == 0.,
            Placement::Right => a == 0.,
            Placement::Mid => a == b,
            Placement::Side => a == -b,
            Placement::Stereo => false,
        }));
    }
}
