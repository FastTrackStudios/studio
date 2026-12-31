//! A layer's MIDI effects: what they do to its keys before its instrument
//! hears them, bypassed, switched away from and beside another layer.

use note_range::Span;
use signal::{Chain, Layer, Notes};

use super::notes::{Played, down, up};
use crate::tests::blocks::{chain, sounds};

/// One patch, `a`, of these blocks.
fn rig(blocks: &[(&str, &str)]) -> Played {
    Played::of(vec![("a".into(), chain(blocks))])
}

#[test]
fn a_midi_effect_changes_the_notes_its_layers_instrument_hears() {
    let mut played = rig(&[("up", "octave"), ("keys", "piano")]);
    assert_eq!(played.hear(&[down(60)]), sounds(72, 100));
    assert_eq!(played.hear(&[]), sounds(72, 100), "it goes on");
    assert_eq!(played.hear(&[up(60)]), 0.0, "and it ends");
}

/// Two are one after the other, and where one stands among the layer's
/// blocks says nothing: an instrument has no notes to give it.
#[test]
fn they_run_in_their_order_wherever_they_stand() {
    for blocks in [
        [("up", "octave"), ("more", "fifth"), ("keys", "piano")],
        [("up", "octave"), ("keys", "piano"), ("more", "fifth")],
        [("keys", "piano"), ("up", "octave"), ("more", "fifth")],
    ] {
        let mut played = rig(&blocks);
        assert_eq!(played.hear(&[down(60)]), sounds(79, 100), "{blocks:?}");
        assert_eq!(played.hear(&[up(60)]), 0.0, "{blocks:?}");
    }
}

#[test]
fn one_bypassed_with_a_key_down_ends_what_it_played() {
    let mut played = rig(&[("up", "octave"), ("keys", "piano")]);
    played.hear(&[down(60)]);
    assert!(played.control.bypass("a", "up", true));
    assert_eq!(played.later(), 0.0, "its note ends");
    assert_eq!(played.hear(&[up(60)]), 0.0);
    assert_eq!(played.hear(&[down(62)]), sounds(62, 100), "the next passes through");
    assert_eq!(played.hear(&[up(62)]), 0.0);
    assert!(played.control.bypass("a", "up", false));
    played.later();
    assert_eq!(played.hear(&[down(62)]), sounds(74, 100), "and on again");
}

/// Only its own layer's keys reach it, and only its own instrument hears it.
#[test]
fn a_layer_beside_it_plays_the_keys_as_they_are() {
    let layer = |name: &str, keys: Span, blocks: &[(&str, &str)]| Layer {
        name: name.into(),
        notes: Notes {
            keys,
            ..Notes::default()
        },
        ..chain(blocks).lanes[0].clone()
    };
    let split = Chain {
        lanes: vec![
            layer("low", Span::hard(0, 59), &[("up", "octave"), ("bass", "piano")]),
            layer("high", Span::hard(60, 127), &[("keys", "piano")]),
        ],
        ..chain(&[("keys", "piano")])
    };
    let mut played = Played::of(vec![("a".into(), split)]);
    assert_eq!(played.hear(&[down(40)]), sounds(52, 100));
    assert_eq!(played.hear(&[down(64)]), sounds(52, 100) + sounds(64, 100));
    assert_eq!(played.hear(&[up(40)]), sounds(64, 100));
    assert_eq!(played.hear(&[up(64)]), 0.0);
}

/// Another patch with a key held: nothing of the first is left sounding,
/// and back on it, its next note is one note.
#[test]
fn switching_patches_with_a_key_down_leaves_nothing_sounding() {
    let mut played = Played::of(vec![
        ("a".into(), chain(&[("up", "octave"), ("keys", "piano")])),
        ("b".into(), chain(&[("keys", "piano")])),
    ]);
    played.hear(&[down(60)]);
    assert!(played.control.play("b"));
    played.later();
    played.hear(&[up(60)]);
    assert_eq!(played.later(), 0.0, "it ended");
    assert!(played.control.play("a"));
    assert_eq!(played.later(), 0.0, "and doesn't come back");
    assert_eq!(played.hear(&[down(62)]), sounds(74, 100));
    assert_eq!(played.hear(&[up(62)]), 0.0);
}
