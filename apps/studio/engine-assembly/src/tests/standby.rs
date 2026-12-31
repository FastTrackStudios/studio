//! The keep-alive tone of a computer that has the show (#1050), heard on
//! its output as a sound card would send it.

use serde_json::json;

use crate::{Config, Engine, Output};

fn run(engine: &Engine, call: serde_json::Value) {
    let action = actions::Action::from_value(serde_json::from_value(call).unwrap()).unwrap();
    let by = session::Author::LOCAL;
    engine.run(actions::Request { by, action }).unwrap();
}

/// Each output's loudest over the next tenth of a second, and how often the
/// fourth's goes up through nothing.
fn heard(engine: &Engine) -> (Vec<f32>, usize) {
    let mut samples = Vec::new();
    engine.render_into(4_800, &mut samples).unwrap();
    let output = |n: usize| samples.iter().skip(n).step_by(4).copied();
    let loudest = (0..4).map(|n| output(n).fold(0.0, |most: f32, sample| most.max(sample.abs())));
    let fourth: Vec<f32> = output(3).collect();
    let turns = fourth.windows(2).filter(|at| at[0] < 0.0 && at[1] >= 0.0).count();
    (loudest.collect(), turns)
}

#[test]
fn the_keep_alive_tone_is_on_its_own_output_while_this_computer_has_the_show() {
    let engine = super::studio_parts::start(Config {
        output: Output::Offline,
        channels: 4,
        ..Config::default()
    })
    .unwrap();
    assert_eq!(heard(&engine).0, [0.0; 4]);
    run(
        &engine,
        json!({"action": "standby.set_policy", "automatic": true, "quiet_ms": 1000, "tone": 4}),
    );
    // Its first block may begin in the middle of a turn.
    heard(&engine);
    let (loudest, turns) = heard(&engine);
    assert_eq!(loudest[..3], [0.0; 3]);
    assert!((loudest[3] - 0.1).abs() < 0.001, "{loudest:?}");
    assert!((99..=101).contains(&turns), "1 kHz for a tenth of a second: {turns}");
    run(&engine, json!({"action": "standby.stand_by", "main": "stage-left"}));
    assert_eq!(heard(&engine).0, [0.0; 4], "the other computer has it");
}
