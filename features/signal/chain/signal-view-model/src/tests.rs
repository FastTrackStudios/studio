use effect_chains::{EffectChains, Owner};
use face_form::FormFactor;
use parameters::{Parameter, ParameterId, Unit};
use track::TrackId;

use super::{edit, *};

const GUITAR: Owner = Owner::Track(TrackId(1));

fn knob(id: &str, default: f64) -> Parameter {
    Parameter::new(ParameterId::Name(id.into()), id, Unit::Number { decimals: 2 }, 0.0, 1.0, default)
}

fn catalog() -> Catalog {
    let processor = |id: &str, name: &str, hosted: bool, parameters: Vec<Parameter>| Processor {
        id: id.into(),
        name: name.into(),
        hosted,
        parameters,
    };
    Catalog {
        processors: vec![
            processor("fts:drive", "drive", false, vec![knob("drive", 0.5), knob("tone", 0.5)]),
            processor("fts:amp-sim", "amp-sim", false, vec![knob("gain", 0.4)]),
            processor("fts:reverb", "reverb", false, vec![knob("mix", 0.3)]),
            processor("clap:com.example.verb", "Example Verb", true, vec![knob("size", 0.5)]),
        ],
    }
}

/// The reverb has a face of its own as a 2U rack and a pedal; nothing else has one.
fn own_face(processor: &str, _: &str, form: FormFactor) -> bool {
    processor == "fts:reverb" && matches!(form, FormFactor::Rack { units: 2 } | FormFactor::Pedal)
}

fn run(chains: EffectChains, edit: Option<SignalEdit>) -> EffectChains {
    let Some(SignalEdit::Effects(action)) = edit else {
        panic!("an effects edit")
    };
    chains.apply(&action, |_| true).unwrap_or_else(|why| panic!("{why:?}"))
}

/// A guitar chain on track 1: drive → amp → reverb in its first layer.
fn guitar() -> EffectChains {
    let catalog = catalog();
    let mut chains = EffectChains::default();
    for id in ["fts:drive", "fts:amp-sim", "fts:reverb"] {
        let layer = chains
            .chain(GUITAR)
            .and_then(|chain| chain.lanes.first())
            .map_or_else(|| "Main".to_owned(), |layer| layer.name.clone());
        let added = edit::add_block(next_block_id(&chains), GUITAR, &layer, catalog.get(id).unwrap(), None);
        chains = run(chains, added);
    }
    chains
}

fn view(chains: &EffectChains, form: FormFactor) -> ChainView {
    chain_view(chains.chain(GUITAR).expect("the chain"), GUITAR, &own_face, &catalog(), form)
}

#[test]
fn a_chain_is_drawn_as_lanes_of_blocks_each_with_its_face_and_values() {
    let chains = guitar();
    let shown = view(&chains, FormFactor::Pedal);
    let [layer] = &shown.layers[..] else { panic!("{shown:?}") };
    let blocks: Vec<(&str, &str, FaceChoice)> = layer
        .blocks()
        .map(|block| (block.id.as_str(), block.processor.as_str(), block.face))
        .collect();
    assert_eq!(
        blocks,
        [
            ("1", "fts:drive", FaceChoice::Generic),
            ("2", "fts:amp-sim", FaceChoice::Generic),
            ("3", "fts:reverb", FaceChoice::Own)
        ]
    );
    assert_eq!(
        layer.blocks().next().unwrap().values,
        [0.5, 0.5],
        "defaults where the block sets nothing"
    );
    assert!(!layer.form_set && layer.form == FormFactor::Pedal, "the view's form");
    // The same chain in a mixer strip: the strip form; the reverb has no
    // strip face of its own.
    assert!(
        view(&chains, FormFactor::Lane).layers[0]
            .blocks()
            .all(|block| block.face == FaceChoice::Generic && block.form == FormFactor::Lane)
    );
}

