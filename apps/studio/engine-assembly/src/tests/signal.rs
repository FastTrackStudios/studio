//! A signal chain as one effect (`fts:signal`, its state the chain as a
//! signal preset in JSON): a chain of two blocks in one effect plays what
//! the same two blocks play as two, frame for frame. The track's sound
//! comes from the synth at the head of its chain. And the project's own
//! chains (`effects`) are heard as they are: a block with values by name,
//! a chain of layers.
//!
//! Why equal, not within a tolerance: each block runs the same arithmetic
//! on the same samples in both, in blocks cut at the same frames (no MIDI
//! reaches the chain: the synth before it takes the track's MIDI), and
//! neither block declares a latency here, so neither layout delays
//! anything. A block that did would be delayed by its chain in one layout
//! and by the graph in the other, by the same frames: still equal.

use super::studio_parts;
use crate::{Config, Engine, Output};
use effect_chains::{EffectsAction, Owner};
use effect_making::EffectStatus;
use item::{ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Project, ProjectAction};
use signal::{Block as BlockSpec, BlockKind, Chain as Preset, ChainAction, Layer as LaneSpec, MAIN};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

fn add(owner: Owner, block: BlockSpec) -> ProjectAction {
    ProjectAction::Effects(EffectsAction {
        owner,
        action: ChainAction::AddBlock {
            layer: MAIN.into(),
            block,
            at: None,
        },
    })
}

