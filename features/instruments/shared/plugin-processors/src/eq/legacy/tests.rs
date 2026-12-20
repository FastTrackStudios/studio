use alloc::vec;

use super::*;
use crate::BlockProcessor;

fn contract_ids() -> Vec<String> {
    ::eq::parameters()
        .into_iter()
        .map(|p| match p.id {
            parameters::ParameterId::Name(name) => name,
            parameters::ParameterId::Number(n) => format!("{n}"),
        })
        .collect()
}

/// Every old id, one by one, and the contract id it reads as.
#[test]
fn every_old_id_has_its_contract_id() {
    let contract = contract_ids();
    let old = targets();
    assert_eq!(old.len(), TARGETS);
    let mut seen: Vec<String> = Vec::new();
    for (index, target) in old.iter().enumerate() {
        let id = contract_id(target.id).unwrap_or_else(|| panic!("{} has no contract id", target.id));
        assert!(contract.contains(&id), "{} → {id}, which the contract doesn't have", target.id);
        let (band, field) = (index / FIELDS + 1, index % FIELDS);
        assert_eq!(
            target.id,
            match (index >= BANDS * FIELDS, field) {
                (true, _) => String::from(target.id),
                (false, 0) => format!("band.{band}.used"),
                (false, 1) => format!("band.{band}.on"),
                (false, 2) => format!("band.{band}.shape"),
                (false, 3) => format!("band.{band}.freq"),
                (false, 4) => format!("band.{band}.gain"),
                (false, 5) => format!("band.{band}.q"),
                (false, _) => format!("band.{band}.slope"),
            }
        );
        let expected = match (index >= BANDS * FIELDS, field) {
            (true, _) if target.id == "gain_scale" => String::from("gain_scale"),
            (true, _) => String::from("output_gain"),
            (false, 0 | 1) => format!("on_{band}"),
            (false, 2) => format!("type_{band}"),
            (false, 3) => format!("freq_{band}"),
            (false, 4) => format!("gain_{band}"),
            (false, 5) => format!("q_{band}"),
            (false, _) => format!("slope_{band}"),
        };
        assert_eq!(id, expected, "{}", target.id);
        // Only a band's used and on share one.
        if field != 1 || index >= BANDS * FIELDS {
            assert!(!seen.contains(&id), "{id} twice");
        }
        seen.push(id);
    }
    assert_eq!(seen.len(), TARGETS);
    assert_eq!(contract_id("band.25.freq"), None);
    assert_eq!(contract_id("band.0.freq"), None);
    assert_eq!(contract_id("band.3.width"), None);
    assert_eq!(contract_id("freq_3"), None, "a contract id isn't an old one");
    assert!(is_old("band.7.freq") && !is_old("freq_7"));
    // The one id both tables have: old only beside another.
    assert!(is_old("gain_scale") && !only_old("gain_scale") && only_old("output") && only_old("band.1.used"));
    let contract = contract_ids();
    for target in targets() {
        assert_eq!(only_old(target.id), !contract.iter().any(|c| c == target.id), "{}", target.id);
    }
}

#[test]
fn the_positions_are_the_contracts() {
    assert_eq!(::eq::position(::eq::id::GAIN_SCALE), Some(GAIN_SCALE_POSITION));
    assert_eq!(::eq::position(::eq::id::OUTPUT), Some(OUTPUT_POSITION));
    let values = contract_values(&defaults());
    for band in 0..BANDS {
        for (field, id) in ::eq::BAND_IDS.iter().take(6).enumerate() {
            assert_eq!(Some(values[band * 6 + field].0), ::eq::band_position(band, id), "band {band} {id}");
        }
    }
    // Every old target's value lands on its contract id's position.
    let contract = contract_ids();
    for (index, target) in targets().iter().enumerate() {
        let id = contract_id(target.id).unwrap_or_default();
        let position = contract.iter().position(|c| *c == id);
        let slot = if index >= BANDS * FIELDS {
            index - (TARGETS - COUNT)
        } else {
            index / FIELDS * 6 + (index % FIELDS).saturating_sub(1)
        };
        assert_eq!(Some(values[slot].0), position, "{}", target.id);
    }
}

#[test]
fn an_old_default_state_is_every_band_off_and_flat() {
    let parameters = ::eq::parameters();
    for (position, value) in contract_values(&defaults()) {
        let parameters::ParameterId::Name(name) = &parameters[position].id else {
            panic!("named")
        };
        if name.starts_with("on_") {
            assert_eq!(value, 0.0, "{name}");
        }
        if name == "gain_scale" {
            assert_eq!(value, 100.0);
        }
        if name == "output_gain" {
            assert_eq!(value, 0.0);
        }
    }
}