#[test]
fn every_gesture_is_its_named_action_and_the_chain_after_is_what_it_says() {
    let chains = guitar();
    let layer = view(&chains, FormFactor::Pedal).layers[0].name.clone();
    // A face's control dragged: the parameter by its id.
    let chains = run(
        chains,
        Some(edit::set_parameter(GUITAR, &layer, "1", &ParameterId::Name("drive".into()), 0.8)),
    );
    assert_eq!(view(&chains, FormFactor::Pedal).block(&layer, "1").unwrap().values, [0.8, 0.5]);
    // Bypass, wet, move to the front, replace with the hosted verb.
    let chains = run(chains, Some(edit::bypass_block(GUITAR, &layer, "2", true)));
    let chains = run(chains, Some(edit::set_wet(GUITAR, &layer, "3", 0.25)));
    let chains = run(chains, Some(edit::move_block(GUITAR, &layer, "3", &layer, 0)));
    let chains = run(
        chains,
        edit::replace_block(GUITAR, &layer, "3", catalog().get("clap:com.example.verb").unwrap()),
    );
    let shown = view(&chains, FormFactor::Pedal);
    let blocks: Vec<(&str, &str, bool, f64)> = shown.layers[0]
        .blocks()
        .map(|block| (block.id.as_str(), block.processor.as_str(), block.bypass, block.wet))
        .collect();
    assert_eq!(
        blocks,
        [
            ("3", "clap:com.example.verb", false, 0.25),
            ("1", "fts:drive", false, 1.0),
            ("2", "fts:amp-sim", true, 1.0)
        ]
    );
    // A second layer, the amp dragged into it, shown as a rack.
    let chains = run(chains, Some(edit::add_layer(GUITAR, "Rack")));
    let chains = run(chains, Some(edit::move_block(GUITAR, &layer, "2", "Rack", 0)));
    let chains = run(
        chains,
        Some(edit::set_layer_form(GUITAR, "Rack", Some(FormFactor::Rack { units: 2 }))),
    );
    let shown = view(&chains, FormFactor::Pedal);
    assert_eq!(
        (shown.layers[1].form, shown.layers[1].form_set),
        (FormFactor::Rack { units: 2 }, true)
    );
    assert_eq!(shown.layers[1].blocks().map(|block| block.id.as_str()).collect::<Vec<_>>(), ["2"]);
    // A module of the first layer's two blocks; a macro on the drive.
    let chains = run(chains, Some(edit::add_module(GUITAR, &layer, "front", "Front end", &["3", "1"])));
    let chains = run(chains, Some(edit::add_macro(GUITAR, "Push")));
    let chains = run(
        chains,
        Some(edit::assign_macro(
            GUITAR,
            "Push",
            &layer,
            "1",
            &ParameterId::Name("drive".into()),
            (0.0, 1.0),
        )),
    );
    let shown = view(&chains, FormFactor::Pedal);
    assert_eq!(
        shown.layers[0].groups[0].module.as_ref().map(|module| module.name.as_str()),
        Some("Front end")
    );
    assert_eq!(shown.block(&layer, "1").unwrap().macros, ["Push"]);
    assert_eq!((shown.macros[0].name.as_str(), shown.macros[0].targets), ("Push", 1));
    // Removing goes.
    let chains = run(chains, Some(edit::remove_block(GUITAR, "Rack", "2")));
    assert!(view(&chains, FormFactor::Pedal).block("Rack", "2").is_none());
}

#[test]
fn a_new_block_takes_the_next_id_in_the_project_and_presets_name_their_level() {
    let chains = guitar();
    assert_eq!(next_block_id(&chains), "4");
    let Some(SignalEdit::Effects(added)) = edit::add_block(
        next_block_id(&chains),
        Owner::Master,
        "Main",
        catalog().get("fts:reverb").unwrap(),
        Some(0),
    ) else {
        panic!()
    };
    assert!(matches!(added.action, signal::ChainAction::AddBlock { ref block, at: Some(0), .. } if block.id == "4"));
    let saved = edit::save_preset(
        GUITAR,
        edit::PresetLevel::Block {
            layer: "Main".into(),
            block: "3".into(),
        },
        "p1",
        "Big room",
    );
    assert!(
        matches!(saved, SignalEdit::Presets(signal::PresetAction::SaveBlockPreset { owner: signal::Owner::Track(1), ref name, .. }) if name == "Big room")
    );
    let loaded = edit::load_preset(GUITAR, edit::PresetLevel::Chain, "p2");
    assert!(matches!(
        loaded,
        SignalEdit::Presets(signal::PresetAction::LoadChainPreset {
            owner: signal::Owner::Track(1),
            ..
        })
    ));
}

