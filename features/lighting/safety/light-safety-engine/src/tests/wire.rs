//! The ceiling on the bytes that go out.

use super::peak_hz;
use crate::strobe::{Shutter, Speed};
use crate::wire::{Lamp, Level, Strobe, Wire};

const HZ: usize = 40;
const FRAME: f32 = 1.0 / 40.0;

fn level(channel: u16) -> Level {
    Level {
        channel,
        dark: 0,
        full: 255,
    }
}

/// A head: a dimmer at 0, red at 1, a shutter at 2 that's open at 255, closed
/// at 0 and strobes from 1 to 20 Hz over 10 to 200.
fn head() -> Lamp {
    let steps: Vec<(f32, f32)> = (10..=200u8)
        .map(|byte| (f32::from(byte) / 255.0, 1.0 + 19.0 * f32::from(byte - 10) / 190.0))
        .collect();
    Lamp {
        universe: 1,
        dimmers: vec![level(0)],
        emitters: vec![level(1)],
        strobe: Some(Strobe {
            channels: vec![2],
            closed: 0,
            shutter: Shutter {
                open: 1.0,
                speeds: vec![Speed::known(&steps).unwrap()],
                dims: true,
            },
        }),
        least: 0.0,
        rests: Vec::new(),
    }
}

/// `frames` sent through a wire with `lamp` under 3 Hz: what goes out.
fn sent(lamp: Lamp, frames: impl Iterator<Item = [u8; 3]>) -> Vec<[u8; 3]> {
    let mut wire = Wire::default();
    wire.set(&[lamp], 3.0);
    frames
        .map(|frame| {
            let mut levels = [[0; 512]];
            levels[0][..3].copy_from_slice(&frame);
            wire.clamp(&[1], &mut levels, &[], FRAME);
            levels[0][..3].try_into().unwrap()
        })
        .collect()
}

fn light(sent: &[[u8; 3]]) -> Vec<f32> {
    let share = |byte: u8| f32::from(byte) / 255.0;
    sent.iter()
        .map(|[dimmer, red, shutter]| if *shutter == 0 { 0.0 } else { share(*dimmer) * share(*red) })
        .collect()
}

#[test]
fn a_dimmer_a_colour_or_a_shutter_flashed_on_the_wire_is_held_to_the_ceiling() {
    for flashed in 0..3 {
        let out = sent(
            head(),
            (0..HZ * 4).map(|k| {
                let mut frame = [255; 3];
                frame[flashed] = if k % 4 < 2 { 255 } else { 0 };
                frame
            }),
        );
        assert_eq!(peak_hz(&light(&out), HZ), 3, "channel {flashed}, ten a second asked for");
    }
}

#[test]
fn a_strobe_faster_than_the_ceiling_is_slowed_and_one_nobody_knows_is_opened() {
    let out = sent(head(), (0..HZ * 2).map(|_| [255, 255, 150]));
    assert!(out.iter().all(|[_, _, shutter]| *shutter == 255 || *shutter <= 30), "{out:?}");
    let mut unknown = head();
    unknown.strobe.as_mut().unwrap().shutter.speeds = vec![Speed::guessed(10.0 / 255.0, 200.0 / 255.0, false)];
    let out = sent(unknown, (0..HZ * 2).map(|_| [255, 255, 150]));
    assert!(out.iter().all(|[_, _, shutter]| *shutter == 255), "{out:?}");
    assert!(peak_hz(&light(&out), HZ) <= 3);
}

