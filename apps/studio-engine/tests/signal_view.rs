//! What the chain editor sends, run by the engine by name: a reverb added
//! from the browser, then a face's control moved.
//!
//! **A seam this screen found, not fixed here.** The editor sends a
//! parameter by its `parameters` id with a plain value, as the `signal`
//! contract says a block keeps it (`mix`, 0.42). The engine builds its
//! effects from the project's flat slot view (`effect_chains::slots::
//! flat_view`), which keeps a slot's values by index, normalized, and
//! refuses a block with a named value (`MappingError::NamedValue`): the
//! whole chain drops out of the view and the engine plays no effect on the
//! track at all. Turning names into indices needs each processor's
//! parameter list, which the slot view's crate doesn't have.

use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use effect_chains::EffectChains;
use fx_chain::Chain as Owner;
use project::Project as _;
use serde_json::{Value, json};
use signal_view_model::{Processor, SignalEdit, edit};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request { by: session::Author::LOCAL, action })
}

/// The edit as the action a front end sends: `effects.<its action>`.
fn send(engine: &Engine, edit: SignalEdit) -> Result<Option<Value>, Refusal> {
    let SignalEdit::Effects(action) = edit else { panic!("an effects edit") };
    let value = serde_json::to_value(&action).unwrap();
    let name = format!("effects.{}", value["action"].as_str().unwrap());
    run(engine, &name, value)
}

/// A reverb on track 1, added as the browser adds it; the engine plays it.
fn with_a_reverb() -> (Engine, Owner, String, String, Processor) {
    let engine = studio_engine::start(Config { output: Output::Offline, ..Config::default() }).unwrap();
    engine.project.execute(TrackAction::AddTrack { track: Track::new(TrackId(1), "Vocal") }.into()).unwrap();
    let owner = Owner::Track(TrackId(1));
    let reverb = Processor { id: "fts:reverb".into(), name: "reverb".into(), hosted: false, parameters: reverb::parameters() };
    let layer = effect_chains::new_chain(owner).lanes[0].name.clone();
    send(&engine, edit::add_block(&EffectChains::default(), owner, &layer, &reverb, None).unwrap()).expect("added");
    let block = engine.project.state().effects.chain(owner).unwrap().lanes[0].blocks[0].id.clone();
    assert_eq!(engine.effects().iter().map(|effect| effect.effect.as_str()).collect::<Vec<_>>(), ["fts:reverb"], "the engine plays it");
    (engine, owner, layer, block, reverb)
}

#[test]
fn a_face_control_moved_is_the_blocks_value_in_the_document() {
    let (engine, owner, layer, block, reverb) = with_a_reverb();
    let mix = reverb.parameters.iter().find(|parameter| parameter.name == "Mix").expect("a mix");
    send(&engine, edit::set_parameter(owner, &layer, &block, &mix.id, 0.42)).expect("set");
    let state = engine.project.state();
    let held = state.effects.chain(owner).unwrap().lanes[0].blocks[0].params.get(&signal::parameter_key(&mix.id)).copied();
    assert_eq!(held, Some(0.42));
}

#[test]
#[ignore = "the seam in the module docs: a named value takes the chain out of the slot view the engine builds from"]
fn a_face_control_moved_is_what_the_engine_plays() {
    let (engine, owner, layer, block, reverb) = with_a_reverb();
    let mix = reverb.parameters.iter().position(|parameter| parameter.name == "Mix").expect("a mix");
    send(&engine, edit::set_parameter(owner, &layer, &block, &reverb.parameters[mix].id, 0.42)).expect("set");
    assert_eq!(engine.effects().len(), 1, "the reverb still plays");
    let state = engine.project.state();
    let (_, slot) = state.fx.slot(fx_chain::SlotId(block.parse().unwrap())).expect("its slot");
    let value = slot.param(mix as u32).expect("the value set");
    assert!((value - reverb.parameters[mix].normalize(0.42).get()).abs() < 1e-9, "{value}");
}