#[test]
fn a_hosted_plug_ins_block_opens_its_editor_by_its_slot_and_a_built_in_has_none() {
    let mut chains = guitar();
    let verb = edit::add_block(
        next_block_id(&chains),
        GUITAR,
        "Main",
        catalog().get("clap:com.example.verb").unwrap(),
        None,
    );
    chains = run(chains, verb);
    let shown = view(&chains, FormFactor::Pedal);
    let opens: Vec<(String, Option<SignalEdit>)> = shown.layers[0]
        .blocks()
        .map(|block| (block.id.clone(), edit::open_editor(block)))
        .collect();
    assert_eq!(
        opens,
        [
            ("1".to_owned(), None),
            ("2".to_owned(), None),
            ("3".to_owned(), None),
            (
                "4".to_owned(),
                Some(SignalEdit::Plugin(plugin_host::PluginQuery::OpenEditor { slot: 4 }))
            ),
        ]
    );
}

/// A and B are one block's settings, each put back whole over the other.
#[test]
fn a_blocks_other_setting_is_put_back_whole() {
    let chains = guitar();
    let set = |chains: EffectChains, id: &str, value: f64| {
        run(
            chains,
            Some(edit::set_parameter(GUITAR, "Main", "1", &ParameterId::Name(id.into()), value)),
        )
    };
    let a = set(chains, "drive", 0.9);
    let b = run(
        set(set(a.clone(), "drive", 0.1), "tone", 0.8),
        Some(edit::set_wet(GUITAR, "Main", "1", 0.5)),
    );
    let block = |chains: &EffectChains| chains.block(1).expect("there").2.clone();
    assert_eq!(edit::restore(GUITAR, "Main", &block(&a), &block(&a)), None);
    let on = |action| effect_chains::EffectsAction { owner: GUITAR, action };
    let c = [
        signal::ChainAction::SetBlockAsset {
            layer: "Main".into(),
            block: "1".into(),
            asset: Some(signal::AssetRef::path("ir.wav")),
        },
        signal::ChainAction::SetBlockAlgorithm {
            layer: "Main".into(),
            block: "1".into(),
            algorithm: Some("ssl".into()),
        },
        signal::ChainAction::SetBlockText {
            layer: "Main".into(),
            block: "1".into(),
            key: "name_3".into(),
            text: Some("Mud".into()),
        },
    ];
    let c = c
        .into_iter()
        .fold(a.clone(), |chains, action| chains.apply(&on(action), |_| true).expect("allowed"));
    for (now, then) in [(&b, &a), (&a, &b), (&a, &c), (&c, &a)] {
        let Some(SignalEdit::Together(actions)) = edit::restore(GUITAR, "Main", &block(now), &block(then)) else {
            panic!("a step")
        };
        let back = actions
            .iter()
            .fold(now.clone(), |chains, action| chains.apply(action, |_| true).expect("allowed"));
        assert_eq!(block(&back), block(then));
    }
    let loaded = run(a.clone(), Some(edit::set_state(GUITAR, "Main", "1", Some("kept".into()))));
    let Some(SignalEdit::Together(actions)) = edit::restore(GUITAR, "Main", &block(&loaded), &block(&a)) else {
        panic!("a step")
    };
    let back = actions
        .iter()
        .fold(loaded, |chains, action| chains.apply(action, |_| true).expect("allowed"));
    assert_eq!(block(&back), block(&a), "a state too");
}
