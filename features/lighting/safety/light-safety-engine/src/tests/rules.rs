//! The clamp's rule, one case at a time.

use crate::{FLASH, Guard, SafetyReading, SafetyState, clamp, clamp_colours, clamp_dimmer_bytes, clamp_light_bytes};
use fixture::Attribute;
use light_safety::{Protected, SafetyAction, SafetyRules};
use patch::Selection;

use crate::strobe::{Shutter, Speed};

use crate::tests::{peak_hz, values};

const HZ: usize = 48;
const FRAME: f32 = 1.0 / 48.0;

/// A fixture's dimmer flashing at `flash_hz` (half on, half off) for
/// `seconds`, through the clamp: what comes out, and the readings.
fn flash(flash_hz: usize, seconds: usize, rules: &SafetyRules) -> (Vec<f32>, u32) {
    let period = HZ / flash_hz;
    let mut state = SafetyState::new([1], []);
    let mut map = values(&[(1, 0.0)], &[]);
    let mut out = Vec::new();
    let mut limited = 0;
    for k in 0..HZ * seconds {
        let asked = if k % period < period / 2 { 1.0 } else { 0.0 };
        map.insert((1, Attribute::Dimmer), asked);
        limited += clamp(&mut map, rules, &mut state, FRAME).strobe_limited;
        out.push(map[&(1, Attribute::Dimmer)]);
    }
    (out, limited)
}

#[test]
fn a_twelve_hertz_flash_comes_out_at_three_or_less() {
    let rules = SafetyRules::default()
        .apply(&light_safety::SafetyAction::SetVenueCeiling {
            hz: light_safety::BROADCAST_MAX_HZ,
        })
        .unwrap();
    let asked: Vec<f32> = (0..HZ * 4).map(|k| if k % 4 < 2 { 1.0 } else { 0.0 }).collect();
    assert_eq!(peak_hz(&asked, HZ), 12);
    let (out, limited) = flash(12, 4, &rules);
    let peak = peak_hz(&out, HZ);
    assert!(peak <= 3, "{peak} flashes in a second");
    assert_eq!(peak, 3, "it still flashes, at the ceiling");
    assert!(limited > 0);
}

/// A paired venue's ceiling is laid over the show's rules as they are
/// (`show_import::pairing::rig`), so the show's own can be above it.
#[test]
fn the_venues_ceiling_holds_whatever_the_shows_own_is() {
    let rules = SafetyRules {
        venue_ceiling_hz: light_safety::BROADCAST_MAX_HZ,
        ..SafetyRules::default()
    };
    assert!(rules.strobe.max_hz > rules.venue_ceiling_hz);
    let (out, _) = flash(12, 4, &rules);
    assert_eq!(peak_hz(&out, HZ), 3);
}

#[test]
fn a_two_hertz_flash_passes_untouched() {
    let rules = SafetyRules::default()
        .apply(&light_safety::SafetyAction::SetVenueCeiling {
            hz: light_safety::BROADCAST_MAX_HZ,
        })
        .unwrap();
    let (out, limited) = flash(2, 4, &rules);
    let asked: Vec<f32> = (0..HZ * 4).map(|k| if k % 24 < 12 { 1.0 } else { 0.0 }).collect();
    assert_eq!(out, asked);
    assert_eq!(limited, 0);
}

#[test]
fn a_lower_ceiling_limits_further() {
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: 1.0,
            enabled: true,
        })
        .unwrap();
    let (out, _) = flash(12, 4, &rules);
    assert_eq!(peak_hz(&out, HZ), 1);
}

#[test]
fn the_shutter_strobe_is_closed_when_strobes_are_off() {
    let off = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: 3.0,
            enabled: false,
        })
        .unwrap();
    let mut state = SafetyState::new([1, 2], []);
    let mut map = values(&[(1, 1.0)], &[(1, 0.8), (2, 0.4)]);
    clamp(&mut map, &off, &mut state, FRAME);
    assert_eq!(map[&(1, Attribute::Strobe)], 0.0);
    assert_eq!(map[&(2, Attribute::Strobe)], 0.0);
    assert_eq!(map[&(1, Attribute::Dimmer)], 1.0, "a light that stays lit is left alone");
    let mut map = values(&[], &[(1, 0.8)]);
    clamp(&mut map, &SafetyRules::default(), &mut state, FRAME);
    assert_eq!(map[&(1, Attribute::Strobe)], 0.8, "strobes on: the shutter is left alone");
}

