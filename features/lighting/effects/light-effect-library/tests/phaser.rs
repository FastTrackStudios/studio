//! grandMA3 phaser and MAtricks features of the runtime.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "integration test — see docs/ops/clippy.md"
)]

use std::collections::BTreeMap;

use fixture::Attribute;
use light_effect_library::matricks::{FromTo, GridFrom};
use light_effect_library::{Fixture, Frame, FrameValue, Library, Loaded, Matricks};

fn line(n: usize) -> Vec<Fixture<'static>> {
    (0..n)
        .map(|i| Fixture {
            chan: u32::try_from(i).unwrap() + 1,
            index: i,
            count: n,
            place: [f32::from(u16::try_from(i).unwrap()), 0.0, 0.0],
            groups: &[],
            can: &[],
        })
        .collect()
}

fn run(phaser: &str, beats: f32, fixtures: &[Fixture<'_>], matricks: Option<&Matricks>) -> Vec<FrameValue> {
    let mut library = Library::default();
    let text = format!("return {{ family = 'intensity', about = 'a test', phaser = {phaser} }}");
    assert_eq!(library.load("p", &text), Loaded::Ok, "{text}");
    let frame = Frame {
        beats,
        tempo: 120.0,
        secs: beats / 2.0,
        ..Frame::default()
    };
    let mut out = Vec::new();
    library.frame("p", &frame, fixtures, matricks, &BTreeMap::new(), &mut out).unwrap();
    out
}

fn value(out: &[FrameValue], chan: u32, attr: &Attribute) -> f32 {
    out.iter()
        .find(|v| v.chan == chan && &v.attr == attr)
        .map(|v| v.value)
        .unwrap_or(f32::NAN)
}

const TWO_STEP: &str = "{ speed = { beats = 4 }, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";

#[test]
fn steps_transition_between_keyframes() {
    let one = line(1);
    // Step 2 (Dimmer 0) begins at half a cycle and fades from 1 over it.
    assert_eq!(
        value(&run(TWO_STEP, 0.0, &one, None), 1, &Attribute::Dimmer),
        0.0,
        "step 1 fully arrived from 0"
    );
    assert!((value(&run(TWO_STEP, 1.0, &one, None), 1, &Attribute::Dimmer) - 0.5).abs() < 1e-5);
    assert!((value(&run(TWO_STEP, 3.0, &one, None), 1, &Attribute::Dimmer) - 0.5).abs() < 1e-5);
}

#[test]
fn a_snap_transition_jumps() {
    let one = line(1);
    let snap = "{ speed = { beats = 4 }, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    assert_eq!(value(&run(snap, 1.0, &one, None), 1, &Attribute::Dimmer), 1.0);
    assert_eq!(value(&run(snap, 3.0, &one, None), 1, &Attribute::Dimmer), 0.0);
}

#[test]
fn each_attribute_keys_off_its_own_steps_absolute_or_relative() {
    let one = line(1);
    let p = "{ speed = { beats = 3 }, transition = 0, steps = { { Pan = { rel = 30 }, Dimmer = 1 }, { Dimmer = 0 }, { Dimmer = 0.5 } } }";
    let out = run(p, 2.5, &one, None);
    // Pan is named only in step 1: it holds through step 3, relative.
    let pan = out.iter().find(|v| v.attr == Attribute::Pan).unwrap();
    assert_eq!((pan.value, pan.relative), (30.0, true));
    let dimmer = out.iter().find(|v| v.attr == Attribute::Dimmer).unwrap();
    assert_eq!((dimmer.value, dimmer.relative), (0.5, false));
}

#[test]
fn width_plays_the_steps_in_part_of_the_cycle() {
    let one = line(1);
    let p = "{ speed = { beats = 4 }, width = 0.5, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    assert_eq!(
        value(&run(p, 1.5, &one, None), 1, &Attribute::Dimmer),
        0.0,
        "the second half of the width"
    );
    assert_eq!(
        value(&run(p, 3.0, &one, None), 1, &Attribute::Dimmer),
        1.0,
        "past the width it rests on step 1"
    );
}

#[test]
fn accel_and_decel_shape_a_move() {
    let one = line(1);
    let linear = value(&run(TWO_STEP, 3.0, &one, None), 1, &Attribute::Dimmer);
    let accel = "{ speed = { beats = 4 }, accel = 1, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    let decel = "{ speed = { beats = 4 }, decel = 1, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    assert!(
        value(&run(accel, 3.0, &one, None), 1, &Attribute::Dimmer) > linear,
        "an accel leaves slowly"
    );
    assert!(
        value(&run(decel, 3.0, &one, None), 1, &Attribute::Dimmer) < linear,
        "a decel arrives slowly"
    );
}

#[test]
fn speed_in_beats_or_bpm() {
    let one = line(1);
    let bpm = "{ speed = { bpm = 15 }, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    // 15 cycles a minute is 4 s a cycle; beats 2 here is 1 s: a quarter.
    let at_quarter = value(&run(bpm, 2.0, &one, None), 1, &Attribute::Dimmer);
    assert!((at_quarter - 0.5).abs() < 1e-5, "{at_quarter}");
    let beats = value(&run(TWO_STEP, 1.0, &one, None), 1, &Attribute::Dimmer);
    assert!((beats - 0.5).abs() < 1e-5);
}

#[test]
fn direction_backward_and_bounce() {
    let one = line(1);
    let back = "{ speed = { beats = 4 }, direction = 'backward', transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    assert_eq!(
        value(&run(back, 1.0, &one, None), 1, &Attribute::Dimmer),
        0.0,
        "a quarter in, backwards, is in step 2"
    );
    let bounce = "{ speed = { beats = 4 }, direction = 'bounce', transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } }";
    assert_eq!(
        value(&run(bounce, 1.0, &one, None), 1, &Attribute::Dimmer),
        0.0,
        "out: half way at a quarter"
    );
    assert_eq!(value(&run(bounce, 3.5, &one, None), 1, &Attribute::Dimmer), 1.0, "and back");
}

