//! A hosted plug-in that changes its latency while it plays
//! (`test-plugins`' Latency effect: a new Latency asks the host to restart,
//! as CLAP has it): the engine follows the latency its host reports, the
//! graph compensates it, and the rest of the mix lines up behind the new
//! latency exactly as it did behind the old.

use fx_chain::{Chain, EffectId, FxAction, Slot, SlotId};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Project, ProjectAction};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
/// The Latency parameter's top (its range is 0 to 256 frames).
const MOST: f64 = 256.0;

/// An offline engine hosting the plug-in whose latency changes.
fn engine(hosted: bool) -> Engine {
    test_plugins::binary("clap-host", "clap-scan");
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("the offline output always opens");
    if hosted {
        engine.host_plugins(vec![test_plugins::bundles().changing.clone()]);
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
    let slot = SlotId(20);
    engine
        .project
        .execute(ProjectAction::Fx(FxAction::AddEffect {
            chain: Chain::Track(TrackId(2)),
            slot: Slot::new(slot, EffectId::new(&effect), ""),
            at: None,
        }))
        .unwrap();
    assert_eq!(engine.latency().unwrap(), 64);
    assert_lined_up(&from_the_start(&engine, 48_000), &dry, 64);

    // Latency to 128: the plug-in hears it in a block and asks to restart;
    // its host makes the new instance; the engine's report follows its
    // latency (the host answers after each call, one at a time: the second
    // report sees it).
    engine
        .project
        .execute(ProjectAction::Fx(FxAction::SetParameter {
            id: slot,
            index: 0,
            value: 128.0 / MOST,
        }))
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
