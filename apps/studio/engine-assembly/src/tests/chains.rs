//! A track's effects are a signal chain: the chain's own actions
//! (`effects.*`), run by name through the dispatch, are heard.

use super::studio_parts;
use crate::{Config, Engine, Output};
use effect_chains::Owner;
use effect_making::EffectStatus;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

fn engine() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// Track 1 holding the click as MIDI: four clicks on beats 0 to 3.
fn click_track(engine: &Engine) {
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
}

/// Run an action by name, as a front end sends it.
fn run(engine: &Engine, json: serde_json::Value) {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    engine.run(actions::Request::from_value(body).expect("a request")).expect("allowed");
}

fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// Play from the start, the metronome off; the left channel.
fn from_the_start(engine: &Engine, frames: u64) -> Vec<f32> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    left(engine.render_wav(frames).unwrap())
}

#[test]
fn a_reverb_added_and_bypassed_as_a_chain_is_heard_and_then_not() {
    let engine = engine();
    click_track(&engine);
    let dry = from_the_start(&engine, 24_000);
    assert!(dry[2_000..24_000].iter().all(|sample| *sample == 0.0), "the click lasts 20 ms");
    run(
        &engine,
        serde_json::json!({"action": "add_block", "owner": {"track": 1}, "layer": "Main", "block": {"id": "10", "kind": {"signal": "reverb"}}}),
    );
    assert_eq!(
        engine
            .project
            .state()
            .effects
            .chain(Owner::Track(TrackId(1)))
            .map(|chain| chain.lanes[0].blocks.len()),
        Some(1)
    );
    assert!(matches!(engine.effects().as_slice(), [report] if matches!(report.status, EffectStatus::Ready { name: "reverb", .. })));
    let wet = from_the_start(&engine, 24_000);
    assert!(wet[2_000..24_000].iter().any(|sample| sample.abs() > 1e-4), "its tail");
    run(
        &engine,
        serde_json::json!({"action": "bypass_block", "owner": {"track": 1}, "layer": "Main", "block": "10", "bypass": true}),
    );
    let bypassed = from_the_start(&engine, 48_000);
    assert!(
        bypassed[30_000..48_000].iter().all(|sample| sample.abs() < 1e-3),
        "bypassed, dry again"
    );
}

/// An agent that reads an equaliser is told what each band is for.
#[test]
fn a_block_that_is_an_equaliser_is_read_with_its_bands_in_words() {
    let engine = engine();
    let track = Track::new(TrackId(1), "Kick");
    engine.project.execute_all(vec![TrackAction::AddTrack { track }.into()]).unwrap();
    let on = |mut action: serde_json::Value| {
        action["owner"] = serde_json::json!({"track": 1});
        action["layer"] = "Main".into();
        let body: action_call::Value = serde_json::from_value(action).expect("a body");
        engine.run(actions::Request::from_value(body).expect("a request")).expect("allowed")
    };
    let params = serde_json::json!({"on_1": 0.0, "on_2": 0.0, "on_5": 1.0, "type_5": 0.0, "freq_5": 280.0, "gain_5": -3.0});
    for (id, block) in [
        ("10", serde_json::json!({"id": "10", "kind": {"signal": "eq"}, "params": params})),
        ("11", serde_json::json!({"id": "11", "kind": {"signal": "reverb"}})),
    ] {
        on(serde_json::json!({"action": "add_block", "block": block}));
        let read = on(serde_json::json!({"action": "get_block", "block": id})).expect("the block");
        let said = (id == "10").then(|| serde_json::json!(["Mud -3 dB at 280 Hz"]));
        assert_eq!(read.get("bands").cloned(), said, "{read}");
    }
}