/// What the show's own clamp lets through is as it was, and so is a fixture
/// whose dimmer runs the other way.
#[test]
fn a_show_under_the_ceiling_goes_out_as_it_is() {
    let frames = |k: usize| {
        let lit = k % 20 < 10;
        [if lit { 230 } else { 0 }, 201, if k < HZ { 255 } else { 20 }]
    };
    let out = sent(head(), (0..HZ).map(frames));
    assert_eq!(out, (0..HZ).map(frames).collect::<Vec<_>>());
    let mut backwards = head();
    (backwards.dimmers[0].dark, backwards.dimmers[0].full) = (255, 0);
    let out = sent(backwards, (0..HZ * 3).map(|k| [if k % 4 < 2 { 0 } else { 255 }, 255, 255]));
    let light: Vec<f32> = out.iter().map(|[dimmer, ..]| 1.0 - f32::from(*dimmer) / 255.0).collect();
    assert_eq!(peak_hz(&light, HZ), 3);
}

/// Sections of one bar lit in turn are one light, and one with neither a
/// dimmer nor emitters is closed by its shutter.
#[test]
fn a_bars_sections_flash_as_one_and_a_shutter_alone_is_a_light() {
    let mut bar = head();
    (bar.dimmers, bar.emitters, bar.strobe) = (Vec::new(), (0..3).map(level).collect(), None);
    let out = sent(
        bar,
        (0..HZ * 3).map(|k| {
            let mut frame = [0; 3];
            if k % 4 < 2 {
                frame[k / 4 % 3] = 255;
            }
            frame
        }),
    );
    let light: Vec<f32> = out.iter().map(|frame| f32::from(*frame.iter().max().unwrap()) / 255.0).collect();
    assert_eq!(peak_hz(&light, HZ), 3);

    let mut shutter = head();
    (shutter.dimmers, shutter.emitters) = (Vec::new(), Vec::new());
    let out = sent(shutter, (0..HZ * 3).map(|k| [0, 0, if k % 4 < 2 { 255 } else { 0 }]));
    let light: Vec<f32> = out.iter().map(|[.., shutter]| f32::from(u8::from(*shutter != 0))).collect();
    assert_eq!(peak_hz(&light, HZ), 3);
}

#[test]
fn a_rig_changed_goes_on_from_the_last_second_and_one_under_test_is_left() {
    let mut wire = Wire::default();
    let mut lit = Vec::new();
    for k in 0..HZ * 4 {
        let mut other = head();
        other.universe = 2;
        // Another fixture comes and goes, every frame.
        let lamps = if k % 2 == 0 { vec![head()] } else { vec![other, head()] };
        wire.set(&lamps, 3.0);
        let mut levels = [[0; 512]];
        levels[0][..3].copy_from_slice(&[if k % 4 < 2 { 255 } else { 0 }, 255, 255]);
        wire.clamp(&[1], &mut levels, &[], FRAME);
        lit.push(f32::from(levels[0][0]) / 255.0);
        let mut tested = [[0; 512]];
        tested[0][..3].copy_from_slice(&[255, 255, 150]);
        wire.clone().clamp(&[1], &mut tested, &[(1, 0)], FRAME);
        assert_eq!(tested[0][..3], [255, 255, 150]);
    }
    assert_eq!(peak_hz(&lit, HZ), 3);
}

/// A fixture with nothing but a shutter, strobing at a speed of its own, held:
/// it's shut and stays shut, not opened in place of the speed it asked for.
#[test]
fn a_lamp_with_only_a_shutter_is_held_shut() {
    let lamp = Lamp {
        dimmers: Vec::new(),
        emitters: Vec::new(),
        ..head()
    };
    let out = sent(lamp, (0..80).map(|n| [0, 0, if n % 4 < 2 { 0 } else { 100 }]));
    let mut opened = 0;
    for second in out.windows(40) {
        opened = opened.max(second.windows(2).filter(|pair| pair[0][2] == 0 && pair[1][2] != 0).count());
    }
    assert!(opened <= 3, "opened {opened} times in a second: {out:?}");
}

