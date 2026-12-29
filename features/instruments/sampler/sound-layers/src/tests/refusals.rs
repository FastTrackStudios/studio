use alloc::{string::String, vec};

use note_range::{Span, Strength};

use super::{CRACK, KICK, SHELL, SNARE, done, hit, kit, pack};
use crate::{
    Action, Hit, Instrument, LayerChange, LayerId, LayerSettings, LayersError, Length, MAX_LAYERS, MAX_PARTS, MicRoute, OUTPUTS, OnHits,
    Part, PartChange, PartId, Setting, Source,
};

fn refused(action: &Action) -> LayersError {
    kit().apply(action).expect_err("a refusal")
}

fn part(change: PartChange) -> Action {
    Action::SetPart { part: SNARE, change }
}

fn layer(change: LayerChange) -> Action {
    Action::SetLayer { layer: SHELL, change }
}

#[test]
fn what_is_not_there_is_named() {
    let (no_part, no_layer) = (PartId(70), LayerId(71));
    let source = pack("x");
    for action in [
        Action::RemovePart { part: no_part },
        Action::MovePart { part: no_part, to: 0 },
        Action::SoundLike {
            part: no_part,
            like: kit().parts[0].clone(),
        },
        Action::SetPart {
            part: no_part,
            change: PartChange::Muted(true),
        },
        Action::AddLayer {
            part: no_part,
            at: 0,
            source: source.clone(),
            settings: LayerSettings::default(),
        },
        Action::MoveLayer {
            layer: SHELL,
            part: no_part,
            to: 0,
        },
    ] {
        assert_eq!(refused(&action), LayersError::NoSuchPart { id: no_part }, "{action:?}");
    }
    for action in [
        Action::RemoveLayer { layer: no_layer },
        Action::MoveLayer {
            layer: no_layer,
            part: KICK,
            to: 0,
        },
        Action::SwapSource { layer: no_layer, source },
        Action::SetLayer {
            layer: no_layer,
            change: LayerChange::On(false),
        },
    ] {
        assert_eq!(refused(&action), LayersError::NoSuchLayer { id: no_layer }, "{action:?}");
    }
    let no_hit = LayersError::NoSuchHit {
        part: SNARE,
        name: "Bell".into(),
    };
    let rename = PartChange::RenameHit {
        from: "Bell".into(),
        to: "Dome".into(),
    };
    assert_eq!(refused(&part(rename)), no_hit);
    assert_eq!(refused(&layer(LayerChange::Hits(OnHits::Only(vec!["Bell".into()])))), no_hit);
    let route = MicRoute {
        mic: "Top".into(),
        level_db: 0.0,
        on: true,
        output: OUTPUTS,
    };
    assert_eq!(
        refused(&part(PartChange::Mic(route))),
        LayersError::NoSuchOutput { output: OUTPUTS }
    );
}

/// Every action that sets `setting` to `value`.
fn setting(setting: Setting, value: f32) -> vec::Vec<Action> {
    match setting {
        Setting::Level => {
            let route = MicRoute {
                mic: "Top".into(),
                level_db: value,
                on: true,
                output: 0,
            };
            vec![
                part(PartChange::LevelDb(value)),
                part(PartChange::Mic(route)),
                layer(LayerChange::LevelDb(value)),
            ]
        }
        Setting::Pan => vec![part(PartChange::Pan(value)), layer(LayerChange::Pan(value))],
        Setting::Bend => vec![part(PartChange::Strength(Strength {
            bend: value,
            ..Strength::default()
        }))],
        Setting::Tune => vec![layer(LayerChange::TuneSemitones(value))],
        Setting::Start => vec![layer(LayerChange::StartMs(value))],
        Setting::Length => vec![layer(LayerChange::Length(Some(Length {
            full_ms: value,
            fade_ms: 5.0,
        })))],
        Setting::Fade => vec![layer(LayerChange::Length(Some(Length {
            full_ms: 5.0,
            fade_ms: value,
        })))],
        Setting::Shift => vec![layer(LayerChange::ShiftMs(value))],
        Setting::Cut => vec![
            layer(LayerChange::LowCutHz(Some(value))),
            layer(LayerChange::HighCutHz(Some(value))),
        ],
    }
}