#[test]
fn a_band_sounds_only_when_it_was_used_and_on() {
    let mut old = defaults();
    let on = |old: &[f32]| contract_values(old)[0].1;
    assert_eq!(on(&old), 0.0, "not used");
    old[0] = 1.0;
    assert_eq!(on(&old), 1.0, "used, on by default");
    old[1] = 0.0;
    assert_eq!(on(&old), 0.0, "used and bypassed");
}

/// How many of `values` don't turn back exactly through `forward` (each of
/// those must land within `ulps` `f64` ulps).
fn misses(
    values: impl Iterator<Item = f32>,
    convert: fn(f32) -> f64,
    forward: fn(f64) -> f64,
    old: fn(f32) -> f64,
    ulps: u64,
) -> (usize, usize) {
    let (mut missed, mut count) = (0, 0);
    for value in values {
        let (back, old) = (forward(convert(value)), old(value));
        count += 1;
        if back.to_bits() != old.to_bits() {
            missed += 1;
            assert!(back.to_bits().abs_diff(old.to_bits()) <= ulps, "{value}: {back} for {old}");
        }
    }
    (missed, count)
}

/// A converted value turns back into exactly what the old engine was
/// given, through the contract's own mapping, on a sweep of each range: a
/// gain scale always, six Qs in seven, two outputs in three. For the rest no
/// `f64` lands on the old value (the mapping's results step past it): the
/// nearest lands one `f64` ulp from a Q, a few from an output's gain, a
/// part in 10^15 at most.
#[test]
fn a_converted_value_plays_the_old_bits() {
    let sweep = |min: f32, max: f32| (0..=20_000).map(move |i| min + (max - min) * (i as f32 / 20_000.0));
    let (missed, count) = misses(sweep(0.025, 40.0), q, eq_dsp::stage::band_q, f64::from, 1);
    assert!(missed * 5 < count, "{missed} of {count} Qs missed");
    let (missed, _) = misses(sweep(0.0, 2.0).chain([0.8]), gain_scale, eq_dsp::stage::gain_scale, f64::from, 0);
    assert_eq!(missed, 0, "gain scales missed");
    let (missed, count) = misses(
        sweep(-24.0, 24.0),
        output,
        eq_dsp::stage::output_gain,
        |db| f64::from(crate::db_to_gain(db)),
        4,
    );
    assert!(missed * 2 < count, "{missed} of {count} outputs missed");
    // The old defaults land exactly, as do most the pinned chain holds;
    // its 7 is a miss (`signal-dsp`'s `tests/legacy_eq.rs` renders it bit
    // for bit all the same).
    for old in [0.707_f32, 2.3, 0.9] {
        assert_eq!(eq_dsp::stage::band_q(q(old)).to_bits(), f64::from(old).to_bits(), "{old}");
    }
    assert_eq!(eq_dsp::stage::band_q(q(7.0)), 7.0_f64.next_up());
    for old in [0.0_f32, -2.5] {
        assert_eq!(
            eq_dsp::stage::output_gain(output(old)).to_bits(),
            f64::from(crate::db_to_gain(old)).to_bits(),
            "{old}"
        );
    }
}

#[test]
fn a_converted_value_is_the_plain_conversion_within_an_ulp_or_so() {
    assert!((q(0.707) - 0.707_f64.mul_add(core::f64::consts::SQRT_2, 0.0)).abs() < 1e-6);
    assert_eq!(gain_scale(1.0), 100.0);
    assert_eq!(output(0.0), 0.0);
    assert!((output(-2.5) + 2.5).abs() < 1e-5);
}

/// An engine built as `engines::build` builds one: every target at its
/// default, then reset.
fn at_defaults(mut engine: Box<dyn BlockProcessor>) -> Box<dyn BlockProcessor> {
    for (i, spec) in engine.params().iter().enumerate() {
        engine.set_param(i, spec.default);
    }
    engine.reset();
    engine
}

