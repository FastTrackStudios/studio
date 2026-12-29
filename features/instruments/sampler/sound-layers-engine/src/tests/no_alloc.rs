//! `process` never allocates or frees, counted on the thread that runs it,
//! while drums are struck, layers are set, swapped, added and taken away.
//! The control side's steps and the blocks take turns on the test's own
//! thread, as a seed says (`SEED=<n>`, `ITERATIONS=<n>`).

use deterministic::Rng;
use midi::{Midi, Turn};
use processor::{Format, Rig};
use sound_layers::{Action, Instrument, LayerChange, LayerId, LayerSettings, Length, MicRoute, PartChange};
use time::{Block, SampleRate};

use super::support::{DRUM, FRAMES, HEAD, Packs, RATE, RIM, drum_of, pack_named, setup, strike};
use crate::SoundLayers;

const PACKS: [&str; 6] = ["thud", "crack", "other", "tone", "rounds", "zones"];

/// Any edit of `kit` a hand could make.
fn edit(kit: &Instrument, rng: &mut Rng) -> Action {
    let pick = |rng: &mut Rng, most: u64| (rng.next_u64() % most) as usize;
    let within = |rng: &mut Rng, low: f32, high: f32| low + (high - low) * (rng.next_u64() % 1_000) as f32 / 1_000.0;
    let layers = &kit.parts[0].layers;
    let source = pack_named(PACKS[pick(rng, 6)]);
    let Some(layer) = layers.get(pick(rng, 6)).map(|layer| layer.id) else {
        return Action::AddLayer {
            part: DRUM,
            at: 0,
            source,
            settings: LayerSettings::default(),
        };
    };
    let set = |change| Action::SetLayer { layer, change };
    match pick(rng, 11) {
        0 => Action::SwapSource { layer, source },
        1 => Action::RemoveLayer { layer },
        2 => set(LayerChange::LevelDb(within(rng, -60.0, 12.0))),
        3 => set(LayerChange::ShiftMs(within(rng, -10.0, 10.0))),
        4 => set(LayerChange::TuneSemitones(within(rng, -12.0, 12.0))),
        5 => set(LayerChange::StartMs(within(rng, 0.0, 30.0))),
        6 => set(LayerChange::Length(Some(Length {
            full_ms: within(rng, 5.0, 200.0),
            fade_ms: 20.0,
        }))),
        7 => set(LayerChange::LowCutHz(Some(within(rng, 20.0, 2_000.0)))),
        8 => set(LayerChange::HighCutHz(None)),
        9 => set(LayerChange::HighCutHz(Some(within(rng, 200.0, 20_000.0)))),
        _ => {
            let route = MicRoute {
                mic: "Top".into(),
                level_db: within(rng, -20.0, 0.0),
                on: true,
                output: pick(rng, 16) as u8,
            };
            Action::SetPart {
                part: DRUM,
                change: PartChange::Mic(route),
            }
        }
    }
}

deterministic::test! {
    iterations = 8;
    fn striking_setting_swapping_adding_and_removing_allocate_nothing(seed) {
        let packs = Packs::new();
        let mut rng = seed.rng();
        let mut kit = drum_of(&["rounds", "zones"]);
        let (controller, mut processor) = SoundLayers::new(setup(packs.path(""), FRAMES));
        controller.play(&kit).expect("room for the first");
        let mut rig = Rig::new(&processor, &Format { max_frames: FRAMES, channels: 2, events: 16 });
        let mut block = Block::new(0, FRAMES, SampleRate::constant(RATE));
        let mut edits = 0;
        for _ in 0..1_500 {
            if rng.chance(0.2) {
                let next = kit.apply(&edit(&kit, &mut rng)).expect("an action it allows");
                // Busy: the real-time side hasn't run; the next edit takes this one along.
                edits += u32::from(controller.play(&next).is_ok());
                kit = next;
            }
            if rng.chance(0.5) {
                controller.collect();
            }
            rig.clear_inputs(FRAMES);
            if rng.chance(0.3) {
                let input = rig.input::<Midi>(0).expect("a midi input");
                // Written, with its turn among the alternates, or played live.
                let turn = rng.chance(0.5).then(|| Turn::first(edits as u16).again(110, 3));
                let velocity = 1 + (rng.next_u64() % 127) as u8;
                input.push(midi::MidiEvent {
                    turn,
                    ..strike(rng.next_u64() as u32 % 200, HEAD, velocity)
                });
                input.push(strike(200, RIM, 90));
                input.push(midi::MidiEvent::note_off(220, 0, HEAD));
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
            block = block.next();
        }
        assert!(edits > 200, "{edits} edits");
        assert!(kit.parts[0].layers.iter().all(|layer| layer.id != LayerId(0)));
    }
}