/// Track 1 playing two notes into the synth (block 1), then `blocks`.
fn engine(blocks: Vec<BlockSpec>) -> Engine {
    let engine = studio_parts::start(Config {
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
    for block in std::iter::once(BlockSpec::new("1", BlockKind::Signal("synth".into()))).chain(blocks) {
        actions.push(add(Owner::Track(TrackId(1)), block));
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
    BlockSpec::signal("eq", "eq")
        .algorithm("channel")
        .param("low_cut", 300.0)
        .param("high_gain", 6.0)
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
        macro_set: Default::default(),
    })
    .unwrap()
}

/// Block `id`: `blocks` as one chain, run by `fts:signal`.
fn signal_slot(id: u64, blocks: Vec<BlockSpec>) -> BlockSpec {
    BlockSpec {
        state: Some(chain_of(blocks)),
        ..BlockSpec::signal(id.to_string(), "signal")
    }
}

#[test]
fn a_two_block_chain_in_one_slot_plays_what_the_two_blocks_play_as_two_slots() {
    let one = engine(vec![signal_slot(2, vec![eq(), comp()])]);
    let two = engine(vec![signal_slot(2, vec![eq()]), signal_slot(3, vec![comp()])]);
    for engine in [&one, &two] {
        assert!(
            engine
                .effects()
                .iter()
                .all(|report| matches!(report.status, EffectStatus::Ready { latency: 0, .. })),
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
    let broken = engine(vec![BlockSpec {
        state: Some("not a preset".into()),
        ..BlockSpec::signal("2", "signal")
    }]);
    assert!(matches!(broken.effects()[1].status, EffectStatus::Unavailable { .. }));
    assert_eq!(render(&broken), render(&engine(Vec::new())));
}

/// The project's own chains (`effects`), set whole: what the engine hears
/// is the chain, not a slot view of it.
mod project_chains {
    use super::*;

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
            macro_set: Default::default(),
        }
    }

    fn numbered(mut block: BlockSpec, id: u64) -> BlockSpec {
        block.id = id.to_string();
        block
    }

    /// The synth, an eq with an algorithm (Signal's own: run in a chain of
    /// it alone) and a comp with values by its contract's names (run by
    /// `comp-engine`, each put at its number): heard as the same eq in a
    /// signal chain and the comp's values by number.
    #[test]
    fn a_plain_chain_with_values_by_name_is_heard_block_by_block() {
        let synth = BlockSpec::new("1", BlockKind::Signal("synth".into()));
        let chain = Preset {
            name: "Track 1".into(),
            ..layers(vec![("Main", vec![synth, numbered(eq(), 2), numbered(comp(), 3)])])
        };
        let heard = render(&with_chain(Owner::Track(TrackId(1)), chain));
        let parameters = comp::parameters();
        let at = |id: &str| comp::position(id).unwrap();
        let mut by_number = BlockSpec::signal("3", "comp");
        for (id, plain) in [(comp::id::THRESHOLD, -60.0), (comp::id::RATIO, 20.0)] {
            by_number
                .params
                .insert(at(id).to_string(), parameters[at(id)].normalize(plain).get());
        }
        let expected = render(&engine(vec![signal_slot(2, vec![eq()]), by_number]));
        assert!(heard.iter().any(|sample| sample.abs() > 1e-3), "it sounds");
        if let Some(k) = heard.iter().zip(&expected).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("first difference at sample {k}: {} against {}", heard[k], expected[k]);
        }
        assert_ne!(heard, render(&engine(vec![signal_slot(2, vec![eq()])])), "the comp is heard");
    }

    #[test]
    fn a_chain_of_two_layers_on_the_master_is_heard_as_that_chain_in_one_effect() {
        let chain = layers(vec![("Main", vec![numbered(eq(), 2)]), ("Squeezed", vec![numbered(comp(), 3)])]);
        let heard = render(&with_chain(Owner::Master, chain.clone()));
        let in_one = engine(Vec::new());
        let whole = BlockSpec {
            state: Some(serde_json::to_string(&chain).unwrap()),
            ..BlockSpec::signal("9", "signal")
        };
        in_one.project.execute(add(Owner::Master, whole)).unwrap();
        let in_one = render(&in_one);
        assert_ne!(heard, render(&engine(Vec::new())), "the chain is heard");
        if let Some(k) = heard.iter().zip(&in_one).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("first difference at sample {k}: {} against {}", heard[k], in_one[k]);
        }
    }

    /// A window's meters move wherever its effect plays: on a track, on the
    /// master, in one lane of several. Reading them makes nothing again.
    #[test]
    fn an_effects_levels_are_heard_on_the_master_and_in_parallel_lanes() {
        let quiet = |id: u64| BlockSpec::signal(id.to_string(), "gain").param("gain", -20.0);
        let beside = || layers(vec![("Main", vec![quiet(12)]), ("Beside", vec![quiet(13)])]);
        for (owner, chain, slots) in [
            (Owner::Master, layers(vec![("Main", vec![quiet(12)])]), vec![12]),
            (Owner::Master, beside(), vec![12, 13]),
        ] {
            let engine = with_chain(owner, chain);
            let levels = |slot: u64| {
                let feeds = engine.effect_feeds(slot).unwrap().expect("it plays");
                let level = |name: &str| feeds.iter().find(|(fed, _)| fed == name).expect(name).1[0];
                level("output") - level("input")
            };
            let made = engine.mix.lock().unwrap().made_effects;
            for slot in &slots {
                let _ = levels(*slot);
            }
            let _ = render(&engine);
            for slot in &slots {
                let gain = levels(*slot);
                assert!((gain + 20.0).abs() < 0.5, "{owner:?} {slot}: {gain} dB");
            }
            assert_eq!(engine.mix.lock().unwrap().made_effects, made);
            assert!(engine.effect_feeds(99).unwrap().is_none());
        }
    }

    /// A block that holds a file is run as a chain of it alone: its window
    /// still finds what it draws, under the plain names.
    #[test]
    fn a_capture_and_a_cabinet_show_what_they_do() {
        use view_fixtures::live;
        let dir = tempfile::tempdir().expect("a folder");
        let held = |id: &str, kind: &str, name: &str, bytes: Vec<u8>| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).expect("written");
            BlockSpec::signal(id, kind).asset(signal::AssetRef::path(path.display().to_string()))
        };
        let engine = engine(vec![
            held("2", "nam", "clean.nam", live::capture(48_000)),
            held("3", "cab", "2x12.wav", live::cabinet(48_000)),
        ]);
        let feed = |slot: u64, name: &str| {
            let feeds = engine.effect_feeds(slot).unwrap().expect("it plays");
            let names: Vec<_> = feeds.iter().map(|(fed, _)| fed.clone()).collect();
            let found = feeds.into_iter().find(|(fed, _)| fed == name);
            found.unwrap_or_else(|| panic!("no {name} in {names:?}")).1
        };
        // Looked at, so both measure.
        let _ = (feed(2, "spectrum"), feed(3, "spectrum_response"));
        let _ = render(&engine);
        for (slot, name) in [(2, "spectrum_input"), (2, "spectrum"), (3, "spectrum_response")] {
            let levels = feed(slot, name);
            assert!(
                levels.len() > 100 && levels.iter().any(|db| *db > -60.0),
                "{slot} {name}: {levels:?}"
            );
        }
        for slot in [2, 3] {
            assert!(feed(slot, "output")[0] > -60.0, "{slot}: its level");
        }
    }
}