/// No flash allowed at all: the house lights, which may never go under 0.6,
/// come on; anything else creeps up.
#[test]
fn with_no_flash_allowed_the_house_lights_still_come_on() {
    for (least, levels_to) in [(0.6, 153..=153), (0.0, 10..=90)] {
        let mut wire = Wire::default();
        wire.set(&[Lamp { least, ..head() }], 0.0);
        let mut levels = [[0; 512]];
        for _ in 0..80 {
            levels[0][..3].copy_from_slice(&[153, 255, 255]);
            wire.clamp(&[1], &mut levels, &[], FRAME);
        }
        assert!(levels_to.contains(&levels[0][0]), "{}", levels[0][0]);
    }
}

/// A bar lamp by lamp, one lit steadily: the one beside it is counted.
#[test]
fn a_steady_lamp_doesnt_hide_the_one_beside_it() {
    let one = |channel: u16| Lamp {
        dimmers: Vec::new(),
        emitters: vec![level(channel)],
        strobe: None,
        ..head()
    };
    let bar = Lamp {
        emitters: vec![level(0), level(1)],
        ..one(0)
    };
    let mut wire = Wire::default();
    wire.set(&[one(0), one(1), bar], 3.0);
    let (mut lit, mut flashes) = (false, 0);
    for n in 0..40 {
        let mut levels = [[0; 512]];
        levels[0][0] = 255;
        levels[0][1] = if n % 4 < 2 { 0 } else { 255 };
        wire.clamp(&[1], &mut levels, &[], FRAME);
        assert_eq!(levels[0][0], 255, "the steady one is left alone");
        flashes += usize::from(levels[0][1] >= 128 && !lit);
        lit = levels[0][1] >= 128;
    }
    assert!(flashes <= 3, "{flashes}");
}

/// The most often any one light, `of` a frame, comes up by a tenth in a
/// second: not the limiter's own count.
fn pulses(out: &[[u8; 3]], of: impl Fn(&[u8; 3]) -> f32) -> usize {
    let (mut turned, mut up) = (0.0f32, false);
    let came_up: Vec<usize> = out
        .iter()
        .map(|frame| {
            let light = of(frame);
            let turns = if up { turned - light >= 0.102 } else { light - turned >= 0.102 };
            turned = if turns || (up && light > turned) || (!up && light < turned) {
                light
            } else {
                turned
            };
            up ^= turns;
            usize::from(turns && up)
        })
        .collect();
    came_up.windows(HZ).map(|second| second.iter().sum()).max().unwrap()
}

/// A strobe that never gets to half, or never goes under a quarter, is one.
#[test]
fn a_dim_strobe_is_held_to_the_ceiling_too() {
    for (low, high) in [(0, 127), (64, 191), (102, 153), (0, 60)] {
        let out = sent(head(), (0..HZ * 4).map(|k| [if k % 2 == 0 { high } else { low }, 255, 255]));
        let most = pulses(&out, |frame| f32::from(frame[0]) / 255.0);
        assert!((1..=3).contains(&most), "{low} to {high}: {most}");
    }
    // In three steps, none of them a half.
    let out = sent(head(), (0..HZ * 4).map(|k| [[0, 115, 255][k % 3], 255, 255]));
    assert!(pulses(&out, |frame| f32::from(frame[0]) / 255.0) <= 3);
}

/// A par of red, green and white with no dimmer.
fn par() -> Lamp {
    Lamp {
        dimmers: Vec::new(),
        emitters: (0..3).map(level).collect(),
        strobe: None,
        ..head()
    }
}

/// Colours swapped, and white over a steady colour, flash though the
/// brightest channel never moves.
#[test]
fn colours_swapped_are_held_to_the_ceiling() {
    for swap in [[[255, 0, 0], [0, 255, 0]], [[0, 255, 0], [0, 255, 255]]] {
        let out = sent(par(), (0..HZ * 4).map(|k| swap[k / 2 % 2]));
        for channel in 0..3 {
            assert!(pulses(&out, |frame| f32::from(frame[channel]) / 255.0) <= 3, "{swap:?}, {channel}");
        }
        assert!(out.iter().all(|frame| *frame != [0; 3]), "held in a colour, not dark");
    }
}

