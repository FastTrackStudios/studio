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
/// come on; nothing else does.
#[test]
fn with_no_flash_allowed_the_house_lights_still_come_on() {
    for (least, level) in [(0.6, 153), (0.0, 0)] {
        let mut wire = Wire::default();
        wire.set(&[Lamp { least, ..head() }], 0.0);
        let mut levels = [[0; 512]];
        for _ in 0..80 {
            levels[0][..3].copy_from_slice(&[153, 255, 255]);
            wire.clamp(&[1], &mut levels, &[], FRAME);
        }
        assert_eq!(levels[0][0], level);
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
