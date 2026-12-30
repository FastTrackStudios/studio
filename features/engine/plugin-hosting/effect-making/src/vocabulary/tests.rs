use std::{path::PathBuf, sync::Arc};

use effect_chains::{EffectsAction, OwnedChain, Owner};
use parameters::{Parameter, Unit};
use project_graph::Takes;
use signal::{MacroMode, MacroTarget, PluginFormat, PluginRef};

use super::*;
use crate::{BuiltInsRef, Hosting, Made, Making, Rendering, Unmade};

/// An app with a reverb (`mix`, `decay`), an EQ of 24 bands, a guide with
/// no parameters; and in a chain a cabinet and the EQ's old names.
struct Few;

thread_local! {
    /// How often [`Few`] was asked for a kind's parameters.
    static ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl BuiltIns for Few {
    fn names(&self) -> Vec<&'static str> {
        vec!["reverb", "eq", "comp", "delay", "sampler"]
    }
    fn parameters(&self, name: &str) -> Option<Arc<Vec<Parameter>>> {
        ASKED.set(ASKED.get() + 1);
        let named = |ids: Vec<String>| {
            Some(Arc::new(
                ids.into_iter()
                    .map(|id| Parameter::new(id.as_str(), id.as_str(), Unit::Number { decimals: 1 }, 0.0, 1.0, 0.0))
                    .collect(),
            ))
        };
        match name {
            "reverb" => named(vec!["mix".into(), "decay".into(), "pre_delay".into()]),
            "eq" => named(
                (1..=24)
                    .flat_map(|band| [format!("freq_{band}"), format!("gain_{band}")])
                    .chain(["output".into()])
                    .collect(),
            ),
            "comp" | "delay" | "sampler" => named(vec!["mix".into()]),
            _ => None,
        }
    }
    fn takes(&self, name: &str) -> Option<Takes> {
        matches!(name, "reverb" | "eq" | "guide").then_some(Takes::Audio)
    }
    fn chain_names(&self) -> Vec<&'static str> {
        vec!["eq", "reverb", "cab"]
    }
    fn chain_parameters(&self, name: &str, algorithm: Option<&str>) -> Option<Vec<&'static str>> {
        match (name, algorithm) {
            ("cab" | "gain", _) => Some(vec!["level"]),
            ("reverb", Some("plate")) => Some(vec!["damping"]),
            ("reverb", None) => Some(vec!["mix", "size"]),
            _ => None,
        }
    }
    fn chain_numbered(&self, chain: &Chain) -> Option<usize> {
        // Two of the instance's own, and one a block.
        Some(2 + chain.lanes.iter().map(|layer| layer.blocks.len()).sum::<usize>())
    }
    fn reads_old(&self, name: &str, _: Option<&str>, key: &str) -> bool {
        name == "eq" && key == "band.1.gain"
    }
    fn midi_out(&self, _: &str) -> bool {
        false
    }
    fn key_in(&self, _: &str) -> bool {
        false
    }
    fn make(&self, name: &str, _: &Block, _: Making) -> Result<Made, Unmade> {
        Err(Unmade::NoSuchBuiltIn { id: name.into() })
    }
    fn host(&self, _: Vec<PathBuf>, _: Rendering) -> Option<Hosting> {
        None
    }
    fn chain(&self, _: &Chain, _: Making) -> Result<Made, String> {
        Err(String::new())
    }
    fn patches(&self, _: &signal::Patches, _: Making, _: crate::MakeBlock) -> Result<crate::MadePatches, signal::PatchesError> {
        Err(signal::PatchesError::NoPatches)
    }
}

fn holds(block: &Block) -> Holds {
    let state = block.state.as_deref();
    match (state.and_then(patches_from), state.and_then(|state| state.strip_prefix("chain:"))) {
        (Some(patches), _) => Holds::Patches(patches.patches),
        (None, Some(kind)) => Holds::Chain(Chain::serial("one", vec![Block::signal("one", kind)])),
        (None, None) => Holds::Nothing,
    }
}