/// `old` (by old index) played by the old engine and, converted, by the new
/// one, on the same input: their outputs' bits.
fn both(old: &[(usize, f32)]) -> (Vec<u32>, Vec<u32>) {
    let mut was = at_defaults(Box::new(super::old_engine::CanonicalEqEngine::new(48_000.0, 256)));
    let mut state = defaults();
    for (i, v) in old {
        was.set_param(*i, *v);
        state[*i] = *v;
    }
    was.reset();
    let mut now = at_defaults(Box::new(crate::eq::StageEngine::new(48_000.0, 256)));
    // Only what an upgraded block holds: every band's on, the named bands'
    // fields, the named globals (the rest stay at the contract's defaults,
    // which a band that's off never hears).
    let named: Vec<usize> = old.iter().map(|(i, _)| i / FIELDS).collect();
    for (at, (position, value)) in contract_values(&state).into_iter().enumerate() {
        let write = match at.checked_sub(BANDS * 6) {
            Some(global) => old.iter().any(|(i, _)| *i == BANDS * FIELDS + global),
            None => at % 6 == 0 || named.contains(&(at / 6)),
        };
        if write {
            now.set_param_exact(position, value);
        }
    }
    now.reset();
    let mut seed = 0x9e37_79b9_u32;
    let input: Vec<f32> = (0..8_192)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) - 0.5
        })
        .collect();
    let run = |engine: &mut Box<dyn BlockProcessor>| {
        let (mut l, mut r) = (input.clone(), input.iter().map(|s| -s * 0.5).collect::<Vec<f32>>());
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            engine.process(l, r);
        }
        l.iter().chain(&r).map(|s| s.to_bits()).collect::<Vec<u32>>()
    };
    (run(&mut was), run(&mut now))
}

/// Old band `band` (1 is the first) field `field` (0 used … 6 slope).
const fn at(band: usize, field: usize) -> usize {
    (band - 1) * FIELDS + field
}

/// How many frames of each channel the two engines are let differ by at
/// first. The old engine faded every band in from dry over ~5 ms at load;
/// the new one starts engaged (#1485: a dry fade sends unfiltered samples
/// through the filter's makeup gain), and the old fade's filter state takes
/// a while to die away. Measured on this input: the first frame differs
/// (by up to 0.51, the fractional cut), 2048 frames in by up to 1.1e-4,
/// from 6144 on every case is the same bits but the fractional cut, within
/// 4.7e-10 (its slope is the new fractional design's, #1485).
const SETTLED: usize = 6_144;

/// Whether `a` and `b` are within one `f32` step of each other.
fn within_a_step(a: f32, b: f32) -> bool {
    (a - b).abs() <= f32::EPSILON * a.abs().max(b.abs()).max(f32::MIN_POSITIVE)
}

#[test]
fn the_new_engine_plays_an_old_state_as_the_old_one_did_once_its_fade_in_is_over() {
    let cases: Vec<(&str, Vec<(usize, f32)>)> = vec![
        ("defaults", vec![]),
        ("a bell", vec![(at(2, 0), 1.0), (at(2, 3), 440.0), (at(2, 4), 4.5), (at(2, 5), 2.3)]),
        (
            "a low cut",
            vec![(at(1, 0), 1.0), (at(1, 2), 3.0), (at(1, 3), 80.0), (at(1, 6), 3.0)],
        ),
        (
            "a shelf at the default Q",
            vec![(at(3, 0), 1.0), (at(3, 2), 1.0), (at(3, 3), 200.0), (at(3, 4), -3.0)],
        ),
        (
            "a notch at Q 7",
            vec![(at(9, 0), 1.0), (at(9, 2), 5.0), (at(9, 3), 3_150.0), (at(9, 5), 7.0)],
        ),
        ("a bypassed band", vec![(at(5, 0), 1.0), (at(5, 1), 0.0), (at(5, 4), 12.0)]),
        (
            "a fractional high cut",
            vec![(at(12, 0), 1.0), (at(12, 2), 4.0), (at(12, 3), 15_000.0), (at(12, 6), 4.5)],
        ),
        ("the scale", vec![(at(2, 0), 1.0), (at(2, 4), 4.5), (TARGETS - 2, 0.8)]),
        ("the output", vec![(TARGETS - 1, -2.5)]),
    ];
    let mut wrong = Vec::new();
    for (name, old) in cases {
        let (was, now) = both(&old);
        let differ = was
            .chunks(8_192)
            .zip(now.chunks(8_192))
            .flat_map(|(was, now)| was[SETTLED..].iter().zip(&now[SETTLED..]))
            .filter(|(a, b)| !within_a_step(f32::from_bits(**a), f32::from_bits(**b)))
            .count();
        if differ > 0 {
            wrong.push(format!("{name}: {differ} samples"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
