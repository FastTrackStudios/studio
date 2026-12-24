//! What the chain editor sends, run by the engine by name: a reverb added
//! from the browser, then a face's control moved.
//!
//! The editor sends a parameter by its `parameters` id with a plain value,
//! as the `signal` contract says a block keeps it (`mix`, 0.42). The
//! engine plays the project's chains (`project_graph::effects`) and puts a
//! named value at its number in the built-in's contract, normalized
//! (`effects::make`): the reverb plays the value moved. (Until this, the
//! engine read a slot view of the chains that a named value took the
//! whole chain out of: no effect played on the track at all.)

use super::studio_parts;
use crate::{Config, Engine, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use effect_chains::EffectChains;
use effect_chains::Owner;
use project::Project as _;
use serde_json::{Value, json};
use signal_view_model::{Processor, SignalEdit, edit};
use track::{Track, TrackAction, TrackId};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// The edit as the action a front end sends: `effects.<its action>`.
fn send(engine: &Engine, edit: SignalEdit) -> Result<Option<Value>, Refusal> {
    let SignalEdit::Effects(action) = edit else {
        panic!("an effects edit")
    };
    let value = serde_json::to_value(&action).unwrap();
    let name = format!("effects.{}", value["action"].as_str().unwrap());
    run(engine, &name, value)
}

/// A reverb on track 1, added as the browser adds it; the engine plays it.
fn with_a_reverb() -> (Engine, Owner, String, String, Processor) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vocal"),
            }
            .into(),
        )
        .unwrap();
    let owner = Owner::Track(TrackId(1));
    let reverb = Processor {
        id: "fts:reverb".into(),
        name: "reverb".into(),
        hosted: false,
        parameters: reverb::parameters(),
    };
    let layer = effect_chains::new_chain(owner).lanes[0].name.clone();
    send(
        &engine,
        edit::add_block(&EffectChains::default(), owner, &layer, &reverb, None).unwrap(),
    )
    .expect("added");
    let block = engine.project.state().effects.chain(owner).unwrap().lanes[0].blocks[0].id.clone();
    assert_eq!(
        engine.effects().iter().map(|effect| effect.effect.as_str()).collect::<Vec<_>>(),
        ["fts:reverb"],
        "the engine plays it"
    );
    (engine, owner, layer, block, reverb)
}

#[test]
fn a_face_control_moved_is_the_blocks_value_in_the_document() {
    let (engine, owner, layer, block, reverb) = with_a_reverb();
    let mix = reverb.parameters.iter().find(|parameter| parameter.name == "Mix").expect("a mix");
    send(&engine, edit::set_parameter(owner, &layer, &block, &mix.id, 0.42)).expect("set");
    let state = engine.project.state();
    let held = state.effects.chain(owner).unwrap().lanes[0].blocks[0]
        .params
        .get(&signal::parameter_key(&mix.id))
        .copied();
    assert_eq!(held, Some(0.42));
}

/// Track 1 clicking: four clicks on beats 0 to 3, rendered from the start
/// for a second, the metronome off; the left channel.
fn clicked(engine: &Engine) -> Vec<f32> {
    use transport::{Transport as _, TransportAction};
    let mut content = midi_item::MidiItem::new();
    for beat in 0..4 {
        let note = midi_item::Note::new(
            beat * midi_item::TICKS_PER_QUARTER,
            midi_conventions::TRIGGER_LENGTH,
            midi_conventions::click::BEAT,
            127,
        );
        content.notes.insert(midi_item::NoteId(beat as u64), note);
    }
    let mut item = content.item(item::ItemId(1), TrackId(1), 0.0, 2.0);
    midi_conventions::Role::Click.write_into(&mut item.data);
    engine.project.execute(item::ItemAction::AddItem { item }.into()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(48_000).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    reader.samples::<f32>().step_by(2).map(Result::unwrap).collect()
}

#[test]
fn a_face_control_moved_is_what_the_engine_plays() {
    let (engine, owner, layer, block, reverb) = with_a_reverb();
    let mix = reverb
        .parameters
        .iter()
        .position(|parameter| parameter.name == "Mix")
        .expect("a mix");
    send(
        &engine,
        edit::set_parameter(owner, &layer, &block, &reverb.parameters[mix].id, 0.42),
    )
    .expect("set");
    assert!(
        matches!(engine.effects().as_slice(), [report] if report.effect == "fts:reverb" && matches!(report.status, effect_making::EffectStatus::Ready { name: "reverb", .. })),
        "the reverb engine plays it: {:?}",
        engine.effects()
    );
    let heard = clicked(&engine);
    // The same mix by its number, normalized: as a slot held it.
    let (by_number, ..) = with_a_reverb();
    let value = reverb.parameters[mix].normalize(0.42).get();
    let action = signal::ChainAction::SetBlockParameter {
        layer,
        block,
        parameter: mix.to_string(),
        value,
    };
    by_number
        .project
        .execute(project::ProjectAction::Effects(effect_chains::EffectsAction { owner, action }))
        .unwrap();
    let expected = clicked(&by_number);
    assert!(heard.iter().any(|sample| sample.abs() > 1e-3), "it sounds");
    if let Some(k) = heard.iter().zip(&expected).position(|(a, b)| a.to_bits() != b.to_bits()) {
        panic!("first difference at sample {k}: {} against {}", heard[k], expected[k]);
    }
    let (untouched, ..) = with_a_reverb();
    assert_ne!(heard, clicked(&untouched), "the mix moved is heard");
}
