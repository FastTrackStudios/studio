use sound_layers::{Action, Articulation, Cut, Hit, Instrument, LayerId, LayerSettings, Part, PartId};

use super::{KICK, LAYERS, kit, sounds, source};
use crate::{
    controls::{Drag, Grip, dragged, level_at},
    drums::kinds_of,
    edit::{self, Dial},
    panel::{next_of, plays, shown_layer},
};

#[test]
fn a_block_without_a_kit_is_an_empty_one_and_what_is_no_kit_says_so() {
    assert_eq!(edit::read(None), Ok(Instrument::default()));
    let kit = kit();
    assert_eq!(edit::read(Some(&edit::write(&kit))), Ok(kit.clone()));
    assert!(edit::read(Some("{\"a\":1}")).is_err());
    let newer = edit::write(&kit).replacen("\"format\":1", "\"format\":9999", 1);
    let why = edit::read(Some(&newer)).unwrap_err();
    assert!(why.starts_with("This kit can't be opened"), "{why}");
}

#[test]
fn a_sound_goes_on_a_new_layer_or_on_the_one_it_is_for() {
    let kit = kit();
    let other = source("other.signalpack");
    let (action, layer) = edit::put(&kit, KICK, None, other.clone());
    let with = kit.apply(&action).expect("one more");
    assert_eq!(with.layer(layer).expect("the layer it said").1.source, other);
    assert_eq!(with.part(KICK).unwrap().layers.len(), 3);
    // On one that is there, how it was set stays.
    let turned = kit.apply(&Dial::Tune.turn_layer(LAYERS[0], -3.0)).unwrap();
    let (action, layer) = edit::put(&turned, KICK, Some(LAYERS[0]), other.clone());
    let swapped = turned.apply(&action).unwrap();
    assert_eq!(layer, LAYERS[0]);
    let now = swapped.layer(layer).unwrap().1;
    assert_eq!((&now.source, now.settings.tune_semitones), (&other, -3.0));
}

#[test]
fn several_edits_are_done_together_or_not_at_all() {
    let kit = kit();
    let gone = Action::RemoveLayer { layer: LayerId(999) };
    assert!(edit::all(&kit, &[Action::RemovePart { part: KICK }, gone]).is_err());
}

#[test]
fn a_part_moves_to_another_key_with_all_its_hits() {
    let hit = |low_key: u8, high_key: u8| Hit {
        name: low_key.to_string(),
        low_key,
        high_key,
        cut: Cut::Nothing,
    };
    let part = Part {
        id: PartId(1),
        hits: vec![hit(40, 40), hit(44, 46)],
        ..Part::default()
    };
    let Some(Action::SetPart {
        change: sound_layers::PartChange::Hits(hits),
        ..
    }) = edit::on_key(&part, 38)
    else {
        panic!("no other key");
    };
    assert_eq!(
        hits.iter().map(|hit| (hit.low_key, hit.high_key)).collect::<Vec<_>>(),
        [(38, 38), (42, 44)]
    );
    // One of them would leave the keyboard.
    assert_eq!(edit::on_key(&part, 125), None);
    assert_eq!(edit::on_key(&Part::default(), 38), None);
}

#[test]
fn a_click_low_on_a_drum_is_harder() {
    assert_eq!([-1.0, 0.0, 0.5, 1.0, 2.0].map(edit::strength), [30, 30, 79, 127, 127]);
}

#[test]
fn the_list_has_the_drums_own_sounds_first_and_finds_words() {
    let sounds = sounds();
    let kit = kit();
    let of = |name: &str| kinds_of(kit.parts.iter().find(|part| part.name == name).unwrap());
    let names = |found: Vec<&sound_layers::Sound>| found.iter().map(|sound| sound.name.clone()).collect::<Vec<_>>();
    assert_eq!(
        names(edit::listed(&sounds, Some(of("Kick")), "")),
        ["Kick Sub", "Kick 22", "Kick Left"]
    );
    // A tom's own first, then what a set of toms has.
    assert_eq!(names(edit::listed(&sounds, Some(of("Tom 1")), "")), ["Tom 10", "Tom Set"]);
    assert_eq!(names(edit::listed(&sounds, None, "oak 22")), ["Kick 22"]);
    assert_eq!(edit::listed(&sounds, None, "").len(), sounds.len());
    assert_eq!(edit::listed(&sounds, None, "nothing like it").len(), 0);
}