/// Red gone over to green a while ago: red coming up again, green steady, is
/// a light of its own, from its first flash.
#[test]
fn a_colour_that_went_a_while_ago_flashes_no_more_often() {
    let frame = |k: usize| match k {
        0..10 => [255, 0, 0],
        10..60 => [0, 255, 0],
        _ if k % 2 == 0 => [255, 255, 0],
        _ => [0, 255, 0],
    };
    let out = sent(par(), (0..HZ * 4).map(frame));
    let most = pulses(&out, |frame| f32::from(frame[0]) / 255.0);
    assert!((1..=3).contains(&most), "{most}");
}

/// House lights kept lit, panic on and off with no flash allowed: on once a
/// second at the most.
#[test]
fn with_no_flash_allowed_house_lights_dont_flash_either() {
    let mut wire = Wire::default();
    wire.set(&[Lamp { least: 0.6, ..head() }], 0.0);
    let out: Vec<[u8; 3]> = (0..HZ * 4)
        .map(|k| {
            let mut levels = [[0; 512]];
            levels[0][..3].copy_from_slice(&[if k / 4 % 2 == 0 { 153 } else { 0 }, 255, 255]);
            wire.clamp(&[1], &mut levels, &[], FRAME);
            levels[0][..3].try_into().unwrap()
        })
        .collect();
    assert_eq!(out[0][0], 153, "on at once");
    assert!(pulses(&out, |frame| f32::from(frame[0]) / 255.0) <= 2);
}

/// A slow swell, a shimmer under a tenth and a change of colour now and then
/// go out as they are.
#[test]
fn light_that_doesnt_flash_is_left_alone() {
    let swell = |k: usize| [u8::try_from(k + 60 + (k % 2) * 10).unwrap(), 255, 255];
    let out = sent(head(), (0..160).map(swell));
    assert_eq!(out, (0..160).map(swell).collect::<Vec<_>>());
    let colours = |k: usize| if k / 20 % 2 == 0 { [255, 0, 0] } else { [0, 255, 40] };
    let out = sent(par(), (0..HZ * 4).map(colours));
    assert_eq!(out, (0..HZ * 4).map(colours).collect::<Vec<_>>());
}

/// With no flash allowed at all, a light faded up still comes up, slowly.
#[test]
fn with_no_flash_allowed_a_fade_comes_up_slowly() {
    let mut wire = Wire::default();
    wire.set(&[head()], 0.0);
    let mut went: Vec<u8> = Vec::new();
    for k in 0..HZ * 4 {
        let mut levels = [[0; 512]];
        levels[0][..3].copy_from_slice(&[u8::try_from(k.min(120)).unwrap(), 255, 255]);
        wire.clamp(&[1], &mut levels, &[], FRAME);
        went.push(levels[0][0]);
    }
    assert!(went.windows(2).all(|two| two[1].abs_diff(two[0]) <= 26), "{went:?}");
    assert!(*went.last().unwrap() > 90, "{went:?}");
}

/// A mode or an address changed on every frame starts no second afresh.
#[test]
fn a_fixture_repatched_goes_on_from_the_last_second() {
    let mut wire = Wire::default();
    let mut lit = Vec::new();
    for k in 0..HZ * 3 {
        let mut other = head();
        other.emitters.push(level(3));
        wire.set(&[if k % 2 == 0 { head() } else { other }], 3.0);
        let mut levels = [[0; 512]];
        levels[0][..3].copy_from_slice(&[if k % 4 < 2 { 255 } else { 0 }, 255, 255]);
        wire.clamp(&[1], &mut levels, &[], FRAME);
        lit.push(f32::from(levels[0][0]) / 255.0);
    }
    assert!(peak_hz(&lit, HZ) <= 3);
}