/// With strobes off a shutter that rests open stays open, not at 0, which
/// closes some; one a cue closes stays closed. Closing and opening one is a
/// flash as the dimmer's is.
#[test]
fn a_shutter_that_rests_open_is_light_and_closing_it_is_none() {
    let open = Shutter {
        open: 1.0,
        speeds: vec![Speed::guessed(0.2, 0.8, false)],
        dims: true,
    };
    let sent = |rules: &SafetyRules, shutter: &dyn Fn(usize) -> f32| -> Vec<(f32, f32)> {
        let mut state = SafetyState::new([1], []).with_shutters([(1, open.clone())]);
        let mut frame = |k| {
            let mut map = values(&[(1, 1.0)], &[(1, shutter(k))]);
            clamp(&mut map, rules, &mut state, FRAME);
            (map[&(1, Attribute::Dimmer)], map[&(1, Attribute::Strobe)])
        };
        (0..HZ * 4).map(&mut frame).collect()
    };
    let off = no_strobes();
    assert!(sent(&off, &|_| 0.5).iter().all(|sent| *sent == (1.0, 1.0)), "a strobe: open");
    assert!(sent(&off, &|_| 0.0).iter().all(|(_, shutter)| *shutter == 0.0), "closed: closed");
    let ceiling = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    for (rules, most) in [(&off, 1), (&ceiling, 3)] {
        let light: Vec<f32> = sent(rules, &|k| if k % 6 < 3 { 1.0 } else { 0.0 })
            .into_iter()
            .map(|(dimmer, shutter)| dimmer * shutter)
            .collect();
        assert_eq!(busiest(&light), most, "eight a second by the shutter");
    }
}

/// Strobes off.
fn no_strobes() -> SafetyRules {
    SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: light_safety::DMX_MAX_FLASH_HZ,
            enabled: false,
        })
        .unwrap()
}

/// Flashes in the busiest second of `light`, a frame each.
fn busiest(light: &[f32]) -> usize {
    let (mut up, mut edge, mut at) = (false, 0.0f32, Vec::new());
    for (k, light) in light.iter().enumerate() {
        // Half a byte of rounding.
        let flash = FLASH - 0.5 / 255.0;
        if up && edge - light >= flash {
            (up, edge) = (false, *light);
        } else if !up && light - edge >= flash {
            (up, edge) = (true, *light);
            at.push(k);
        } else {
            edge = if up { edge.max(*light) } else { edge.min(*light) };
        }
    }
    let seconds = at.iter().map(|k| at.iter().filter(|other| (*k..k + HZ).contains(other)).count());
    seconds.max().unwrap_or(0)
}

/// What's asked for is a sum: a stutter's drop-out under a light that's dark
/// anyway, a hit over one that's full. Neither gets a flash past the count.
#[test]
fn a_dimmer_asked_past_its_ends_counts_as_the_light_it_gives() {
    let red = Attribute::ColorAdd {
        channel: fixture::ColorChannel::Red,
    };
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    for (high, low) in [(0.5, -0.5), (1.8, 1.0), (1.8, -1.0)] {
        for (dimmer_frames, colour_frames) in [(5, 7), (6, 16), (4, 9)] {
            let mut state = SafetyState::new([1], []);
            let light: Vec<f32> = (0..HZ * 8)
                .map(|k| {
                    let on = |frames: usize| k % frames < frames / 2;
                    let mut map = values(&[(1, if on(dimmer_frames) { high } else { low })], &[]);
                    map.insert((1, red.clone()), if on(colour_frames) { 1.0 } else { 0.0 });
                    clamp(&mut map, &rules, &mut state, FRAME);
                    map[&(1, Attribute::Dimmer)].clamp(0.0, 1.0) * map[&(1, red.clone())]
                })
                .collect();
            assert!(
                busiest(&light) <= 3,
                "{high}/{low}, {dimmer_frames} and {colour_frames} frames: {light:?}"
            );
        }
    }
}

/// White over a colour that's solved later is light over it.
#[test]
fn white_over_a_colour_is_counted() {
    let white = (
        1,
        Attribute::ColorAdd {
            channel: fixture::ColorChannel::White,
        },
    );
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let mut state = SafetyState::new([1], []);
    let light: Vec<f32> = (0..HZ * 4)
        .map(|k| {
            let mut map = values(&[(1, 1.0)], &[]);
            map.insert(white.clone(), if k % 6 < 3 { 0.6 } else { 0.0 });
            clamp_colours(&mut map, |_| Some(0.4), &rules, &mut state, FRAME);
            map[&(1, Attribute::Dimmer)] * (0.4 + map[&white])
        })
        .collect();
    assert_eq!(busiest(&light), 3, "eight a second asked for");
}

