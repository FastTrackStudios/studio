//! Another view of a block picked while it plays (`SetBlockFace`): only what
//! it is shown through changes, so what runs is never made again. Not for a
//! block run in a chain of its own (it holds a file), not for a chain run
//! whole (layers, a macro), not for a rig's patches.

use std::sync::Mutex;

use super::studio_parts;
use crate::{Config, Engine, Output};
use effect_chains::{EffectsAction, Owner};
use effect_making::LivePatches;
use project::{Project as _, ProjectAction};
use signal::{AssetRef, Block, Chain, ChainAction, Patches, PatchesError};
use view_fixtures::live::{self, GUITAR};

const RATE: u32 = 48_000;

fn chain_action(action: ChainAction) -> ProjectAction {
    ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(GUITAR),
        action,
    })
}

/// The guitar's track running `chain`.
fn running(chain: Chain) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 128,
        ..Config::default()
    })
    .expect("the offline output always opens");
    let mut actions = live::live().project.building_actions();
    actions.push(chain_action(ChainAction::ReplaceChain { chain }));
    engine.project.execute_all(actions).expect("the fixture's project");
    render(&engine);
    engine
}

fn render(engine: &Engine) {
    let mut out = Vec::new();
    engine.render_into(u64::from(RATE) / 10, &mut out).expect("offline");
}

/// Block `block` of layer `layer` shown through a face, then its Pro again:
/// how many effects that made.
fn made_by_a_switch(engine: &Engine, layer: &str, block: &str) -> u64 {
    let before = engine.effects_made();
    for face in [Some("fts.comp.la2a-gray".to_string()), None] {
        engine
            .project
            .execute(chain_action(ChainAction::SetBlockFace {
                layer: layer.into(),
                block: block.into(),
                face,
            }))
            .expect("the block is there");
        render(engine);
    }
    engine.effects_made() - before
}

#[test]
fn a_block_holding_a_file_runs_on() {
    let dir = tempfile::tempdir().expect("a folder");
    let cabinet = dir.path().join("2x12.wav");
    std::fs::write(&cabinet, live::cabinet(RATE)).expect("written");
    let cab = Block::signal("12", "cab").asset(AssetRef::path(cabinet.display().to_string()));
    let engine = running(Chain::serial("Guitar", vec![cab]));
    assert_eq!(made_by_a_switch(&engine, "Main", "12"), 0);
}

#[test]
fn a_block_with_an_algorithm_runs_on() {
    let engine = running(Chain::serial("Guitar", vec![Block::signal("10", "comp").algorithm("la2a")]));
    assert_eq!(made_by_a_switch(&engine, "Main", "10"), 0);
}

#[test]
fn a_chain_run_whole_runs_on() {
    let mut chain = Chain::serial("Guitar", vec![Block::signal("10", "comp")]);
    // A layer's gain: the chain isn't plain, and is one effect.
    chain.lanes[0].gain_db = -3.0;
    let engine = running(chain);
    assert_eq!(made_by_a_switch(&engine, "Main", "10"), 0);
}

/// A rig's running patches, noting which were built again.
#[derive(Default)]
struct Rebuilt(Mutex<Vec<String>>);

impl LivePatches for Rebuilt {
    fn patches(&self) -> Vec<String> {
        vec!["clean".into()]
    }
    fn play(&self, _: &str) -> bool {
        true
    }
    fn play_at(&self, _: usize) -> bool {
        true
    }
    fn playing(&self) -> String {
        "clean".into()
    }
    fn set(&self, _: &str, _: &str, _: &str, _: f64) -> bool {
        true
    }
    fn bypass(&self, _: &str, _: &str, _: bool) -> bool {
        true
    }
    fn bypassed(&self, _: &str, _: &str) -> Option<bool> {
        None
    }
    fn set_notes(&self, patch: &str, layer: &str, _: &signal::Notes) -> Result<(), PatchesError> {
        self.0.lock().expect("one thread").push(format!("{patch}: notes of {layer}"));
        Ok(())
    }
    fn take_peak(&self) -> f32 {
        0.0
    }
    fn latency(&self) -> u32 {
        0
    }
    fn blocks(&self) -> u64 {
        0
    }
    fn mute_input(&self, _: bool) {}
    fn heard(&self) -> Vec<f32> {
        Vec::new()
    }
    fn replace_patch(&self, id: &str, _: &Chain) -> Result<(), PatchesError> {
        self.0.lock().expect("one thread").push(id.into());
        Ok(())
    }
}

#[test]
fn a_rigs_patch_runs_on_and_one_given_a_block_is_built_again() {
    let state = |blocks: Vec<Block>| {
        let patches = Patches {
            patches: vec![("clean".into(), Chain::serial("clean", blocks))],
            playing: "clean".into(),
        };
        serde_json::to_string(&patches).expect("plain data")
    };
    let mut faced = Block::signal("comp", "comp");
    faced.face = Some("fts.comp.la2a-gray".into());
    // What stands in for it has a view too.
    let mut fallback = Block::signal("other", "comp").asset(AssetRef::path("a.wav"));
    let was = state(vec![Block::signal("comp", "comp").fallback(fallback.clone())]);
    fallback.face = Some("fts.comp.la2a-gray".into());
    let now = state(vec![faced.clone().fallback(fallback.clone())]);
    let rig = Rebuilt::default();
    assert!(crate::rig::follow_state(&rig, Some(&was), Some(&now)));
    assert_eq!(*rig.0.lock().expect("one thread"), Vec::<String>::new());

    let more = state(vec![faced.fallback(fallback), Block::signal("eq", "eq")]);
    assert!(crate::rig::follow_state(&rig, Some(&now), Some(&more)));
    assert_eq!(*rig.0.lock().expect("one thread"), ["clean"]);
}

/// A knob turned and then undone: its value is unsaid again, and the patch is
/// built again at its default rather than left where the knob was.
#[test]
fn a_value_taken_back_is_heard() {
    let state = |block: Block| {
        let patches = Patches {
            patches: vec![("clean".into(), Chain::serial("clean", vec![block]))],
            playing: "clean".into(),
        };
        serde_json::to_string(&patches).expect("plain data")
    };
    let (was, turned) = (
        state(Block::signal("gain", "gain")),
        state(Block::signal("gain", "gain").param("gain", 12.0)),
    );
    let rig = Rebuilt::default();
    assert!(crate::rig::follow_state(&rig, Some(&was), Some(&turned)));
    assert!(rig.0.lock().expect("one thread").is_empty(), "set as it plays");
    assert!(crate::rig::follow_state(&rig, Some(&turned), Some(&was)));
    assert_eq!(*rig.0.lock().expect("one thread"), ["clean"]);
}

/// A split moved is told to the layer as it plays, with nothing built again:
/// a key held over it goes on.
#[test]
fn a_layers_notes_changed_builds_nothing() {
    let state = |notes: signal::Notes| {
        let mut chain = Chain::serial("clean", vec![Block::signal("comp", "comp")]);
        chain.lanes[0].name = "pad".into();
        chain.lanes[0].notes = notes;
        let patches = Patches {
            patches: vec![("clean".into(), chain)],
            playing: "clean".into(),
        };
        serde_json::to_string(&patches).expect("plain data")
    };
    let (was, now) = (
        state(signal::Notes::default()),
        state(signal::Notes {
            transpose: -12,
            ..signal::Notes::default()
        }),
    );
    let rig = Rebuilt::default();
    assert!(crate::rig::follow_state(&rig, Some(&was), Some(&now)));
    assert_eq!(*rig.0.lock().expect("one thread"), ["clean: notes of pad"]);
}