/// A rig of one patch, its state "patch:<kind>:<parameter>", and ":<value>".
fn patches_from(state: &str) -> Option<signal::Patches> {
    let (kind, parameter) = state.strip_prefix("patch:")?.split_once(':')?;
    let (parameter, value) = parameter.split_once(':').unwrap_or((parameter, "0.5"));
    let block = Block::signal("one", kind).param(parameter, value.parse().ok()?);
    Some(signal::Patches {
        patches: vec![("clean".into(), Chain::serial("clean", vec![block]))],
        playing: "clean".into(),
    })
}

fn check_with(built_ins: BuiltInsRef, chains: &EffectChains, action: ChainAction) -> Result<(), EffectsError> {
    let vocabulary = Vocabulary {
        built_ins: built_ins.as_ref(),
        own: &["signal", "gain"],
        hosted: &|name| name == "hosts-own",
        holds: &holds,
    };
    vocabulary.check(
        chains,
        &EffectsAction {
            owner: Owner::Master,
            action,
        },
    )
}

fn check(chains: &EffectChains, action: ChainAction) -> Result<(), EffectsError> {
    check_with(Arc::new(Few), chains, action)
}

fn add(block: Block) -> ChainAction {
    ChainAction::AddBlock {
        layer: "Main".into(),
        block,
        at: None,
    }
}

fn set(block: &str, parameter: &str) -> ChainAction {
    ChainAction::SetBlockParameter {
        layer: "Main".into(),
        block: block.into(),
        parameter: parameter.into(),
        value: 0.5,
    }
}

/// The master with `blocks`, as a session opened holds them.
fn holding(blocks: Vec<Block>) -> EffectChains {
    EffectChains::from_parts(
        [OwnedChain {
            owner: Owner::Master,
            chain: Chain::serial("master", blocks),
        }],
        |_| true,
    )
}

fn words(refused: Result<(), EffectsError>) -> String {
    refused.expect_err("refused").to_string()
}

#[test]
fn an_unknown_kind_is_refused_naming_the_nearest_there_are() {
    let none = EffectChains::default();
    let refused = check(&none, add(Block::signal("1", "reverbb")));
    let Err(EffectsError::Signal(SignalError::NoSuchEffect { block, kind, nearest })) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        (block.as_str(), kind.as_str(), nearest.as_slice()),
        ("1", "reverbb", ["reverb".to_owned()].as_slice())
    );
    assert!(words(refused).contains("no effect reverbb"));
    assert!(
        words(check(&none, add(Block::signal("1", "compressor")))).ends_with("there is comp"),
        "a kind within the word"
    );
    // Nothing near it: every kind there is.
    assert!(
        words(check(&none, add(Block::signal("1", "flanger-9000"))))
            .ends_with("there is cab, comp, delay, eq, gain, reverb, sampler, signal")
    );
    for there in ["reverb", "cab", "signal", "gain", "guide", "hosts-own"] {
        assert_eq!(check(&none, add(Block::signal("1", there))), Ok(()), "{there}");
    }
}

