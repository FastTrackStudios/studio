use alloc::{string::String, vec, vec::Vec};

use note_range::{Span, Strength};

use super::{CRACK, KICK, SHELL, SNARE, done, hit, kit, pack, packs};
use crate::{
    Action, Hit, HitSound, Instrument, LayerChange, LayerId, LayerSettings, Length, MicRoute, OnHits, Part, PartChange, PartId, Source,
};

fn names(instrument: &Instrument) -> Vec<&str> {
    instrument.parts.iter().map(|part| part.name.as_str()).collect()
}

fn only(names: &[&str]) -> OnHits {
    OnHits::Only(names.iter().map(|name| String::from(*name)).collect())
}

#[test]
fn a_kit_is_built_part_by_part_and_every_id_is_its_own() {
    let kit = kit();
    assert_eq!(kit.name, "Kit");
    assert_eq!(names(&kit), ["Snare", "Kick"]);
    assert_eq!(packs(&kit, SNARE), ["shell", "crack"]);
    assert_eq!(packs(&kit, KICK), ["thump"]);
    assert_eq!(kit.next_id, 5);
    assert_eq!(kit.layer(CRACK).map(|(part, layer)| (part.id, layer.id)), Some((SNARE, CRACK)));
}

#[test]
fn parts_move_and_go() {
    let moved = done(&kit(), &Action::MovePart { part: KICK, to: 0 });
    assert_eq!(names(&moved), ["Kick", "Snare"]);
    let gone = done(&moved, &Action::RemovePart { part: KICK });
    assert_eq!(names(&gone), ["Snare"]);
    assert_eq!(gone.next_id, 5, "an id isn't given out twice");
}

#[test]
fn each_part_setting_is_what_it_was_set_to_and_nothing_else_changes() {
    type ByHand = fn(&mut Part);
    let strength = Strength {
        bend: 0.4,
        softest: 10,
        hardest: 120,
    };
    let route = MicRoute {
        mic: "Top".into(),
        level_db: -3.0,
        on: true,
        output: 2,
    };
    let wanted: [(PartChange, ByHand); 7] = [
        (PartChange::Name("Piccolo".into()), |part| part.name = "Piccolo".into()),
        (PartChange::LevelDb(-6.0), |part| part.level_db = -6.0),
        (PartChange::Pan(0.25), |part| part.pan = 0.25),
        (PartChange::Muted(true), |part| part.muted = true),
        (PartChange::Soloed(true), |part| part.soloed = true),
        (PartChange::Strength(strength), |part| {
            part.strength = Strength {
                bend: 0.4,
                softest: 10,
                hardest: 120,
            }
        }),
        (PartChange::Mic(route), |part| {
            part.mics = vec![MicRoute {
                mic: "Top".into(),
                level_db: -3.0,
                on: true,
                output: 2,
            }];
        }),
    ];
    for (change, by_hand) in wanted {
        let mut expected = kit();
        by_hand(&mut expected.parts[0]);
        assert_eq!(done(&kit(), &Action::SetPart { part: SNARE, change }), expected);
    }
}

#[test]
fn a_mic_has_one_line() {
    let send = |instrument: &Instrument, output| {
        let route = MicRoute {
            mic: "Top".into(),
            level_db: 0.0,
            on: true,
            output,
        };
        done(
            instrument,
            &Action::SetPart {
                part: SNARE,
                change: PartChange::Mic(route),
            },
        )
    };
    let twice = send(&send(&kit(), 1), 7);
    assert_eq!(twice.parts[0].mics.len(), 1);
    assert_eq!(twice.parts[0].mics[0].output, 7);
}

