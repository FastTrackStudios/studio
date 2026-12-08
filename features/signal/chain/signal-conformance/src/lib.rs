//! The preset library's promises, as tests any [`PresetLibrary`] runs:
//!
//! ```ignore
//! signal_conformance::suite!(<make one>); // Fn(Presets) -> impl PresetLibrary, those its factory's
//! ```

use signal::{Block, BlockPreset, Chain, Owner, PresetAction, PresetId, PresetLibrary, Presets, SignalError};

fn chain() -> Chain {
    let mut gate = Block::signal("rescue.gate", "gate");
    gate.params.insert("threshold".into(), -30.0);
    let mut eq = Block::signal("tone.eq", "eq");
    eq.params.insert("gain".into(), 3.0);
    Chain::serial("Kick", vec![gate, eq])
}

/// The factory's presets every promise's library is made with.
fn factory() -> Presets {
    let mut gate = Block::signal("gate", "gate");
    gate.params.insert("threshold".into(), -42.0);
    Presets {
        blocks: vec![BlockPreset {
            id: PresetId::new("factory.gate"),
            name: "Tight gate".into(),
            block: gate,
        }],
        ..Presets::default()
    }
}

const OWNER: Owner = Owner::Master;

fn param(chain: &Chain, block: &str, name: &str) -> f64 {
    chain
        .layer("Main")
        .and_then(|l| l.block(block))
        .map(|b| b.params[name])
        .expect("the block")
}

/// A block saved from one chain loads into another's block.
pub fn a_saved_block_loads_into_another_chain<L: PresetLibrary>(new: impl Fn(Presets) -> L) {
    let library = new(factory());
    let from = chain();
    library
        .apply(
            from.clone(),
            PresetAction::SaveBlockPreset {
                id: PresetId::new("mine.eq"),
                name: "Bright".into(),
                owner: OWNER,
                layer: "Main".into(),
                block: "tone.eq".into(),
            },
        )
        .expect("saved");
    assert!(library.presets().blocks.iter().any(|p| p.id.0 == "mine.eq" && p.name == "Bright"));
    let mut other = chain();
    for block in other
        .lanes
        .iter_mut()
        .flat_map(|layer| layer.blocks.iter_mut())
        .filter(|b| b.id == "tone.eq")
    {
        block.params.insert("gain".into(), -6.0);
    }
    let loaded = library
        .apply(
            other,
            PresetAction::LoadBlockPreset {
                id: PresetId::new("mine.eq"),
                owner: OWNER,
                layer: "Main".into(),
                block: "tone.eq".into(),
            },
        )
        .expect("loaded");
    assert_eq!(param(&loaded, "tone.eq", "gain"), 3.0);
}

/// A whole chain saved and loaded is the chain it was.
pub fn a_chain_round_trips<L: PresetLibrary>(new: impl Fn(Presets) -> L) {
    let library = new(factory());
    library
        .apply(
            chain(),
            PresetAction::SaveChainPreset {
                id: PresetId::new("mine.kick"),
                name: "Kick".into(),
                owner: OWNER,
            },
        )
        .expect("saved");
    let loaded = library
        .apply(
            Chain::serial("Empty", Vec::new()),
            PresetAction::LoadChainPreset {
                id: PresetId::new("mine.kick"),
                owner: OWNER,
            },
        )
        .expect("loaded");
    assert_eq!(loaded, chain());
}

/// The factory's presets are there and load, and are never renamed,
/// deleted, or saved over.
pub fn the_factory_is_read_only<L: PresetLibrary>(new: impl Fn(Presets) -> L) {
    let library = new(factory());
    assert!(library.is_factory(PresetId::new("factory.gate")));
    let loaded = library
        .apply(
            chain(),
            PresetAction::LoadBlockPreset {
                id: PresetId::new("factory.gate"),
                owner: OWNER,
                layer: "Main".into(),
                block: "rescue.gate".into(),
            },
        )
        .expect("a factory preset loads");
    assert_eq!(param(&loaded, "rescue.gate", "threshold"), -42.0);
    let id = || PresetId::new("factory.gate");
    assert_eq!(
        library.apply(
            chain(),
            PresetAction::RenamePreset {
                id: id(),
                name: "Mine".into()
            }
        ),
        Err(SignalError::FactoryPreset { id: "factory.gate".into() })
    );
    assert_eq!(
        library.apply(chain(), PresetAction::DeletePreset { id: id() }),
        Err(SignalError::FactoryPreset { id: "factory.gate".into() })
    );
    let over = PresetAction::SaveBlockPreset {
        id: id(),
        name: "Mine".into(),
        owner: OWNER,
        layer: "Main".into(),
        block: "tone.eq".into(),
    };
    assert_eq!(
        library.apply(chain(), over),
        Err(SignalError::PresetExists { id: "factory.gate".into() })
    );
}

/// A user's preset is renamed and deleted; one not there is refused.
pub fn a_users_preset_is_renamed_and_deleted<L: PresetLibrary>(new: impl Fn(Presets) -> L) {
    let library = new(factory());
    library
        .apply(
            chain(),
            PresetAction::SaveLayerPreset {
                id: PresetId::new("mine.main"),
                name: "Main".into(),
                owner: OWNER,
                layer: "Main".into(),
            },
        )
        .expect("saved");
    library
        .apply(
            chain(),
            PresetAction::RenamePreset {
                id: PresetId::new("mine.main"),
                name: "Kick main".into(),
            },
        )
        .expect("renamed");
    assert_eq!(
        library
            .presets()
            .layers
            .iter()
            .find(|p| p.id.0 == "mine.main")
            .map(|p| p.name.as_str()),
        Some("Kick main")
    );
    library
        .apply(
            chain(),
            PresetAction::DeletePreset {
                id: PresetId::new("mine.main"),
            },
        )
        .expect("deleted");
    assert!(library.presets().layers.is_empty());
    assert_eq!(
        library.apply(
            chain(),
            PresetAction::DeletePreset {
                id: PresetId::new("mine.main")
            }
        ),
        Err(SignalError::NoSuchPreset { id: "mine.main".into() })
    );
    assert!(!library.is_factory(PresetId::new("mine.main")));
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The preset library's promises (`signal-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_saved_block_loads_into_another_chain() {
                $crate::a_saved_block_loads_into_another_chain($new);
            }

            #[test]
            fn a_chain_round_trips() {
                $crate::a_chain_round_trips($new);
            }

            #[test]
            fn the_factory_is_read_only() {
                $crate::the_factory_is_read_only($new);
            }

            #[test]
            fn a_users_preset_is_renamed_and_deleted() {
                $crate::a_users_preset_is_renamed_and_deleted($new);
            }
        }
    };
}