#[test]
fn next_and_before_go_round_the_list() {
    let sounds = sounds();
    let listed: Vec<&sound_layers::Sound> = sounds.iter().collect();
    let last = listed.len() - 1;
    let to = |at: usize, back| edit::beside(&listed, &listed[at].pack, back).map(|sound| sound.pack.as_str());
    assert_eq!(to(0, false), Some(listed[1].pack.as_str()));
    assert_eq!(to(last, false), Some(listed[0].pack.as_str()));
    assert_eq!(to(0, true), Some(listed[last].pack.as_str()));
    assert_eq!(edit::beside(&listed, "elsewhere", false), Some(listed[0]));
    assert_eq!(edit::beside(&[], "elsewhere", false), None);
}

#[test]
fn a_slider_goes_as_far_as_the_hand_and_a_tenth_of_it_with_shift() {
    let drag = Drag::Slider {
        grip: Grip::Part(KICK),
        x: 100.0,
        width: 200.0,
        from: 0.5,
    };
    assert_eq!(dragged(drag, 100.0, false), 0.5);
    assert_eq!(dragged(drag, 150.0, false), 0.75);
    assert!((dragged(drag, 150.0, true) - 0.525).abs() < 1e-9);
    assert_eq!((dragged(drag, -900.0, false), dragged(drag, 900.0, false)), (0.0, 1.0));
    assert_eq!((level_at(0.0), level_at(1.0)), (-60.0, 12.0));
    let parameter = Dial::Level.parameter();
    assert!(level_at(parameter.normalize(0.0).get()).abs() < 1e-9);
}

#[test]
fn every_dial_reaches_only_what_a_layer_takes() {
    let kit = kit();
    for dial in Dial::OF_A_LAYER {
        let parameter = dial.parameter();
        for value in [parameter.min, parameter.default, parameter.max] {
            let turned = kit
                .apply(&dial.turn_layer(LAYERS[0], value))
                .unwrap_or_else(|why| panic!("{dial:?} at {value}: {why}"));
            assert!((dial.of_layer(turned.layer(LAYERS[0]).unwrap().1) - value).abs() < 1e-3);
        }
        assert_eq!(dial.of_layer(kit.layer(LAYERS[0]).unwrap().1), parameter.default, "{dial:?}");
    }
}

#[test]
fn a_click_goes_round_what_a_pack_has() {
    let one = |name: &str, key: u8| Articulation {
        name: name.into(),
        low_key: key,
        high_key: key,
    };
    let round = |all: &[Articulation]| {
        let mut now = source("snare");
        let mut said = Vec::new();
        for _ in 0..4 {
            said.push(plays(&now, all));
            now = next_of(&now, all);
        }
        said
    };
    // Several by name: a key doesn't choose between them.
    assert_eq!(round(&[one("Center", 38), one("Rim", 40)]), ["By key", "Center", "Rim", "Center"]);
    assert_eq!(round(&[one("", 38), one("", 40)]), ["By key", "D2", "E2", "By key"]);
}

#[test]
fn the_layer_shown_is_the_chosen_one_while_it_is_there() {
    let kit = kit();
    let kick = kit.part(KICK).unwrap();
    assert_eq!(shown_layer(kick, Some(LAYERS[0])), Some(LAYERS[0]));
    assert_eq!(shown_layer(kick, Some(LayerId(999))), Some(LAYERS[1]));
    assert_eq!(shown_layer(kick, None), Some(LAYERS[1]));
    assert_eq!(shown_layer(&Part::default(), None), None);
}

#[test]
fn a_sound_is_called_what_its_file_is_and_a_key_what_the_editor_says() {
    assert_eq!(edit::sound_name(&source("Kits/Oak/Packs/Kick/Kick_22.signalpack")), "Kick 22");
    assert_eq!(edit::sound_name(&source("bare")), "bare");
    assert_eq!([0, 36, 60, 127].map(edit::key_name), ["C-1", "C2", "C4", "G9"]);
    assert_eq!(LayerSettings::default().level_db, 0.0);
}
