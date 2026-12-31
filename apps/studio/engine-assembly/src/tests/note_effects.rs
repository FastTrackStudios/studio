//! MIDI effects ahead of a track's instrument (#893): a held key through a
//! chord and an arpeggiator is what the synth plays, `arrange.print_effects`
//! leaves a track that sounds the same with the effects off, and turning an
//! effect off while it plays leaves nothing ringing.

use effect_making::EffectStatus;
use item::{ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use serde_json::json;
use signal::Block;
use track::{Track, TrackAction, TrackId};

use super::arranging::{run, undone};
use super::instruments::{add_block, effect_block, left, play};
use super::studio_parts;
use crate::{Config, Engine, Output};

const KEYS: effect_chains::Owner = effect_chains::Owner::Track(TrackId(1));

/// Middle C held for two beats at 120 bpm into a major chord, sixteenths
/// up it, and the synth.
fn engine() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    let mut held = MidiItem::new();
    held.notes.insert(NoteId(1), Note::new(0, 2 * Q, 60, 100));
    let with = |block: Block, values: &[(&str, f64)]| Block {
        params: values.iter().map(|(id, value)| ((*id).to_owned(), *value)).collect(),
        ..block
    };
    let chord = with(effect_block(10, "fts:note-chord", "Chord"), &[("voice_1", 4.0), ("voice_2", 7.0)]);
    // Sixteenths, each half its length.
    let arp = with(effect_block(11, "fts:arpeggiator", "Arpeggiator"), &[("rate", 9.0), ("gate", 0.5)]);
    let keys = Track::new(TrackId(1), "Keys");
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack { track: keys }.into(),
            ItemAction::AddItem {
                item: held.item(ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
            add_block(KEYS, chord),
            add_block(KEYS, arp),
            add_block(KEYS, effect_block(12, "fts:synth", "Synth")),
        ])
        .unwrap();
    engine
}

fn heard(engine: &Engine) -> Vec<f32> {
    play(engine);
    left(engine.render_wav(96_000).unwrap())
}

#[test]
fn printing_a_chain_gives_the_notes_the_chain_plays() {
    let engine = engine();
    for effect in engine.effects() {
        let EffectStatus::Ready { latency, .. } = effect.status else {
            panic!("made: {:?}", effect.status);
        };
        assert_eq!(latency, 0);
    }
    let played = heard(&engine);
    assert!(played[..48_000].iter().any(|sample| *sample != 0.0), "it sounds");

    let before = engine.project.state();
    run(&engine, "arrange.print_effects", json!({ "on": { "items": [1] } })).expect("printed");
    let after = engine.project.state();
    let notes = MidiItem::of(after.items.get(ItemId(1)).expect("there")).expect("MIDI").notes;
    let mut notes: Vec<(i64, i64, u8)> = notes.values().map(|note| (note.start, note.length, note.pitch)).collect();
    notes.sort_unstable();
    let step = Q / 4;
    let expected: Vec<(i64, i64, u8)> = (0..8)
        .zip([60, 64, 67].into_iter().cycle())
        .map(|(n, key)| (n * step, step / 2, key))
        .collect();
    assert_eq!(notes, expected);
    for id in [10, 11] {
        assert!(after.effects.block(id).expect("there").2.bypass, "{id} is off");
    }

    // A new engine, so that nothing rings on from the first time.
    let printed = self::engine();
    let actions = [ItemAction::SetItemData {
        id: ItemId(1),
        data: after.items.get(ItemId(1)).expect("there").data.clone(),
    }
    .into()]
    .into_iter()
    .chain([10, 11].map(bypassed));
    printed.project.execute_all(actions.collect()).unwrap();
    assert_eq!(heard(&printed), played, "the printed notes sound as the chain did, frame for frame");
    undone(&engine, &before);
}

fn bypassed(block: u64) -> project::ProjectAction {
    effect_chains::EffectsAction {
        owner: KEYS,
        action: signal::ChainAction::BypassBlock {
            layer: signal::MAIN.into(),
            block: block.to_string(),
            bypass: true,
        },
    }
    .into()
}

#[test]
fn an_effect_turned_off_while_it_plays_leaves_no_note_ringing() {
    let engine = engine();
    play(&engine);
    // Into the third sixteenth, its note sounding.
    let first = left(engine.render_wav(13_000).unwrap());
    assert!(first.iter().any(|sample| *sample != 0.0));
    engine.project.execute_all(vec![bypassed(11)]).unwrap();
    engine.render_wav(144_000).unwrap();
    let later = left(engine.render_wav(24_000).unwrap());
    assert!(
        later.iter().all(|sample| sample.abs() < 1e-4),
        "silent long after the key was let go"
    );
}
