//! A signal chain as one slot (`fts:signal`, its state the chain as a
//! signal preset in JSON): a chain of two blocks in one slot plays what the
//! same two blocks play as two slots, frame for frame. The track's sound
//! comes from the synth at the head of its chain.
//!
//! Why equal, not within a tolerance: each block runs the same arithmetic
//! on the same samples in both, in blocks cut at the same frames (no MIDI
//! reaches the chain: the synth before it takes the track's MIDI), and
//! neither block declares a latency here, so neither layout delays
//! anything. A block that did would be delayed by its chain in one layout
//! and by the graph in the other, by the same frames: still equal.

use fx_chain::{Chain, EffectId, FxAction, Slot, SlotId};
use item::{ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Project, ProjectAction};
use signal::{Block as BlockSpec, Chain as Preset, Layer as LaneSpec};
use studio_engine::{Config, EffectStatus, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

fn engine(slots: Vec<Slot>) -> Engine {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 2 * Q, 48, 120));
    content.notes.insert(NoteId(2), Note::new(Q, 2 * Q, 55, 100));
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Keys"),
        }
        .into(),
        ItemAction::AddItem {
            item: content.item(ItemId(1), TrackId(1), 0.0, 2.0),
        }
        .into(),
    ];
    for slot in std::iter::once(Slot::new(SlotId(1), EffectId::new("fts:synth"), "Synth")).chain(slots) {
        actions.push(ProjectAction::Fx(FxAction::AddEffect {
            chain: Chain::Track(TrackId(1)),
            slot,
            at: None,
        }));
    }
    engine.project.execute_all(actions).unwrap();
    engine
}

fn render(engine: &Engine) -> Vec<f32> {
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(96_000).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    reader.samples::<f32>().map(Result::unwrap).collect()
}

/// An eq cutting lows and a compressor squeezing hard, so each is heard.
fn eq() -> BlockSpec {
    BlockSpec::signal("eq", "eq").algorithm("channel").param("low_cut", 300.0).param("high_gain", 6.0)
}

fn comp() -> BlockSpec {
    BlockSpec::signal("comp", "comp").param("threshold", -60.0).param("ratio", 20.0)
}

fn chain_of(blocks: Vec<BlockSpec>) -> String {
    serde_json::to_string(&Preset {
        name: "chain".into(),
        inputs: 2,
        outputs: 2,
        lanes: vec![LaneSpec {
            name: "Main".into(),
            input: vec![0, 1],
            output: 0,
            blocks,
            ..LaneSpec::default()
        }],
        macros: Vec::new(),
        bypass: false,
    })
    .unwrap()
}

fn signal_slot(id: u64, blocks: Vec<BlockSpec>) -> Slot {
    Slot {
        state: Some(chain_of(blocks)),
        ..Slot::new(SlotId(id), EffectId::new("fts:signal"), "Chain")
    }
}

#[test]
fn a_two_block_chain_in_one_slot_plays_what_the_two_blocks_play_as_two_slots() {
    let one = engine(vec![signal_slot(2, vec![eq(), comp()])]);
    let two = engine(vec![signal_slot(2, vec![eq()]), signal_slot(3, vec![comp()])]);
    for engine in [&one, &two] {
        assert!(
            engine.effects().iter().all(|report| matches!(report.status, EffectStatus::Ready { latency: 0, .. })),
            "{:?}",
            engine.effects()
        );
    }
    let (in_one, in_two) = (render(&one), render(&two));
    assert!(in_one.iter().any(|sample| sample.abs() > 1e-3), "it sounds");
    if let Some(k) = in_one.iter().zip(&in_two).position(|(a, b)| a.to_bits() != b.to_bits()) {
        panic!("first difference at sample {k}: {} against {}", in_one[k], in_two[k]);
    }
    // And each block does something: without the chain the synth is heard
    // bare, and the two blocks the other way round sound otherwise.
    assert_ne!(render(&engine(Vec::new())), in_one);
    assert_ne!(render(&engine(vec![signal_slot(2, vec![comp(), eq()])])), in_one);
}

#[test]
fn a_chain_that_isnt_one_is_unavailable_and_passes_the_sound_through() {
    let broken = engine(vec![Slot {
        state: Some("not a preset".into()),
        ..Slot::new(SlotId(2), EffectId::new("fts:signal"), "Chain")
    }]);
    assert!(matches!(broken.effects()[1].status, EffectStatus::Unavailable { .. }));
    assert_eq!(render(&broken), render(&engine(Vec::new())));
}


/// The project's own chains (`effects`), set whole: what the engine hears
/// is the chain, not the slot view of it.
mod project_chains {
    use super::*;
    use effect_chains::{EffectsAction, Owner};
    use signal::ChainAction;

    fn with_chain(owner: Owner, chain: Preset) -> Engine {
        let engine = engine(Vec::new());
        engine
            .project
            .execute(ProjectAction::Effects(EffectsAction {
                owner,
                action: ChainAction::ReplaceChain { chain },
            }))
            .unwrap();
        engine
    }

    fn layers(lanes: Vec<(&str, Vec<BlockSpec>)>) -> Preset {
        Preset {
            name: "chain".into(),
            inputs: 2,
            outputs: 2,
            lanes: lanes
                .into_iter()
                .map(|(name, blocks)| LaneSpec {
                    name: name.into(),
                    input: vec![0, 1],
                    output: 0,
                    blocks,
                    ..LaneSpec::default()
                })
                .collect(),
            macros: Vec::new(),
            bypass: false,
        }
    }

    fn numbered(mut block: BlockSpec, id: u64) -> BlockSpec {
        block.id = id.to_string();
        block
    }

    #[test]
    fn a_flat_chain_of_signal_blocks_with_named_values_is_heard_as_the_same_blocks_in_slots() {
        // The synth (block 1) then eq (2) and comp (3), named values: what a
        // slot can't hold, so the slot view leaves the whole chain out.
        let synth = signal::Block::new("1", signal::BlockKind::Signal("synth".into()));
        let chain = Preset { name: "Track 1".into(), ..layers(vec![("Main", vec![synth, numbered(eq(), 2), numbered(comp(), 3)])]) };
        let heard = render(&with_chain(Owner::Track(TrackId(1)), chain));
        let slots = render(&engine(vec![signal_slot(2, vec![eq()]), signal_slot(3, vec![comp()])]));
        assert!(heard.iter().any(|sample| sample.abs() > 1e-3), "it sounds");
        if let Some(k) = heard.iter().zip(&slots).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("first difference at sample {k}: {} against {}", heard[k], slots[k]);
        }
    }

    #[test]
    fn a_chain_of_two_layers_on_the_master_is_heard_as_that_chain_in_one_slot() {
        let chain = layers(vec![("Main", vec![numbered(eq(), 2)]), ("Squeezed", vec![numbered(comp(), 3)])]);
        let heard = render(&with_chain(Owner::Master, chain.clone()));
        let in_a_slot = engine(Vec::new());
        in_a_slot
            .project
            .execute(ProjectAction::Fx(FxAction::AddEffect {
                chain: Chain::Master,
                slot: Slot {
                    state: Some(serde_json::to_string(&chain).unwrap()),
                    ..Slot::new(SlotId(9), EffectId::new("fts:signal"), "Chain")
                },
                at: None,
            }))
            .unwrap();
        let in_a_slot = render(&in_a_slot);
        assert_ne!(heard, render(&engine(Vec::new())), "the chain is heard");
        if let Some(k) = heard.iter().zip(&in_a_slot).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("first difference at sample {k}: {} against {}", heard[k], in_a_slot[k]);
        }
    }
}