/// A macro may strobe by itself: under a ceiling it rests, without one it's
/// what was asked for.
#[test]
fn a_macro_rests_under_a_ceiling() {
    for (ceiling, goes) in [(3.0, 7), (light_safety::DMX_MAX_FLASH_HZ, 200)] {
        let mut wire = Wire::default();
        wire.set(
            &[Lamp {
                rests: vec![(5, 7)],
                ..head()
            }],
            ceiling,
        );
        let mut levels = [[0; 512]];
        levels[0][5] = 200;
        wire.clamp(&[1], &mut levels, &[], FRAME);
        assert_eq!(levels[0][5], goes);
    }
}

/// Red, green and blue faded up to a colour together are one flash, and a
/// dimmer swelling twice a second two: neither's stopped half way.
#[test]
fn a_fade_to_a_colour_is_one_flash() {
    let share = |k: usize, full: usize| u8::try_from(k.min(40) * full / 40).unwrap();
    let fade = |k: usize| [share(k, 255), share(k, 128), share(k, 64)];
    assert_eq!(sent(par(), (0..HZ * 2).map(fade)), (0..HZ * 2).map(fade).collect::<Vec<_>>());
    let swell = |k: usize| [u8::try_from((k % 20).abs_diff(10) * 25).unwrap(), 255, 255];
    assert_eq!(sent(head(), (0..HZ * 4).map(swell)), (0..HZ * 4).map(swell).collect::<Vec<_>>());
}

/// At the ceiling DMX itself has, nothing is held.
#[test]
fn with_no_ceiling_colours_swap_every_frame() {
    let mut wire = Wire::default();
    wire.set(&[par()], light_safety::DMX_MAX_FLASH_HZ);
    for k in 0..HZ * 3 {
        let mut levels = [[0; 512]];
        levels[0][k % 2] = 255;
        let asked = levels;
        wire.clamp(&[1], &mut levels, &[], FRAME);
        assert_eq!(levels, asked, "frame {k}");
    }
}

/// A light under half, flashed by its shutter.
#[test]
fn a_shutter_flashing_a_dim_light_is_held_to_the_ceiling() {
    let out = sent(head(), (0..HZ * 4).map(|k| [102, 255, if k % 2 == 0 { 255 } else { 0 }]));
    assert!(pulses(&out, |frame| if frame[2] == 0 { 0.0 } else { f32::from(frame[0]) / 255.0 }) <= 3);
}

/// Two lamps under one dimmer, one flashed by its colour: it's held, and the
/// other goes on.
#[test]
fn a_lamp_held_leaves_the_one_under_the_same_dimmer() {
    let one = |channels: &[u16]| Lamp {
        emitters: channels.iter().copied().map(level).collect(),
        strobe: None,
        ..head()
    };
    let mut wire = Wire::default();
    wire.set(&[one(&[1]), one(&[2]), one(&[1, 2])], 3.0);
    let out: Vec<[u8; 3]> = (0..HZ * 3)
        .map(|k| {
            let mut levels = [[0; 512]];
            levels[0][..3].copy_from_slice(&[255, 255, if k % 4 < 2 { 0 } else { 255 }]);
            wire.clamp(&[1], &mut levels, &[], FRAME);
            levels[0][..3].try_into().unwrap()
        })
        .collect();
    assert!(out.iter().all(|frame| frame[..2] == [255, 255]), "{out:?}");
    assert!((1..=3).contains(&pulses(&out, |frame| f32::from(frame[2]) / 255.0)));
}

/// A lit fixture given another mode, its second's flashes spent, stays lit.
#[test]
fn a_mode_changed_leaves_a_steady_light_lit() {
    let mut wire = Wire::default();
    for k in 0..HZ {
        let mut lamp = head();
        if k > 24 {
            lamp.strobe = None;
        }
        wire.set(&[lamp], 3.0);
        let mut levels = [[0; 512]];
        levels[0][..3].copy_from_slice(&[if k > 16 || k % 8 < 4 { 255 } else { 0 }, 255, 255]);
        wire.clamp(&[1], &mut levels, &[], FRAME);
        assert!(k < 25 || levels[0][0] == 255, "frame {k}");
    }
}

