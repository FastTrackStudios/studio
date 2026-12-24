//! A hosted plug-in that changes its latency while it plays
//! (`test-plugins`' Latency effect: a new Latency asks the host to restart,
//! as CLAP has it): the engine follows the latency its host reports, the
//! graph compensates it, and the rest of the mix lines up behind the new
//! latency exactly as it did behind the old.

use super::studio_parts;
use crate::{Config, Engine, Output};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Project, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
/// The Latency parameter's top (its range is 0 to 256 frames).
const MOST: f64 = 256.0;

/// An offline engine hosting the plug-in whose latency changes.
fn engine(hosted: bool) -> Engine {
    test_plugins::binary("clap-host", "clap-scan");
    // CLAP plug-ins run sandboxed: the child program beside the tests.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("the offline output always opens");
    if hosted {
        crate::tests::host_and_find(&engine, vec![test_plugins::bundles().changing.clone()]);
    }
    engine
}

/// Track `track` holding four clicks as MIDI, on beats 0 to 3.
fn click_track(engine: &Engine, track: u64) {
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(track), TrackId(track), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(track), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
}

fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

fn from_the_start(engine: &Engine, frames: u64) -> Vec<f32> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    left(engine.render_wav(frames).unwrap())
}

/// The two click tracks lined up: one click twice as loud, `late` frames late.
fn assert_lined_up(heard: &[f32], dry: &[f32], late: usize) {
    assert!(heard[..late].iter().all(|sample| *sample == 0.0), "silent for its latency");
    for (k, (heard, dry)) in heard[late..].iter().zip(dry).enumerate() {
        assert_eq!(*heard, dry + dry, "frame {k}, {late} late");
    }
}

/// Block `id` running `effect` (`fts:synth`, `clap:…`), called `name`.
fn effect_block(id: u64, effect: &str, name: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = name.into();
    block
}

/// `block` added at the end of `owner`'s chain.
fn add_block(owner: effect_chains::Owner, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

/// Block `id`'s value number `index` set (normalized), on `owner`'s chain.
fn set_value(owner: effect_chains::Owner, id: u64, index: u32, value: f64) -> ProjectAction {
    let action = signal::ChainAction::SetBlockParameter {
        layer: signal::MAIN.into(),
        block: id.to_string(),
        parameter: index.to_string(),
        value,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

#[test]
fn a_hosted_plug_ins_new_latency_is_compensated_while_it_plays() {
    let dry = {
        let engine = engine(false);
        click_track(&engine, 1);
        from_the_start(&engine, 48_000)
    };
    let engine = engine(true);
    click_track(&engine, 1);
    click_track(&engine, 2);
    let effect = format!("clap:{}", test_plugins::LATENCY);
    let slot = 20;
    engine
        .project
        .execute(add_block(effect_chains::Owner::Track(TrackId(2)), effect_block(slot, &effect, "")))
        .unwrap();
    assert_eq!(engine.latency().unwrap(), 64);
    assert_lined_up(&from_the_start(&engine, 48_000), &dry, 64);

    // Latency to 128: the plug-in hears it in a block and asks to restart;
    // its host makes the new instance; the engine's report follows its
    // latency (the host answers after each call, one at a time: the second
    // report sees it).
    engine
        .project
        .execute(set_value(effect_chains::Owner::Track(TrackId(2)), slot, 0, 128.0 / MOST))
        .unwrap();
    let _ = engine.render_wav(u64::from(BLOCK)).unwrap();
    engine.report();
    engine.report();
    assert_eq!(engine.latency().unwrap(), 128);
    // A second of silence through it, then the song again: lined up 128 late.
    let _ = engine.transport.execute(TransportAction::Stop);
    let _ = engine.render_wav(48_000).unwrap();
    assert_lined_up(&from_the_start(&engine, 48_000), &dry, 128);
}