#[test]
fn every_setting_takes_its_ends_and_nothing_beyond_them() {
    for each in Setting::ALL {
        let (low, high) = each.range();
        for action in setting(each, low).into_iter().chain(setting(each, high)) {
            done(&kit(), &action);
        }
        for beyond in [low - 0.5, high + 0.5, f32::INFINITY] {
            for action in setting(each, beyond) {
                assert_eq!(
                    refused(&action),
                    LayersError::OutOfRange {
                        setting: each,
                        value: beyond
                    }
                );
            }
        }
        for action in setting(each, f32::NAN) {
            assert!(matches!(refused(&action), LayersError::OutOfRange { setting, .. } if setting == each));
        }
    }
}

#[test]
fn spans_strengths_and_keys_are_in_order() {
    let span = Span {
        low: 10,
        full_low: 5,
        full_high: 90,
        high: 127,
    };
    for change in [LayerChange::Strengths(span), LayerChange::Keys(span)] {
        assert_eq!(refused(&layer(change)), LayersError::SpanOrder { span });
    }
    let off_the_scale = Span::hard(0, 128);
    assert_eq!(
        refused(&layer(LayerChange::Keys(off_the_scale))),
        LayersError::SpanOrder { span: off_the_scale }
    );
    for (softest, hardest) in [(0, 127), (90, 80), (1, 128)] {
        let strength = Strength {
            bend: 0.0,
            softest,
            hardest,
        };
        assert_eq!(
            refused(&part(PartChange::Strength(strength))),
            LayersError::StrengthOrder { softest, hardest }
        );
    }
    for (low, high) in [(41, 40), (40, 128)] {
        let hits = vec![Hit {
            low_key: low,
            high_key: high,
            ..hit("Head", 0)
        }];
        assert_eq!(refused(&part(PartChange::Hits(hits))), LayersError::KeyOrder { low, high });
    }
    let source = Source {
        key: Some(200),
        ..pack("x")
    };
    assert_eq!(
        refused(&Action::SwapSource { layer: SHELL, source }),
        LayersError::KeyOrder { low: 200, high: 127 }
    );
}

#[test]
fn a_part_has_hits_with_names_of_their_own_and_a_layer_has_a_sound() {
    assert_eq!(refused(&part(PartChange::Hits(vec![]))), LayersError::NoHits { part: SNARE });
    let twice = PartChange::Hits(vec![hit("Head", 38), hit("Head", 40)]);
    assert_eq!(refused(&part(twice)), LayersError::HitTwice { name: "Head".into() });
    let same = PartChange::RenameHit {
        from: "Rim".into(),
        to: "Head".into(),
    };
    assert_eq!(refused(&part(same)), LayersError::HitTwice { name: "Head".into() });
    let source = Source::default();
    assert_eq!(
        refused(&Action::SwapSource { layer: CRACK, source }),
        LayersError::NoPack { layer: CRACK }
    );
}

#[test]
fn it_holds_so_many_parts_and_layers_and_no_more() {
    let empty = Part {
        hits: vec![hit("Head", 36)],
        ..Part::default()
    };
    let add = Action::AddPart { at: 0, part: empty };
    let full = (0..MAX_PARTS).fold(Instrument::default(), |instrument, _| done(&instrument, &add));
    assert_eq!(full.apply(&add), Err(LayersError::TooManyParts { most: MAX_PARTS }));
    let add = Action::AddLayer {
        part: KICK,
        at: 0,
        source: pack("x"),
        settings: LayerSettings::default(),
    };
    let full = (0..MAX_LAYERS - 3).fold(kit(), |instrument, _| done(&instrument, &add));
    assert_eq!(full.apply(&add), Err(LayersError::TooManyLayers { most: MAX_LAYERS }));
}

#[test]
fn ids_are_given_out_and_one_of_a_kind() {
    let mut twice = kit();
    twice.parts[1].layers[0].id = CRACK;
    assert_eq!(twice.check(), Err(LayersError::IdTwice { id: CRACK.0 }));
    let mut ahead = kit();
    ahead.next_id = 4;
    assert_eq!(ahead.check(), Err(LayersError::IdNotGiven { id: 4 }));
}

#[test]
fn a_refusal_says_what_would_do() {
    let words: String = alloc::format!("{}", refused(&layer(LayerChange::Pan(3.0))));
    assert_eq!(words, "Pan goes from -1 to 1, not to 3");
}