/// Red dipped by a tenth and only then dark, or up in two steps, blue in
/// between: as many flashes as any other colours swapped.
#[test]
fn colours_swapped_in_steps_are_held_to_the_ceiling() {
    let steps: [&[([u8; 3], usize)]; 2] = [
        &[
            ([229, 0, 0], 1),
            ([229, 255, 0], 1),
            ([0, 255, 0], 2),
            ([255, 255, 0], 8),
            ([255, 0, 0], 3),
        ],
        &[([125, 30, 0], 4), ([30, 30, 0], 2), ([30, 125, 0], 4), ([0, 0, 0], 4)],
    ];
    for steps in steps {
        let cycle: Vec<[u8; 3]> = steps
            .iter()
            .flat_map(|(frame, times)| std::iter::repeat_n(*frame, *times))
            .collect();
        let out = sent(par(), cycle.iter().copied().cycle().take(HZ * 4));
        // Down by a tenth in any colour, then up by one in any: a flash.
        let (mut high, mut low): ([f32; 3], Option<[f32; 3]>) = ([0.0; 3], Some([0.0; 3]));
        let flashes: Vec<usize> = out
            .iter()
            .map(|frame| {
                let light = frame.map(|byte| f32::from(byte) / 255.0);
                if let Some(least) = &mut low {
                    *least = std::array::from_fn(|i| least[i].min(light[i]));
                    if (0..3).any(|i| light[i] - least[i] >= 0.102) {
                        (high, low) = (light, None);
                        return 1;
                    }
                } else {
                    high = std::array::from_fn(|i| high[i].max(light[i]));
                    if (0..3).any(|i| high[i] - light[i] >= 0.102) {
                        low = Some(light);
                    }
                }
                0
            })
            .collect();
        let most = flashes.windows(HZ).map(|second| second.iter().sum::<usize>()).max().unwrap();
        assert!((1..=3).contains(&most), "{most} in {steps:?}");
    }
}

/// A fixture out of the rig and back in it, again and again, lit each time.
#[test]
fn a_fixture_back_in_the_rig_goes_on_from_the_last_second() {
    let mut wire = Wire::default();
    let mut lit = Vec::new();
    for k in 0..HZ * 3 {
        let there = k / 4 % 2 == 0;
        let other = Lamp { universe: 2, ..head() };
        wire.set(&if there { vec![other, head()] } else { vec![other] }, 3.0);
        let mut levels = [[0; 512]];
        levels[0][..3].copy_from_slice(&[if there { 255 } else { 0 }, 255, 255]);
        wire.clamp(&[1], &mut levels, &[], FRAME);
        lit.push(f32::from(levels[0][0]) / 255.0);
    }
    assert!(peak_hz(&lit, HZ) <= 3);
}

/// A slow change from one colour to another is one flash, whichever of its
/// lights begins first, and goes out as it is.
#[test]
fn a_crossfade_is_left_alone() {
    for (from, to) in [
        ([0u8, 255, 200], [255u8, 0, 0]),
        ([255, 128, 64], [40, 0, 255]),
        ([200, 20, 120], [0, 255, 200]),
    ] {
        for frames in [1, 4, 10, 40] {
            let frame = |k: usize| -> [u8; 3] {
                let t = (k.saturating_sub(45).min(frames)) as f32 / frames as f32;
                std::array::from_fn(|i| (f32::from(to[i]) - f32::from(from[i])).mul_add(t, f32::from(from[i])).round() as u8)
            };
            let asked: Vec<_> = (0..120).map(frame).collect();
            assert_eq!(sent(par(), (0..120).map(frame)), asked, "{from:?} to {to:?} in {frames}");
        }
    }
}