#[test]
fn phase_spreads_across_the_selection() {
    let four = line(4);
    let p = "{ speed = { beats = 4 }, phase = { from = 0, to = 270 }, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0.75 }, { Dimmer = 0.5 }, { Dimmer = 0.25 } } }";
    let out = run(p, 0.0, &four, None);
    let levels: Vec<f32> = (1..=4).map(|c| value(&out, c, &Attribute::Dimmer)).collect();
    assert_eq!(levels, vec![1.0, 0.25, 0.5, 0.75], "each a quarter cycle behind");
}

#[test]
fn matricks_block_group_wings_interleave_shuffle() {
    let eight = line(8);
    let units = |m: Matricks| m.distribute(&eight, None).iter().map(|c| c.unit).collect::<Vec<_>>();
    assert_eq!(
        units(Matricks {
            block: 2,
            ..Matricks::default()
        }),
        vec![0, 0, 1, 1, 2, 2, 3, 3]
    );
    assert_eq!(
        units(Matricks {
            group: 3,
            ..Matricks::default()
        }),
        vec![0, 1, 2, 0, 1, 2, 0, 1]
    );
    assert_eq!(
        units(Matricks {
            wings: 2,
            ..Matricks::default()
        }),
        vec![0, 1, 2, 3, 3, 2, 1, 0]
    );
    let rows = Matricks {
        interleave: 4,
        ..Matricks::default()
    }
    .distribute(&eight, None);
    assert_eq!(rows.iter().map(|c| c.unit).collect::<Vec<_>>(), vec![0, 1, 2, 3, 0, 1, 2, 3]);
    assert_eq!(rows[5].grid[1], 1.0, "the second row is Y 1");
    let shuffled = units(Matricks {
        shuffle: 7,
        ..Matricks::default()
    });
    let mut sorted = shuffled.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..8).collect::<Vec<_>>(), "a permutation");
    assert_ne!(shuffled, sorted, "and not the order it started in");
    assert_eq!(
        shuffled,
        units(Matricks {
            shuffle: 7,
            ..Matricks::default()
        }),
        "the same every time"
    );
}

#[test]
fn matricks_spreads_phase_fade_delay_speed_and_a_grid_from_place() {
    let mut three = line(3);
    three[2].place = [10.0, 4.0, 2.0];
    let m = Matricks {
        grid: GridFrom::Place,
        phase: Some(FromTo { from: 0.0, to: 180.0 }),
        fade: Some(FromTo { from: 1.0, to: 0.0 }),
        delay: Some(FromTo { from: 0.0, to: 0.5 }),
        speed: Some(FromTo { from: 1.0, to: 2.0 }),
        ..Matricks::default()
    };
    let cells = m.distribute(&three, None);
    assert_eq!(cells[2].grid, [1.0, 1.0, 1.0]);
    assert_eq!(cells[1].grid[0], 0.1);
    let last = cells.iter().max_by(|a, b| a.unit.cmp(&b.unit)).unwrap();
    assert_eq!((last.phase, last.fade, last.delay, last.speed), (180.0, 0.0, 0.5, 2.0));
}

#[test]
fn a_named_preset_plays_with_any_effect() {
    let library = Library::shipped();
    assert_eq!(library.errors().count(), 0, "{:?}", library.errors().collect::<Vec<_>>());
    assert!(library.matricks("wings 2").is_some_and(|m| m.wings == 2));
    assert!(library.effects().all(|e| !e.preset), "presets aren't effects");
    let presets = library.trick_presets();
    assert!(presets["wings 2"].tricks.contains(&light_patch::Trick::Wings(2)));
    // The phaser chase names `wings 2`; given `block 2` it plays that.
    let eight = line(8);
    let own = library.cells("phaser chase", None, &eight).unwrap();
    assert_eq!(own.iter().map(|c| c.unit).collect::<Vec<_>>(), vec![0, 1, 2, 3, 3, 2, 1, 0]);
    let given = library.cells("phaser chase", library.matricks("block 2"), &eight).unwrap();
    assert_eq!(given.iter().map(|c| c.unit).collect::<Vec<_>>(), vec![0, 0, 1, 1, 2, 2, 3, 3]);
}

#[test]
fn a_frame_function_reads_its_cell() {
    let mut library = Library::default();
    let text = "return { frame = function(ctx, f) return { Dimmer = f.unit / f.units, Pan = { rel = f.phase } } end }";
    assert_eq!(library.load("cell", text), Loaded::Ok);
    let four = line(4);
    let m = Matricks {
        phase: Some(FromTo { from: 0.0, to: 90.0 }),
        ..Matricks::default()
    };
    let mut out = Vec::new();
    library
        .frame("cell", &Frame::default(), &four, Some(&m), &BTreeMap::new(), &mut out)
        .unwrap();
    assert_eq!(value(&out, 4, &Attribute::Dimmer), 0.75);
    let pan = out.iter().find(|v| v.chan == 4 && v.attr == Attribute::Pan).unwrap();
    assert_eq!((pan.value, pan.relative), (90.0, true));
}