/// Held even by its dimmer, a light whose colour flickers stays even on the
/// wire: what flashes there is the light too, not the dimmer that moves
/// against the colour.
#[test]
fn a_flicker_the_dimmer_evens_out_stays_even_on_the_wire() {
    let red = Attribute::ColorAdd {
        channel: fixture::ColorChannel::Red,
    };
    let ceiling = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    for (rules, most) in [(ceiling, 3), (no_strobes(), 1)] {
        let (mut state, mut wire) = (SafetyState::new([1], []), SafetyState::for_channels(1));
        let light: Vec<f32> = (0..HZ * 4)
            .map(|k| {
                let mut map = values(&[(1, 1.0)], &[]);
                map.insert((1, red.clone()), if k % 6 < 3 { 1.0 } else { 0.5 });
                clamp(&mut map, &rules, &mut state, FRAME);
                let byte = |value: f32| (value * 255.0).round() as u8;
                let mut bytes = [byte(map[&(1, Attribute::Dimmer)]), byte(map[&(1, red.clone())])];
                clamp_light_bytes(&mut bytes, [(0, [vec![1]].as_slice())], &rules, &mut wire, FRAME);
                f32::from(bytes[0]) / 255.0 * f32::from(bytes[1]) / 255.0
            })
            .collect();
        assert_eq!(busiest(&light), most, "eight a second asked for");
    }
}

/// A tower on one dimmer: two of its lamps flash in turn, faster together than
/// either may alone. It's held to the number as one, and the lamp that only
/// stands there isn't dimmed for it.
#[test]
fn a_tower_is_one_light_and_its_steady_lamp_stays() {
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let lamps = [vec![1], vec![2], vec![3]];
    let mut wire = SafetyState::for_channels(1);
    let mut light = Vec::new();
    for k in 0..HZ * 4 {
        // Four times a second each: 0 to 5 the one, 6 to 11 the other.
        let (one, other) = (k % 12 < 3, (6..9).contains(&(k % 12)));
        let lit = |on: bool| if on { 255 } else { 0 };
        let mut bytes = [255, 128, lit(one), lit(other)];
        clamp_light_bytes(&mut bytes, [(0, lamps.as_slice())], &rules, &mut wire, FRAME);
        let given = |lamp: usize| f32::from(bytes[0]) / 255.0 * f32::from(bytes[lamp]) / 255.0;
        assert!((given(1) - 128.0 / 255.0).abs() < 0.01, "the steady one, frame {k}: {}", given(1));
        light.push(given(1).max(given(2)).max(given(3)));
    }
    assert_eq!(busiest(&light), 3, "eight a second asked for");
}

/// Nothing is worked out while nothing is asked for: that time is over all the
/// same, and a light pressed on after it comes up at once.
#[test]
fn a_light_pressed_on_after_a_pause_comes_up_at_once() {
    let rules = no_strobes();
    let mut state = SafetyState::new([1], []).taking_back();
    let mut pressed = |seconds: f64, level: f32| {
        let shows = (seconds * 48_000.0) as u64;
        let since = state.showing(shows, 48_000, FRAME);
        assert!(since <= FRAME, "a head doesn't turn for all of a pause");
        let mut map = values(&[(1, level)], &[]);
        clamp(&mut map, &rules, &mut state, since);
        state.showed(shows);
        map[&(1, Attribute::Dimmer)]
    };
    assert_eq!(pressed(1.0, 1.0), 1.0);
    assert_eq!(pressed(1.2, 0.0), 0.0);
    assert_eq!(pressed(1.4, 1.0), 0.0, "within the second: it waits");
    assert_eq!(pressed(1.5, 0.0), 0.0);
    assert_eq!(pressed(11.5, 1.0), 1.0, "ten seconds later");
}

/// "None here" (0) or one every two seconds: a cue still comes up.
#[test]
fn a_ceiling_below_one_leaves_the_rig_its_light() {
    for hz in [0.0, 0.5] {
        let rules = SafetyRules {
            venue_ceiling_hz: hz,
            ..SafetyRules::default()
        };
        let (out, _) = flash(8, 4, &rules);
        assert_eq!(peak_hz(&out, HZ), 1, "{hz}");
    }
}

/// When a fixture's light came up, seconds: `asked` of each of `steps`' frames
/// (each so long after the one before), through the clamp.
fn flashes_at(rules: &SafetyRules, steps: impl Iterator<Item = f32>, asked: impl Fn(f64) -> f32) -> Vec<f64> {
    let mut state = SafetyState::new([1], []);
    let (mut now, mut was, mut out) = (0.0, 0.0, Vec::new());
    for step in steps {
        now += f64::from(step);
        let mut map = values(&[(1, asked(now))], &[]);
        clamp(&mut map, rules, &mut state, step);
        let light = map[&(1, Attribute::Dimmer)];
        if light - was >= 0.1 {
            out.push(now);
        }
        was = light;
    }
    out
}