#[test]
fn an_unknown_parameter_is_refused_naming_the_ones_there_are() {
    let chains = holding(vec![Block::signal("1", "reverb"), Block::signal("2", "eq")]);
    let refused = check(&chains, set("1", "decya"));
    let Err(EffectsError::Signal(SignalError::UnknownParameter { nearest, has, .. })) = &refused else {
        panic!("{refused:?}")
    };
    assert_eq!(
        (&**nearest, &**has),
        (
            ["decay".to_owned()].as_slice(),
            ["mix", "decay", "pre_delay", "size"].map(String::from).as_slice()
        )
    );
    assert_eq!(
        words(refused),
        "reverb has no parameter decya (block 1), did you mean decay?; it has mix, decay, pre_delay, size"
    );
    // An EQ's hundreds, each family once.
    assert!(words(check(&chains, set("2", "fre"))).ends_with("it has freq_1…freq_24, gain_1…gain_24, output"));
    // By name, by number, in its chain form, by an old name still read.
    for (block, there) in [("1", "mix"), ("1", "2"), ("1", "size"), ("2", "freq_24"), ("2", "band.1.gain")] {
        assert_eq!(check(&chains, set(block, there)), Ok(()), "{block} {there}");
    }
    assert!(check(&chains, set("1", "3")).is_err(), "past the last by number");
    // A block that isn't there is the chain's own to refuse.
    assert_eq!(check(&chains, set("9", "decya")), Ok(()));
    let edit = |name: &str| ChainAction::EditBlock {
        layer: "Main".into(),
        block: "1".into(),
        changes: vec![("mix".into(), 0.1), (name.into(), 0.1)],
        editor: None,
    };
    assert_eq!(check(&chains, edit("decay")), Ok(()));
    assert!(check(&chains, edit("decya")).is_err());
    let knob = |param: &str| ChainAction::AssignMacro {
        name: "Space".into(),
        target: MacroTarget {
            lane: "Main".into(),
            block: "1".into(),
            param: param.into(),
            mode: MacroMode::Set,
            min: 0.0,
            max: 1.0,
            ..Default::default()
        },
    };
    assert_eq!(check(&chains, knob("decay")), Ok(()));
    assert!(check(&chains, knob("decya")).is_err());
}

#[test]
fn a_block_brings_its_parameters_its_fallback_and_its_patches_to_the_check() {
    let none = EffectChains::default();
    assert!(check(&none, add(Block::signal("1", "reverb").param("decya", 0.5))).is_err());
    assert_eq!(check(&none, add(Block::signal("1", "reverb").param("decay", 0.5))), Ok(()));
    assert!(check(&none, add(Block::signal("1", "reverb").fallback(Block::signal("1", "nope")))).is_err());
    let rig = |state: &str| {
        let mut block = Block::signal("7", "signal");
        block.state = Some(state.into());
        block
    };
    assert_eq!(check(&none, add(rig("patch:reverb:mix"))), Ok(()));
    assert!(words(check(&none, add(rig("patch:reverbb:mix")))).contains("(block 7/clean/one)"));
    assert!(words(check(&none, add(rig("patch:reverb:mx")))).contains("no parameter mx (block 7/clean/one)"));
    // The rig's one value of its own is its patch.
    let chains = holding(vec![rig("patch:reverb:mix")]);
    assert_eq!(check(&chains, set("7", "patch")), Ok(()));
    assert!(check(&chains, set("7", "mix")).is_err());
    let state = |state: &str| ChainAction::SetBlockState {
        layer: "Main".into(),
        block: "7".into(),
        state: Some(state.into()),
    };
    assert_eq!(check(&chains, state("patch:reverb:decay")), Ok(()));
    assert!(check(&chains, state("patch:reverb:mx")).is_err());
}

#[test]
fn an_algorithms_parameters_are_its_own_and_one_not_here_cant_be_judged() {
    let none = EffectChains::default();
    let plate = |parameter: &str| add(Block::signal("1", "reverb").algorithm("plate").param(parameter, 0.5));
    assert_eq!(check(&none, plate("damping")), Ok(()));
    assert!(words(check(&none, plate("size"))).ends_with("it has damping"));
    assert_eq!(
        check(
            &none,
            add(Block::signal("1", "reverb").algorithm("downloaded").param("anything", 0.5))
        ),
        Ok(())
    );
}

#[test]
fn a_plug_in_this_machine_lacks_is_never_refused_nor_are_its_parameters() {
    let kind = BlockKind::Plugin(PluginRef {
        format: PluginFormat::Vst3,
        id: "no-such-plugin".into(),
        name: "Ghost Amp".into(),
        version: None,
    });
    let ghost = Block::new("1", kind).param("Drive", 0.5).param("12", 0.5);
    assert_eq!(check(&EffectChains::default(), add(ghost.clone())), Ok(()));
    assert_eq!(check(&holding(vec![ghost]), set("1", "Anything")), Ok(()));
}

