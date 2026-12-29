//! A value under a name its effect doesn't have, as a song file written by
//! hand holds one: the effect plays with its other values (that the load
//! says which it left out: `tests::loading`).

use super::*;

/// The limiter's input gain is `in_gain`; `input` is nobody's.
fn limiter(with: &[(&str, f64)]) -> Block {
    let mut block = Block::signal("10", "limiter");
    block.params.extend(with.iter().map(|(name, value)| ((*name).to_string(), *value)));
    block
}

fn heard(block: Block) -> Vec<f32> {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    // As a song file's: past the check an edit from outside gets.
    let given = block.params.clone();
    add(&engine, 1, block);
    let heard = from_the_start(&engine, 24_000);
    engine.report();
    let project = engine.project.state();
    let kept = project_graph::effects::find(&project.effects, project_graph::Effect::Block(10)).expect("the effect");
    assert_eq!(
        kept.block.params, given,
        "playing it takes nothing off the song, to be saved without"
    );
    heard
}

#[test]
fn an_effect_with_a_name_it_doesnt_have_plays_with_its_other_values() {
    let wanted = heard(limiter(&[("ceiling", -30.0)]));
    let got = heard(limiter(&[("ceiling", -30.0), ("input", 6.0)]));
    let dry = heard(limiter(&[("ceiling", 0.0)]));
    let peak = |sound: &[f32]| sound.iter().fold(0.0_f32, |most, s| most.max(s.abs()));
    assert!(
        peak(&wanted) < 0.5 * peak(&dry),
        "the ceiling is heard: {} against {}",
        peak(&wanted),
        peak(&dry)
    );
    assert_eq!(got, wanted, "and still is, beside a name it doesn't have");
}

/// How early a kit's pads play is the MIDI player's, kept on the sampler:
/// read, so not left out. The same name on a sampler with no group is.
#[test]
fn how_early_a_pads_hits_play_is_not_left_out() {
    let engine = engine(None);
    let unread = |key: Option<&str>| {
        let mut kit = Block::signal("10", "sampler");
        kit.params.insert("align_ms_36".into(), -2.0);
        kit.key = key.map(str::to_owned);
        crate::parts::outside::unread(&kit, &engine.built_ins(), None).len()
    };
    assert_eq!((unread(Some("hits:1")), unread(None)), (0, 1));
}