/// What the audience's second sees, whatever the wire does to a frame: the
/// first of any four flashes is more than a second and a frame before the
/// last. Frames leave at uneven times, and a flash asked for a little oftener
/// than three times a second is the one that slips through. With strobes off
/// it's the first of any two.
#[test]
fn no_second_of_the_wire_has_a_flash_too_many() {
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let off = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: light_safety::DMX_MAX_FLASH_HZ,
            enabled: false,
        })
        .unwrap();
    let longest = 0.028;
    for asked_hz in [1.0, 1.02, 1.1, 3.0, 8.0] {
        let steps = (0..44 * 8).map(|k| if k % 2 == 0 { 0.018 } else { longest });
        let up = |now: f64| if (now * asked_hz).fract() < 0.5 { 1.0 } else { 0.0 };
        let at = flashes_at(&off, steps, up);
        assert!(at.len() > 3, "{asked_hz} Hz still flashes: {at:?}");
        for two in at.windows(2) {
            assert!(two[1] - two[0] > 1.0 + f64::from(longest), "strobes off, {asked_hz} Hz: {two:?}");
        }
    }
    for asked_hz in [3.0, 3.03, 3.1, 4.0, 7.0, 12.0] {
        let steps = (0..44 * 8).map(|k| if k % 2 == 0 { 0.018 } else { longest });
        let up = |now: f64| if (now * asked_hz).fract() < 0.5 { 1.0 } else { 0.0 };
        let at = flashes_at(&rules, steps, up);
        assert!(at.len() > 14, "{asked_hz} Hz still flashes: {at:?}");
        for four in at.windows(4) {
            assert!(four[3] - four[0] > 1.0 + f64::from(longest), "{asked_hz} Hz: {four:?}");
        }
    }
}

/// A flash is one with the master down too, and over a light that stays lit.
#[test]
fn a_dim_flash_is_a_flash() {
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    for (low, high) in [(0.0, 0.3), (0.0, 0.12), (0.5, 0.7)] {
        let up = |now: f64| if (now * 7.0).fract() < 0.5 { high } else { low };
        let at = flashes_at(&rules, (0..HZ * 4).map(|_| FRAME), up);
        assert!((10..=13).contains(&at.len()), "{low} to {high}, seven a second for 4 s: {at:?}");
    }
    // Less than anybody sees, and a fade however far: as asked.
    let ripple = |now: f64| 0.6 + 0.04 * (now * 40.0).sin() as f32;
    let fades = |now: f64| (now * 2.0).fract().mul_add(0.5, 0.0) as f32;
    let mut state = SafetyState::new([1, 2], []);
    for k in 0..HZ * 4 {
        let now = k as f64 / HZ as f64;
        let mut map = values(&[(1, ripple(now)), (2, fades(now))], &[]);
        let reading = clamp(&mut map, &rules, &mut state, FRAME);
        assert_eq!(reading.strobe_limited, 0, "at {now} s");
    }
}

/// With strobes off a light doesn't strobe by its dimmer either; a hit still
/// lands.
#[test]
fn no_strobes_is_none_by_the_dimmer_either() {
    let off = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: light_safety::DMX_MAX_FLASH_HZ,
            enabled: false,
        })
        .unwrap();
    let up = |now: f64| if (now * 8.0).fract() < 0.5 { 1.0 } else { 0.0 };
    let at = flashes_at(&off, (0..HZ * 4).map(|_| FRAME), up);
    assert!((3..=4).contains(&at.len()), "once a second at most: {at:?}");
    assert!(at.windows(2).all(|two| two[1] - two[0] > 1.0), "{at:?}");
    let hit = |now: f64| if (1.0..1.1).contains(&now) { 1.0 } else { 0.0 };
    let at = flashes_at(&off, (0..HZ * 2).map(|_| FRAME), hit);
    assert!(at.len() == 1 && at[0] < 1.03, "at once: {at:?}");
}

/// A light that comes back while its second has no room comes up as soon as
/// there is some, though nothing asks for anything new.
#[test]
fn a_light_that_waits_comes_up_by_itself() {
    let rules = SafetyRules {
        venue_ceiling_hz: 1.0,
        ..SafetyRules::default()
    };
    let mut state = SafetyState::new([1], []);
    let mut sent = |level: f32| {
        let mut map = values(&[(1, level)], &[]);
        clamp(&mut map, &rules, &mut state, FRAME);
        (map[&(1, Attribute::Dimmer)], state.moving())
    };
    assert_eq!(sent(1.0), (1.0, false));
    assert_eq!(sent(0.0), (0.0, false));
    assert_eq!(sent(1.0), (0.0, true), "it waits, and says the next frame is another");
    let waited = (0..HZ * 2).take_while(|_| sent(1.0) == (0.0, true)).count();
    assert!((HZ - 3..=HZ + 1).contains(&waited), "about a second: {waited}");
    assert_eq!(sent(1.0), (1.0, false));
}