#[test]
fn what_a_chain_holds_already_stays_when_its_written_again() {
    let old = vec![
        Block::signal("1", "flanger-9000").param("rate", 0.5),
        Block::signal("2", "reverb").param("decya", 0.5),
    ];
    let chains = holding(old.clone());
    let replace = |blocks: Vec<Block>| ChainAction::ReplaceChain {
        chain: Chain::serial("master", blocks),
    };
    assert_eq!(check(&chains, replace(old.clone())), Ok(()), "read, changed elsewhere and put back");
    let mut more = old.clone();
    more[1] = more[1].clone().param("mxi", 0.5);
    assert!(
        words(check(&chains, replace(more))).contains("no parameter mxi"),
        "what's new in it is checked"
    );
    assert!(
        check(&chains, replace(vec![Block::signal("3", "flanger-9000")])).is_err(),
        "under another id it's new"
    );
    // Everything else about the old blocks is theirs to change.
    let bypass = ChainAction::BypassBlock {
        layer: "Main".into(),
        block: "1".into(),
        bypass: true,
    };
    assert_eq!(check(&chains, bypass), Ok(()));
    // A value set on a kind nothing here makes does nothing: said so.
    assert!(words(check(&chains, set("1", "rate"))).contains("no effect flanger-9000"));
}

#[test]
fn an_app_with_no_effects_of_its_own_judges_nothing() {
    assert_eq!(
        check_with(
            Arc::new(crate::NoBuiltIns),
            &EffectChains::default(),
            add(Block::signal("1", "reverbb"))
        ),
        Ok(())
    );
}

#[test]
fn the_engines_own_take_what_their_state_gives_them_by_name_and_by_number() {
    let own = |kind: &str, state: Option<&str>| {
        let mut block = Block::signal("7", kind);
        block.state = state.map(Into::into);
        holding(vec![block])
    };
    // A rig has its patch, and nothing else.
    let rig = own("signal", Some("patch:reverb:mix"));
    for there in ["patch", "0"] {
        assert_eq!(check(&rig, set("7", there)), Ok(()), "{there}");
    }
    for not in ["1", "999", "mix"] {
        assert!(words(check(&rig, set("7", not))).ends_with("it has patch"), "{not}");
    }
    // One chain has as many as it runs, none by name: no patch to pick.
    let chain = own("signal", Some("chain:reverb"));
    assert_eq!(check(&chain, set("7", "2")), Ok(()));
    for not in ["3", "patch"] {
        assert!(words(check(&chain, set("7", not))).ends_with("it has none by name"), "{not}");
    }
    // A block that stands alone runs in a chain of it; one that holds nothing has nothing.
    let gain = own("gain", None);
    assert_eq!((check(&gain, set("7", "level")), check(&gain, set("7", "2"))), (Ok(()), Ok(())));
    assert!(check(&gain, set("7", "3")).is_err());
    assert!(check(&own("signal", None), set("7", "0")).is_err());
}

