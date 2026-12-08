//! The clamp allocates nothing per frame once its state is made.

use fixture::Attribute;
use light_safety::{SafetyAction, SafetyRules};
use light_safety_engine::{SafetyState, clamp, clamp_dimmer_bytes};

use crate::values;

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
