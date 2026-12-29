//! Which notes a layer plays.

use alloc::{string::ToString, vec};

use note_range::{Span, Strength};

use super::{refused, run, s};
use crate::{ChainAction, Layer, Notes, SignalError};

/// Legacy's window (`signal_model::Zone`'s `ramp`), as it was.
fn legacy_ramp(x: u8, lo: u8, hi: u8, fade: u8) -> f32 {
    let (x, lo, hi, fade) = (f32::from(x), f32::from(lo), f32::from(hi), f32::from(fade));
    let rising = if fade == 0.0 {
        f32::from(u8::from(x >= lo))
    } else {
        (x - lo) / fade
    };
    let falling = if fade == 0.0 {
        f32::from(u8::from(x <= hi))
    } else {
        (hi - x) / fade
    };
    rising.min(falling).clamp(0.0, 1.0)
}

fn faded(low: u8, high: u8, fade: u8) -> Span {
    Span {
        low,
        full_low: low + fade,
        full_high: high - fade,
        high,
    }
}

#[test]
fn a_layer_left_alone_plays_every_note_as_struck_and_says_nothing_of_it() {
    let notes = Notes::default();
    assert!(notes.is_all());
    for key in 0..=127 {
        for velocity in 1..=127 {
            assert_eq!(notes.struck(key, velocity), Some((key, velocity)));
        }
    }
    let saved = serde_json::to_string(&Layer::default()).unwrap();
    assert!(!saved.contains("notes"), "{saved}");
}

#[test]
fn it_plays_every_note_as_softly_as_legacy_did() {
    for (keys, strengths) in [
        ((0, 59, 0), (1, 127, 0)),
        ((48, 84, 12), (1, 127, 0)),
        ((60, 127, 5), (40, 110, 20)),
    ] {
        let notes = Notes {
            keys: faded(keys.0, keys.1, keys.2),
            strengths: faded(strengths.0, strengths.1, strengths.2),
            ..Notes::default()
        };
        for key in 0..=127 {
            for velocity in 1..=127 {
                let gain = legacy_ramp(key, keys.0, keys.1, keys.2) * legacy_ramp(velocity, strengths.0, strengths.1, strengths.2);
                let legacy = (gain > 0.0).then(|| (key, ((f32::from(velocity) * gain).round() as u8).clamp(1, 127)));
                assert_eq!(
                    notes.struck(key, velocity),
                    legacy,
                    "key {key} at {velocity}, keys {keys:?}, strengths {strengths:?}"
                );
            }
        }
    }
}

#[test]
fn a_split_is_on_the_keys_pressed_and_an_octave_moves_what_they_play() {
    let bass = Notes {
        keys: Span::hard(0, 53),
        transpose: -12,
        ..Notes::default()
    };
    assert_eq!((bass.struck(53, 90), bass.struck(54, 90)), (Some((41, 90)), None));
    assert_eq!(bass.struck(5, 90), None, "there is no key an octave below it");
}

#[test]
fn it_hears_its_channel_and_follows_the_pedals_it_does_not_ignore() {
    let notes = Notes {
        channel: Some(1),
        ignores: vec![64],
        ..Notes::default()
    };
    assert_eq!([0, 1].map(|channel| notes.hears(channel)), [false, true]);
    assert_eq!([64, 11].map(|controller| notes.follows(controller)), [false, true]);
    assert!(Notes::default().hears(15) && Notes::default().follows(64));
}

#[test]
fn a_layers_notes_are_set_by_an_action_and_saved_with_it() {
    let notes = Notes {
        keys: Span::hard(60, 127),
        channel: Some(2),
        ..Notes::default()
    };
    let chain = run(ChainAction::SetLayerNotes {
        layer: s("Bus"),
        notes: notes.clone(),
    });
    assert_eq!(chain.layer("Bus").unwrap().notes, notes);
    let saved = serde_json::to_string(&chain).unwrap();
    assert_eq!(serde_json::from_str::<crate::Chain>(&saved).unwrap(), chain);
    // What an agent leaves out is as it was struck.
    let said = r#"{"action":"set_layer_notes","layer":"Bus","notes":{"transpose":12}}"#;
    let up = Notes {
        transpose: 12,
        ..Notes::default()
    };
    assert_eq!(
        serde_json::from_str::<ChainAction>(said).unwrap(),
        ChainAction::SetLayerNotes {
            layer: s("Bus"),
            notes: up
        }
    );
}

#[test]
fn notes_no_layer_can_play_are_refused() {
    let set = |notes| {
        refused(ChainAction::SetLayerNotes {
            layer: "Bus".to_string(),
            notes,
        })
    };
    let bad = [
        Notes {
            keys: Span::hard(60, 40),
            ..Notes::default()
        },
        Notes {
            strengths: Span::hard(0, 128),
            ..Notes::default()
        },
        Notes {
            transpose: 49,
            ..Notes::default()
        },
        Notes {
            channel: Some(16),
            ..Notes::default()
        },
        // A fade that starts after it is full.
        Notes {
            keys: Span {
                low: 48,
                full_low: 40,
                full_high: 72,
                high: 80,
            },
            ..Notes::default()
        },
    ];
    // -1 divides by zero in `Strength::played`.
    let bent = [-1.0, -0.91, 0.91, 1.0, f32::NAN].map(|bend| Notes {
        strength: Strength {
            bend,
            ..Strength::default()
        },
        ..Notes::default()
    });
    for notes in bad.into_iter().chain(bent) {
        assert!(matches!(set(notes.clone()), SignalError::BadNotes { .. }), "{notes:?}");
        let layer = Layer {
            name: s("In"),
            notes,
            ..Layer::default()
        };
        assert!(matches!(
            refused(ChainAction::AddLayer { layer, at: None }),
            SignalError::BadNotes { .. }
        ));
    }
    assert!(matches!(
        refused(ChainAction::SetLayerNotes {
            layer: s("Nope"),
            notes: Notes::default()
        }),
        SignalError::NoSuchLayer { .. }
    ));
}