#[test]
fn what_an_old_chain_holds_is_asked_again_once_it_is_changed() {
    let odd = Block::signal("1", "flanger-9000").param("rate", 0.5);
    let old = vec![odd.clone(), Block::signal("2", "reverb").param("decya", 0.5)];
    let chains = holding(old.clone());
    let replace = |blocks: Vec<Block>| ChainAction::ReplaceChain {
        chain: Chain::serial("master", blocks),
    };
    let turned = Block::signal("2", "reverb").param("decya", 0.8);
    assert!(
        words(check(&chains, replace(vec![odd.clone(), turned]))).contains("no parameter decya"),
        "its value moved"
    );
    let more = odd.param("depth", 0.5);
    assert!(
        words(check(&chains, replace(vec![more, old[1].clone()]))).contains("no effect flanger-9000"),
        "one more on a kind nobody makes"
    );
    // On another algorithm the same name is asked of that one.
    let plate = Block::signal("2", "reverb").param("mix", 0.5);
    let chains = holding(vec![plate.clone()]);
    assert!(words(check(&chains, replace(vec![plate.algorithm("plate")]))).ends_with("it has damping"));
    // In a rig's patch the same way.
    let rig = |state: &str| {
        let mut block = Block::signal("7", "signal");
        block.state = Some(state.into());
        block
    };
    let chains = holding(vec![rig("patch:reverb:mx")]);
    let state = |state: &str| ChainAction::SetBlockState {
        layer: "Main".into(),
        block: "7".into(),
        state: Some(state.into()),
    };
    assert_eq!(check(&chains, state("patch:reverb:mx")), Ok(()), "as it was");
    assert!(check(&chains, state("patch:reverb:mx:0.8")).is_err(), "its value moved");
}

#[test]
fn a_macros_target_is_asked_again_when_another_block_is_in_its_place() {
    let moving = |kind: &str, param: &str| {
        let mut chain = Chain::serial("master", vec![Block::signal("1", kind)]);
        chain.macros.push(signal::Macro {
            name: "Space".into(),
            targets: vec![MacroTarget {
                lane: "Main".into(),
                block: "1".into(),
                param: param.into(),
                mode: MacroMode::Set,
                min: 0.0,
                max: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        });
        chain
    };
    let holding = |chain: Chain| {
        EffectChains::from_parts(
            [OwnedChain {
                owner: Owner::Master,
                chain,
            }],
            |_| true,
        )
    };
    let replace = |chain: Chain| ChainAction::ReplaceChain { chain };
    let chains = holding(moving("reverb", "decay"));
    assert_eq!(check(&chains, replace(moving("reverb", "decay"))), Ok(()));
    assert!(words(check(&chains, replace(moving("eq", "decay")))).contains("eq has no parameter decay"));
    // An old one's is kept with its block.
    let old = holding(moving("reverb", "decya"));
    assert_eq!(check(&old, replace(moving("reverb", "decya"))), Ok(()));
}

/// A song opened asks this of each of its effects, an EQ with a value for
/// everything it has: worked out again for each value, that was seconds.
#[test]
fn what_an_effect_doesnt_read_is_worked_out_once_for_all_its_values() {
    let vocabulary = Vocabulary {
        built_ins: &Few,
        own: &[],
        hosted: &|_| false,
        holds: &holds,
    };
    let mut eq = Block::signal("eq-1", "eq").param("band.1.gain", 1.0).param("frequency", 0.5);
    for band in 1..=24 {
        eq = eq.param(format!("freq_{band}"), 0.5).param(format!("gain_{band}"), 0.5);
    }
    ASKED.set(0);
    let unread = vocabulary.unread(&eq);
    assert_eq!(ASKED.get(), 1);
    // One an older version wrote is read; one nobody has is said.
    assert_eq!(unread.len(), 1);
    assert!(unread[0].to_string().contains("frequency"), "{}", unread[0]);
}

#[test]
fn only_a_hit_sampler_takes_pad_timing() {
    let mut kit = Block::signal("1", "sampler");
    kit.key = Some("hits:1".into());
    let chains = holding(vec![kit.clone(), Block::signal("2", "sampler"), Block::signal("3", "eq")]);
    assert_eq!(check(&chains, set("1", "align_ms_36")), Ok(()));
    assert_eq!(check(&EffectChains::default(), add(kit.param("align_ms_38", -0.4))), Ok(()));
    for (id, key) in [
        ("1", "align_ms_256"),
        ("1", "align_ms_x"),
        ("2", "align_ms_36"),
        ("3", "align_ms_36"),
    ] {
        assert!(matches!(
            check(&chains, set(id, key)),
            Err(EffectsError::Signal(SignalError::UnknownParameter { .. }))
        ));
    }
}