#[test]
fn each_layer_setting_is_what_it_was_set_to_and_nothing_else_changes() {
    let span = Span {
        low: 1,
        full_low: 20,
        full_high: 90,
        high: 100,
    };
    let wanted: Vec<(LayerChange, LayerSettings)> = vec![
        (
            LayerChange::On(false),
            LayerSettings {
                on: false,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Soloed(true),
            LayerSettings {
                soloed: true,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::LevelDb(-9.5),
            LayerSettings {
                level_db: -9.5,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Pan(-1.0),
            LayerSettings {
                pan: -1.0,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::TuneSemitones(-7.5),
            LayerSettings {
                tune_semitones: -7.5,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::StartMs(12.0),
            LayerSettings {
                start_ms: 12.0,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Length(Some(Length {
                full_ms: 90.0,
                fade_ms: 30.0,
            })),
            LayerSettings {
                length: Some(Length {
                    full_ms: 90.0,
                    fade_ms: 30.0,
                }),
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::LowCutHz(Some(200.0)),
            LayerSettings {
                low_cut_hz: Some(200.0),
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::HighCutHz(Some(900.0)),
            LayerSettings {
                high_cut_hz: Some(900.0),
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Inverted(true),
            LayerSettings {
                inverted: true,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::ShiftMs(-0.8125),
            LayerSettings {
                shift_ms: -0.8125,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Strengths(span),
            LayerSettings {
                strengths: span,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::Keys(span),
            LayerSettings {
                keys: span,
                ..LayerSettings::default()
            },
        ),
        (
            LayerChange::All(LayerSettings {
                pan: 0.5,
                level_db: 2.0,
                ..LayerSettings::default()
            }),
            LayerSettings {
                pan: 0.5,
                level_db: 2.0,
                ..LayerSettings::default()
            },
        ),
    ];
    for (change, settings) in wanted {
        let mut expected = kit();
        expected.parts[0].layers[1].settings = settings;
        assert_eq!(done(&kit(), &Action::SetLayer { layer: CRACK, change }), expected);
    }
    let on_rim = done(
        &kit(),
        &Action::SetLayer {
            layer: CRACK,
            change: LayerChange::Hits(only(&["Rim"])),
        },
    );
    let layer = &on_rim.parts[0].layers[1];
    assert_eq!((layer.hits.has("Rim"), layer.hits.has("Head")), (true, false));
}

#[test]
fn another_recording_keeps_every_setting() {
    let settings = LayerSettings {
        level_db: -4.0,
        inverted: true,
        shift_ms: 1.5,
        ..LayerSettings::default()
    };
    let set = done(
        &kit(),
        &Action::SetLayer {
            layer: SHELL,
            change: LayerChange::All(settings),
        },
    );
    let swapped = done(
        &set,
        &Action::SwapSource {
            layer: SHELL,
            source: pack("other"),
        },
    );
    assert_eq!(packs(&swapped, SNARE), ["other", "crack"]);
    assert_eq!(swapped.parts[0].layers[0].settings, settings);
    assert_eq!(swapped.parts[0].layers[0].id, SHELL);
}

#[test]
fn layers_move_within_a_part_and_to_another_one_and_go() {
    let up = done(
        &kit(),
        &Action::MoveLayer {
            layer: CRACK,
            part: SNARE,
            to: 0,
        },
    );
    assert_eq!(packs(&up, SNARE), ["crack", "shell"]);
    let over = done(
        &up,
        &Action::MoveLayer {
            layer: CRACK,
            part: KICK,
            to: 5,
        },
    );
    assert_eq!(
        (packs(&over, SNARE), packs(&over, KICK)),
        (vec!["shell".into()], vec!["thump".into(), "crack".into()])
    );
    let gone = done(&over, &Action::RemoveLayer { layer: CRACK });
    assert_eq!(packs(&gone, KICK), ["thump"]);
}

/// A snare whose crack sounds on the rim only, from a key of its own.
fn rimmed() -> Instrument {
    let source = Source {
        on_hits: vec![HitSound {
            hit: "Rim".into(),
            articulation: None,
            key: Some(41),
        }],
        ..pack("crack")
    };
    let kit = done(&kit(), &Action::SwapSource { layer: CRACK, source });
    done(
        &kit,
        &Action::SetLayer {
            layer: CRACK,
            change: LayerChange::Hits(only(&["Rim"])),
        },
    )
}

#[test]
fn a_renamed_hit_is_renamed_in_the_layers() {
    let change = PartChange::RenameHit {
        from: "Rim".into(),
        to: "Edge".into(),
    };
    let kit = done(&rimmed(), &Action::SetPart { part: SNARE, change });
    assert!(kit.parts[0].hit("Edge").is_some() && kit.parts[0].hit("Rim").is_none());
    let crack = &kit.parts[0].layers[1];
    assert_eq!((&crack.hits, crack.source.on_hits[0].hit.as_str()), (&only(&["Edge"]), "Edge"));
}

#[test]
fn a_layer_of_a_hit_that_is_gone_sounds_on_nothing_and_not_on_everything() {
    let change = PartChange::Hits(vec![hit("Head", 38)]);
    let kit = done(&rimmed(), &Action::SetPart { part: SNARE, change });
    let crack = &kit.parts[0].layers[1];
    assert_eq!(crack.hits, only(&[]));
    assert!(crack.source.on_hits.is_empty() && !crack.hits.has("Head"));
}

#[test]
fn a_part_sounds_like_another_kits_on_its_own_keys() {
    let other = done(
        &rimmed(),
        &Action::SetPart {
            part: SNARE,
            change: PartChange::LevelDb(-5.0),
        },
    );
    let here = done(
        &kit(),
        &Action::SetPart {
            part: KICK,
            change: PartChange::Pan(0.5),
        },
    );
    let like = other.parts[0].clone();
    let kit = done(&here, &Action::SoundLike { part: KICK, like });
    let kick = kit.part(KICK).expect("still the kick");
    assert_eq!((kick.name.as_str(), kick.pan, kick.level_db), ("Kick", 0.5, -5.0));
    assert_eq!(kick.hits, [hit("Head", 36)]);
    assert_eq!(packs(&kit, KICK), ["shell"], "the rim's layer has nothing to sound on here");
    assert_eq!(kick.layers[0].id, LayerId(6), "a new id, not the other kit's");
}

#[test]
fn a_part_copied_in_gets_ids_of_its_own() {
    let part = kit().parts[0].clone();
    let kit = done(&kit(), &Action::AddPart { at: 1, part });
    assert_eq!(names(&kit), ["Snare", "Snare", "Kick"]);
    assert_eq!(kit.parts[1].id, PartId(5));
    assert_eq!(kit.parts[1].layers.iter().map(|layer| layer.id.0).collect::<Vec<_>>(), [6, 7]);
}

#[test]
fn a_keyboard_is_one_part_whose_layers_split_and_fade_across_the_keys() {
    let keys = Part {
        name: "Keys".into(),
        hits: vec![Hit {
            low_key: 0,
            high_key: 127,
            ..hit("Keys", 0)
        }],
        ..Part::default()
    };
    let strings = LayerSettings {
        keys: Span {
            low: 48,
            full_low: 60,
            full_high: 127,
            high: 127,
        },
        ..LayerSettings::default()
    };
    let piano = Action::AddLayer {
        part: PartId(0),
        at: 0,
        source: pack("piano"),
        settings: LayerSettings::default(),
    };
    let above = Action::AddLayer {
        part: PartId(0),
        at: 1,
        source: pack("strings"),
        settings: strings,
    };
    let made = [Action::AddPart { at: 0, part: keys }, piano, above]
        .iter()
        .fold(Instrument::default(), |instrument, action| done(&instrument, action));
    let share = |key: f32| {
        made.parts[0]
            .layers
            .iter()
            .map(|layer| layer.settings.keys.share(key))
            .collect::<Vec<_>>()
    };
    assert_eq!([share(40.0), share(54.0), share(72.0)], [[1.0, 0.0], [1.0, 0.5], [1.0, 1.0]]);
    assert_eq!(made.parts[0].layers[0].source.key, None, "it plays the key that was struck");
}

#[test]
fn solo_silences_the_rest_and_mute_wins() {
    let solo = |part| Action::SetPart {
        part,
        change: PartChange::Soloed(true),
    };
    let heard = |kit: &Instrument| kit.parts.iter().map(|part| kit.heard(part)).collect::<Vec<_>>();
    assert_eq!(heard(&kit()), [true, true]);
    let snare_alone = done(&kit(), &solo(SNARE));
    assert_eq!(heard(&snare_alone), [true, false]);
    let muted = done(
        &snare_alone,
        &Action::SetPart {
            part: SNARE,
            change: PartChange::Muted(true),
        },
    );
    assert_eq!(heard(&muted), [false, false]);
    let shell_alone = done(
        &kit(),
        &Action::SetLayer {
            layer: SHELL,
            change: LayerChange::Soloed(true),
        },
    );
    let part = &shell_alone.parts[0];
    assert_eq!([part.sounds(&part.layers[0]), part.sounds(&part.layers[1])], [true, false]);
}