fn house() -> (SafetyRules, SafetyState) {
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetProtected {
            protected: vec![Protected {
                target: Selection::Chans(vec![9]),
                max_level: 0.8,
                min_level: 0.3,
                survives_blackout: true,
            }],
        })
        .unwrap();
    let state = SafetyState::for_rules(&rules, [1, 2, 9], |selection| match selection {
        Selection::Chans(chans) => chans.clone(),
        _ => Vec::new(),
    });
    (rules, state)
}

#[test]
fn a_protected_fixture_is_held_to_its_range() {
    let (rules, mut state) = house();
    let mut map = values(&[(9, 1.0), (1, 1.0)], &[]);
    let reading = clamp(&mut map, &rules, &mut state, FRAME);
    assert_eq!(map[&(9, Attribute::Dimmer)], 0.8);
    assert_eq!(map[&(1, Attribute::Dimmer)], 1.0);
    assert_eq!(reading.clamped, 1);
    let mut map = values(&[(9, 0.0)], &[]);
    clamp(&mut map, &rules, &mut state, FRAME);
    assert_eq!(map[&(9, Attribute::Dimmer)], 0.3);
}

#[test]
fn protected_house_lights_hold_through_panic() {
    let (rules, mut state) = house();
    let rules = rules.apply(&SafetyAction::Panic).unwrap();
    let mut map = values(&[(9, 0.5), (1, 1.0), (2, 0.6)], &[]);
    let reading = clamp(&mut map, &rules, &mut state, FRAME);
    assert_eq!(map[&(9, Attribute::Dimmer)], 0.5);
    assert_eq!(map[&(1, Attribute::Dimmer)], 0.0);
    assert_eq!(map[&(2, Attribute::Dimmer)], 0.0);
    assert!(reading.panic);
}

#[test]
fn panic_beats_everything() {
    let rules = SafetyRules::default().apply(&SafetyAction::Panic).unwrap();
    // A fixture the state doesn't know, a strobe open, a colour up.
    let mut state = SafetyState::new([1], []);
    let mut map = values(&[(1, 1.0), (7, 1.0)], &[(1, 1.0)]);
    map.insert(
        (
            1,
            Attribute::ColorAdd {
                channel: fixture::ColorChannel::Red,
            },
        ),
        1.0,
    );
    let reading = clamp(&mut map, &rules, &mut state, FRAME);
    assert!(map.values().all(|v| *v == 0.0), "{map:?}");
    assert_eq!(
        reading,
        SafetyReading {
            panic: true,
            ..SafetyReading::default()
        }
    );
    // Cleared: the programmer's levels come back.
    let cleared = rules.apply(&SafetyAction::ClearPanic).unwrap();
    let mut map = values(&[(1, 1.0)], &[]);
    clamp(&mut map, &cleared, &mut state, FRAME);
    assert_eq!(map[&(1, Attribute::Dimmer)], 1.0);
}

#[test]
fn a_guard_made_by_hand_and_by_rules_agree() {
    let (_, from_rules) = house();
    let guard = Guard {
        min_level: 0.3,
        max_level: 0.8,
        survives_blackout: true,
    };
    let by_hand = SafetyState::new([1, 2, 9], [(9, guard)]);
    assert_eq!(format!("{from_rules:?}"), format!("{by_hand:?}"));
}

/// A rig rebuilt in the middle of a chase (an edit, a press on the desk)
/// keeps count: the busiest second across the rebuild is still under the
/// ceiling.
#[test]
fn a_rebuilt_state_carries_the_last_seconds_flashes_on() {
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetVenueCeiling {
            hz: light_safety::BROADCAST_MAX_HZ,
        })
        .unwrap();
    let run = |carry: bool| {
        let mut state = SafetyState::new([1, 2], []);
        let mut map = values(&[(2, 0.0)], &[]);
        let mut out = Vec::new();
        for k in 0..HZ * 4 {
            // Rebuilt every ten frames, the rig one fixture bigger.
            if k % 10 == 9 {
                let mut next = SafetyState::new([1, 2, 3], []);
                if carry {
                    next.carry_from(&state, Some);
                }
                state = next;
            }
            map.insert((2, Attribute::Dimmer), if k % 4 < 2 { 1.0 } else { 0.0 });
            clamp(&mut map, &rules, &mut state, FRAME);
            out.push(map[&(2, Attribute::Dimmer)]);
        }
        peak_hz(&out, HZ)
    };
    assert!(run(false) > 3, "forgotten at each rebuild, the ceiling is passed");
    assert_eq!(run(true), 3);
}

