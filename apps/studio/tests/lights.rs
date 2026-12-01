//! Golden's lights as the engine plays them, read the way the stage reads
//! them (the outlet's bytes through the patch): the heads in the palette's
//! Sky, the profile's chase moving the pars' level over the second half.
#![cfg(feature = "showcase")]

use project::Project as _;
use studio::showcase::engine;
use transport::{Transport as _, TransportAction};

/// The pars' and the heads' levels and colours at `seconds`, played from 0.
fn at(seconds: f64) -> stage_picture::StagePicture {
    let golden = view_fixtures::golden::golden().project;
    let engine = engine(&golden).expect("the engine opens golden");
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut rendered = Vec::new();
    let mut left = (seconds * 48_000.0) as u64;
    while left > 0 {
        let step = left.min(4_800);
        engine.render_into(step, &mut rendered).unwrap();
        left -= step;
    }
    let lights = engine.lights().expect("golden has lights");
    let project = engine.project.state();
    stage_picture::picture(&project.patch, &project.fixtures, |n| lights.universe(n))
}

#[test]
fn the_heads_are_the_palettes_sky_and_the_chase_moves_the_pars() {
    let early = at(3.0);
    let head = early.fixtures.iter().find(|f| f.name == "Spot 1").expect("a head");
    // Sky (0.45, 0.72, 1.0) as the engine solves it onto the heads' red,
    // green and blue: not the cue's white (255, 255, 230), and bluer than red.
    assert_ne!(head.colour, [255, 255, 230], "the palette's colour, over the cue's white");
    assert!(i32::from(head.colour[2]) - i32::from(head.colour[0]) > 40, "Sky is blue, not red: {:?}", head.colour);
    // The amber cue's chase (from beat 16 = 8 s): the pars' level moves
    // within a bar; the red before it holds still.
    let level = |picture: &stage_picture::StagePicture| picture.fixtures.iter().find(|f| f.name == "Par 1").map(|f| f.intensity).unwrap();
    let (red_a, red_b) = (level(&at(5.0)), level(&at(5.5)));
    assert!((red_a - red_b).abs() < 0.01, "no chase on the red: {red_a} {red_b}");
    let chased: Vec<f32> = [9.0, 9.25, 9.5, 9.75].iter().map(|s| level(&at(*s))).collect();
    let (low, high) = chased.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(high - low > 0.2, "the chase moves the level: {chased:?}");
}
