//! The clamp allocates nothing per frame once its state is made.

use crate::{SafetyState, clamp, clamp_dimmer_bytes};
use fixture::Attribute;
use light_safety::{SafetyAction, SafetyRules};

use crate::tests::values;

architect::rt::count_allocations!();

#[test]
fn a_frame_allocates_nothing() {
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: 3.0,
            enabled: false,
        })
        .unwrap();
    let panic = rules.apply(&SafetyAction::Panic).unwrap();
    let chans: Vec<u32> = (1..=64).collect();
    let mut state = SafetyState::new(chans.iter().copied(), []);
    let dimmers: Vec<(u32, f32)> = chans.iter().map(|c| (*c, 0.0)).collect();
    let mut map = values(&dimmers, &[(1, 1.0)]);
    let mut bytes = vec![0u8; 512];
    let offsets: Vec<usize> = (0..64).map(|i| i * 8).collect();
    let mut byte_state = SafetyState::for_channels(offsets.len());
    architect::rt::assert_no_alloc(|| {
        for k in 0..2_000u32 {
            let level = if k % 4 < 2 { 1.0 } else { 0.0 };
            for chan in &chans {
                if let Some(v) = map.get_mut(&(*chan, Attribute::Dimmer)) {
                    *v = level;
                }
            }
            let rules = if k % 500 == 0 { &panic } else { &rules };
            clamp(&mut map, rules, &mut state, 1.0 / 44.0);
            bytes.fill(if k % 2 == 0 { 255 } else { 0 });
            clamp_dimmer_bytes(&mut bytes, &offsets, rules, &mut byte_state, 1.0 / 44.0);
        }
    });
}

/// Heads turning in and out of a zone, one with nowhere to point: the same.
#[test]
fn turning_heads_past_a_zone_allocates_nothing() {
    use crate::movement::Head;
    use light_safety::{KeepOut, MovementLimit};
    use patch::{Placement, Quat, Selection, Vec3};
    let zone = KeepOut {
        name: "Audience".into(),
        from: Vec3 { x: -6.0, y: -12.0, z: 0.0 },
        to: Vec3 { x: 6.0, y: -3.0, z: 2.2 },
        margin_deg: 5.0,
    };
    let limit = MovementLimit {
        target: Selection::Chans((1..=8).collect()),
        pan: None,
        tilt: None,
        max_deg_per_second: Some(300.0),
        keep_out: vec![zone],
    };
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetMovement { movement: vec![limit] })
        .unwrap();
    let hung = |chan: u32| {
        let orientation = Quat {
            w: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let position = Vec3 {
            x: f64::from(chan),
            y: 0.0,
            z: 5.0,
        };
        Head {
            placement: (chan != 8).then_some(Placement { position, orientation }),
            ..Head::default()
        }
    };
    let mut state = SafetyState::new(1..=8, []).with_movement(&rules, (1..=8).map(|chan| (chan, hung(chan))), |_| (1..=8).collect());
    let dimmers: Vec<(u32, f32)> = (1..=8).map(|chan| (chan, 1.0)).collect();
    let mut map = values(&dimmers, &[]);
    for chan in 1..=8 {
        map.insert((chan, Attribute::Pan), 180.0);
        map.insert((chan, Attribute::Tilt), 0.0);
    }
    let older = state.clone();
    let mut darkened = 0;
    architect::rt::assert_no_alloc(|| {
        state.carry_from(&older, Some);
        for k in 0..2_000u32 {
            match k % 200 {
                150 => state.hold(Some(3)),
                170 => state.release(),
                _ => {}
            }
            for chan in 1..=8 {
                *map.get_mut(&(chan, Attribute::Dimmer)).unwrap() = 1.0;
                *map.get_mut(&(chan, Attribute::Pan)).unwrap() = if k % 90 < 45 { 180.0 } else { 90.0 };
                *map.get_mut(&(chan, Attribute::Tilt)).unwrap() = (k % 100) as f32;
            }
            darkened += clamp(&mut map, &rules, &mut state, 1.0 / 44.0).darkened;
        }
    });
    assert!(darkened > 2_000, "the one with no place always, the others on their way");
}