/// Carried by where a channel was: dimmer bytes are counted by index, and
/// an edit to the patch moves them.
#[test]
fn a_carried_memory_follows_its_channel_and_keeps_its_own_guard() {
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: 1.0,
            enabled: true,
        })
        .unwrap();
    let mut old = SafetyState::for_channels(1);
    assert_eq!(clamp_dimmer_bytes(&mut [255], &[0], &rules, &mut old, FRAME).strobe_limited, 0);
    clamp_dimmer_bytes(&mut [0], &[0], &rules, &mut old, FRAME);
    let mut next = SafetyState::for_channels(2);
    next.carry_from(&old, |i| i.checked_sub(1));
    let mut bytes = [255, 255];
    let reading = clamp_dimmer_bytes(&mut bytes, &[0, 1], &rules, &mut next, FRAME);
    assert_eq!(
        (bytes, reading.strobe_limited),
        ([255, 0], 1),
        "the second flashed a moment ago, when it was the first"
    );

    let guard = Guard {
        min_level: 0.3,
        max_level: 0.8,
        survives_blackout: true,
    };
    let mut guarded = SafetyState::new([9], [(9, guard)]);
    guarded.carry_from(&SafetyState::new([9], []), Some);
    let mut map = values(&[(9, 1.0)], &[]);
    clamp(&mut map, &rules, &mut guarded, FRAME);
    assert_eq!(map[&(9, Attribute::Dimmer)], 0.8);
}

#[test]
fn panic_gives_a_fixture_with_no_dimmer_one_at_zero() {
    let (rules, mut state) = house();
    let rules = rules.apply(&SafetyAction::Panic).unwrap();
    let mut map = values(&[], &[]);
    clamp(&mut map, &rules, &mut state, FRAME);
    assert_eq!(
        (map.get(&(1, Attribute::Dimmer)), map.get(&(2, Attribute::Dimmer))),
        (Some(&0.0), Some(&0.0))
    );
    assert_eq!(
        map.get(&(9, Attribute::Dimmer)),
        None,
        "one that survives a blackout is left as it is"
    );
}

/// Lit, dark in a panic, lit again: two flashes, though the panic's frame
/// had no dimmer for the fixture.
#[test]
fn a_panic_with_no_dimmer_in_the_frame_is_remembered_as_dark() {
    let lit = SafetyRules::default()
        .apply(&SafetyAction::SetStrobe {
            max_hz: 1.0,
            enabled: true,
        })
        .unwrap();
    let panic = lit.apply(&SafetyAction::Panic).unwrap();
    let mut state = SafetyState::new([1], []);
    assert_eq!(clamp(&mut values(&[(1, 1.0)], &[]), &lit, &mut state, FRAME).strobe_limited, 0);
    clamp(&mut values(&[], &[]), &panic, &mut state, FRAME);
    let mut again = values(&[(1, 1.0)], &[]);
    assert_eq!(clamp(&mut again, &lit, &mut state, FRAME).strobe_limited, 1);
    assert_eq!(again[&(1, Attribute::Dimmer)], 0.0, "one flash a second: this one waits");
}

/// One fixture under a ceiling of 3 Hz, `frames` of its dimmer and its red:
/// the light that comes out.
fn lights(frames: impl Iterator<Item = (f32, f32)>) -> Vec<f32> {
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let mut state = SafetyState::new([1], []);
    let red = (
        1,
        Attribute::ColorAdd {
            channel: fixture::ColorChannel::Red,
        },
    );
    frames
        .map(|(dimmer, colour)| {
            let mut map = values(&[(1, dimmer)], &[]);
            map.insert(red.clone(), colour);
            clamp(&mut map, &rules, &mut state, FRAME);
            map[&(1, Attribute::Dimmer)] * map[&red]
        })
        .collect()
}

#[test]
fn a_colour_that_flickers_to_black_is_a_flash() {
    let out = lights((0..HZ * 4).map(|k| (1.0, if k % 8 < 4 { 1.0 } else { 0.0 })));
    assert_eq!(peak_hz(&out, HZ), 3, "six a second asked for");
}

#[test]
fn a_dimmer_that_never_falls_below_a_quarter_flashes_too() {
    let out = lights((0..HZ * 4).map(|k| (if k % 8 < 4 { 1.0 } else { 0.3 }, 1.0)));
    let rises: Vec<usize> = out.windows(2).map(|w| usize::from(w[1] - w[0] >= 0.5)).collect();
    let most = rises.windows(HZ).map(|w| w.iter().sum::<usize>()).max();
    assert_eq!(most, Some(3), "six a second asked for");
    // A slow swell is no flash.
    let swell = |k: usize| 0.3 + 0.7 * (k % 96) as f32 / 95.0;
    let out = lights((0..HZ * 4).map(|k| (swell(k), 1.0)));
    assert!(out.iter().enumerate().all(|(k, light)| *light == swell(k)));
}

/// A shutter open at 0 that strobes from 1 to 20 Hz over the rest.
fn known() -> Shutter {
    let steps: Vec<(f32, f32)> = (4..=255u8)
        .map(|byte| (f32::from(byte) / 255.0, 1.0 + 19.0 * f32::from(byte - 4) / 251.0))
        .collect();
    Shutter {
        speeds: vec![Speed::known(&steps).unwrap()],
        dims: true,
        ..Shutter::default()
    }
}

/// One nobody says the speed of, open at `open`.
fn unknown(open: f32, dims: bool) -> Shutter {
    Shutter {
        open,
        dims,
        ..Shutter::default()
    }
}

/// `seconds` of fixture 1 with `shutter` under `ceiling`, asked for the
/// dimmer and the strobe `ask` says of each frame: what it was sent.
fn strobed(shutter: Shutter, ceiling: f32, seconds: usize, ask: impl Fn(usize) -> (f32, f32)) -> (Vec<(f32, f32)>, Option<u32>) {
    let rules = SafetyRules {
        venue_ceiling_hz: ceiling,
        ..SafetyRules::default()
    };
    let mut state = SafetyState::new([1], []).with_shutters([(1, shutter)]);
    let mut slowed_to = None;
    let sent = (0..seconds * HZ)
        .map(|k| {
            let (level, strobe) = ask(k);
            let mut map = values(&[(1, level)], &[(1, strobe)]);
            slowed_to = clamp(&mut map, &rules, &mut state, FRAME).slowed_to;
            (map[&(1, Attribute::Dimmer)], map[&(1, Attribute::Strobe)])
        })
        .collect();
    (sent, slowed_to)
}

/// The [`known`] shutter's flashes a second at `value`.
fn known_hz(value: f32) -> f32 {
    if value == 0.0 {
        0.0
    } else {
        1.0 + 19.0 * (value * 255.0 - 4.0) / 251.0
    }
}

/// The most flashes in any second of what the [`known`] shutter was sent:
/// its light coming up, and its own as it's lit.
fn known_peak(sent: &[(f32, f32)]) -> usize {
    let mut turned = 1.0;
    let (mut lit, mut strobes) = (false, false);
    let flashes: Vec<usize> = sent
        .iter()
        .map(|(level, value)| {
            let rise = !lit && *level >= 0.5;
            lit = if lit { *level >= 0.25 } else { rise };
            turned = if !strobes { 1.0 } else { turned + known_hz(*value) * FRAME };
            strobes = *value != 0.0;
            let flash = strobes && turned >= 0.9999;
            if flash {
                turned -= 1.0;
            }
            usize::from(rise) + usize::from(flash && lit)
        })
        .collect();
    flashes.windows(HZ).map(|w| w.iter().sum()).max().unwrap()
}

#[test]
fn a_shutter_strobe_of_a_known_speed_is_slowed_to_the_ceiling() {
    let (sent, slowed_to) = strobed(known(), 3.0, 4, |_| (1.0, 0.9));
    assert_eq!(slowed_to, Some(3));
    assert!(sent.iter().all(|(level, _)| *level == 1.0), "the dimmer is left alone");
    let hz = known_hz(sent[HZ * 3].1);
    assert!((2.9..=3.0).contains(&hz), "the fastest it goes under it: {hz}");
    assert!(known_peak(&sent) <= 3);

    let slow = 30.0 / 255.0;
    let (sent, slowed_to) = strobed(known(), 8.0, 2, |_| (1.0, slow));
    assert!(sent.iter().all(|sent| *sent == (1.0, slow)), "slower than the ceiling: as asked");
    assert_eq!(slowed_to, None);
}

#[test]
fn a_shutter_strobe_of_an_unknown_speed_is_made_with_the_dimmer_at_the_ceiling() {
    let (sent, slowed_to) = strobed(unknown(0.1, true), 3.0, 4, |_| (0.8, 0.9));
    assert_eq!(slowed_to, Some(3));
    assert!(sent.iter().all(|(_, shutter)| *shutter == 0.1), "open");
    let light: Vec<f32> = sent.iter().map(|(level, _)| *level).collect();
    assert_eq!(peak_hz(&light, HZ), 3);
    assert_eq!(light[0], 0.8, "lit at once");
    assert!(light.iter().all(|level| *level == 0.8 || *level == 0.0));
    let lit = light.iter().filter(|level| **level > 0.0).count();
    assert!((HZ * 4 * 4 / 10..HZ * 4 * 6 / 10).contains(&lit), "half the time: {lit}");

    // Asked for less than the ceiling: as slow as that.
    let (sent, slowed_to) = strobed(unknown(0.0, true), 8.0, 4, |_| (1.0, 0.5 / 24.0));
    let light: Vec<f32> = sent.iter().map(|(level, _)| *level).collect();
    assert_eq!((peak_hz(&light, HZ), slowed_to), (2, None));
}

#[test]
fn a_shutter_strobe_with_no_dimmer_is_held_open_under_a_ceiling() {
    let (sent, slowed_to) = strobed(unknown(0.1, false), 8.0, 2, |_| (1.0, 0.7));
    assert!(sent.iter().all(|sent| *sent == (1.0, 0.1)));
    assert_eq!(slowed_to, Some(0));
}

#[test]
fn with_no_ceiling_a_shutter_strobe_is_as_asked() {
    for shutter in [known(), unknown(0.1, true), unknown(0.0, false)] {
        let (sent, slowed_to) = strobed(shutter, light_safety::DMX_MAX_FLASH_HZ, 2, |_| (1.0, 0.7));
        assert!(sent.iter().all(|sent| *sent == (1.0, 0.7)));
        assert_eq!(slowed_to, None);
    }
}

/// A light flashing by its dimmer and its shutter at once, and two lights
/// strobed at two speeds: together no more than the ceiling.
#[test]
fn two_strobes_at_once_keep_to_the_ceiling_together() {
    // The dimmer five times a second, over the shutter's strobe.
    let effect = |k: usize| if k % 9 < 4 { 1.0 } else { 0.0 };
    let (sent, _) = strobed(known(), 4.0, 6, |k| (effect(k), 0.9));
    assert!(known_peak(&sent) <= 4, "{}", known_peak(&sent));
    let (sent, _) = strobed(unknown(0.0, true), 4.0, 6, |k| (effect(k), 0.9));
    let light: Vec<f32> = sent.iter().map(|(level, _)| *level).collect();
    assert!((2..=4).contains(&peak_hz(&light, HZ)));
    // The effect begun over a strobe already going.
    let (sent, _) = strobed(known(), 4.0, 6, |k| (if k < HZ * 3 { 1.0 } else { effect(k) }, 0.9));
    assert!(known_peak(&sent) <= 4, "{}", known_peak(&sent));
    assert!(sent[HZ * 4..].iter().any(|(level, _)| *level == 1.0), "and is seen");

    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let mut state = SafetyState::new([1, 2], []).with_shutters([(1, unknown(0.0, true)), (2, unknown(0.0, true))]);
    let (mut room, mut slow) = (Vec::new(), Vec::new());
    for _ in 0..HZ * 4 {
        let mut map = values(&[(1, 1.0), (2, 1.0)], &[(1, 0.9), (2, 1.0 / 24.0)]);
        clamp(&mut map, &rules, &mut state, FRAME);
        slow.push(map[&(2, Attribute::Dimmer)]);
        room.push(map[&(1, Attribute::Dimmer)].max(slow[slow.len() - 1]));
    }
    assert_eq!(peak_hz(&room, HZ), 3, "on one beat");
    assert!(peak_hz(&slow, HZ) <= 2);
}

/// Every desk move drops the frames worked out ahead and works them out
/// again: the clock doesn't run on, and a flash isn't counted twice.
#[test]
fn frames_taken_back_are_not_counted() {
    let rules = SafetyRules {
        venue_ceiling_hz: 3.0,
        ..SafetyRules::default()
    };
    let frame = |state: &mut SafetyState, k: u64| {
        let shows = k * 1_000;
        let seconds = state.showing(shows, 48_000, FRAME);
        let mut map = values(&[(1, if k % 24 < 12 { 1.0 } else { 0.0 })], &[]);
        clamp(&mut map, &rules, state, seconds);
        state.showed(shows);
        map[&(1, Attribute::Dimmer)]
    };
    let mut state = SafetyState::new([1], []).taking_back();
    for k in 0..HZ as u64 * 4 {
        // Three frames ahead, all but the first dropped, each time.
        let shown = frame(&mut state, k);
        assert_eq!(shown, if k % 24 < 12 { 1.0 } else { 0.0 }, "two flashes a second pass");
        frame(&mut state, k + 1);
        frame(&mut state, k + 2);
        let now = state.now;
        assert!((now - (k + 3) as f64 / 48.0).abs() < 0.01, "{now} s after frame {k}");
    }
}
