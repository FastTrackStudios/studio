//! Effects in the graph, through the assembly: a block of a track's chain
//! becomes a processor (its kind's) (built in, or hosted through the plug-in host: the fake's two
//! made-up plug-ins), in chain order; a missing one is shown unavailable and
//! its sound passes through; bypass fades to the dry sound with no click;
//! wet mixes with the dry sound lined up; and the graph compensates each
//! effect's declared latency. The sound is the click as MIDI on track 1, so
//! no media is needed.

use super::studio_parts;
use std::sync::Arc;

use crate::{Config, Engine, Output};
use effect_chains::{EffectsAction, Owner};
use effect_making::{EffectStatus, Hosting, Unmade};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use plugin_host::{PluginError, PluginHost};
use plugin_host_fake::FakeHost;
use project::{Project, ProjectAction};
use signal::{Block, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;

fn engine(host: Option<&Arc<FakeHost>>) -> Engine {
    let hosting = host.map(|host| {
        let sound = Arc::clone(host);
        Hosting {
            host: Arc::clone(host) as plugin_host::PluginHostRef,
            sound: Box::new(move |instance, rate, _| sound.processor(instance, rate)),
            reloading: None,
            feed: None,
            catalog: None,
            prepare_apart: None,
            late_answers: None,
            rescan: None,
            offline_failure: None,
        }
    });
    let config = Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    };
    // Already playing, so `from_the_start`'s stop, seek and play land on
    // one block and nothing fades in: heard from frame 0.
    studio_parts::start_hosting(
        Config {
            transport: super::already_playing(&config),
            ..config
        },
        hosting,
    )
    .expect("the offline output always opens")
}

/// Track `track` holding the click as MIDI for 2 s: four clicks at full
/// velocity on beats 0 to 3 (frames 0, 24,000, 48,000 and 72,000 + `at`).
fn click_track(engine: &Engine, track: u64, at: f64) {
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(track), TrackId(track), at, 2.0);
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

/// One numbered value, as a block holds a hosted plug-in's or a built-in
/// engine's: its place in the list, and its position (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ParamValue {
    index: u32,
    value: f64,
}

/// Block `id` running `effect` (`fts:reverb`, `clap:…`), named for it.
fn slot(id: u64, effect: &str) -> Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = effect.into();
    block
}

/// `block` holding `values`.
fn with_values(mut block: Block, values: &[ParamValue]) -> Block {
    block.params = values.iter().map(|value| (value.index.to_string(), value.value)).collect();
    block
}

/// `block` added at the end of track `track`'s chain.
fn add(engine: &Engine, track: u64, block: Block) {
    let action = ChainAction::AddBlock {
        layer: MAIN.into(),
        block,
        at: None,
    };
    run(engine, Owner::Track(TrackId(track)), action);
}

fn run(engine: &Engine, owner: Owner, action: ChainAction) {
    engine
        .project
        .execute(ProjectAction::Effects(EffectsAction { owner, action }))
        .unwrap();
}

/// A change to block `id`, on the chain that holds it: given its layer and id.
fn change(engine: &Engine, id: u64, action: impl FnOnce(String, String) -> ChainAction) {
    let (owner, layer, _) = engine
        .project
        .state()
        .effects
        .block(id)
        .map(|(owner, layer, block)| (owner, layer.to_string(), block.id.clone()))
        .expect("the block");
    run(engine, owner, action(layer, id.to_string()));
}

fn set_value(engine: &Engine, id: u64, index: u32, value: f64) {
    change(engine, id, |layer, block| ChainAction::SetBlockParameter {
        layer,
        block,
        parameter: index.to_string(),
        value,
    });
}

fn set_on(engine: &Engine, id: u64, on: bool) {
    change(engine, id, |layer, block| ChainAction::BypassBlock { layer, block, bypass: !on });
}

/// The left channel of a rendered WAV file.
fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// Play from the start for `frames` frames, the metronome off (it clicks
/// on the same beats, straight to the outlet); the left channel.
fn from_the_start(engine: &Engine, frames: u64) -> Vec<f32> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    left(engine.render_wav(frames).unwrap())
}

/// The click track with nothing on it, rendered.
fn dry(frames: u64) -> Vec<f32> {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    from_the_start(&engine, frames)
}

fn statuses(engine: &Engine) -> Vec<EffectStatus> {
    engine.effects().into_iter().map(|report| report.status).collect()
}

#[test]
fn a_hosted_plug_in_is_heard_as_its_values_say() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    // The gain's Gain at -6 dB, as a slot stores it: normalized, by index.
    let instance = host.instantiate(plugin_host_fake::gain()).unwrap();
    let gain = host.parameters(instance).unwrap().remove(0);
    host.release(instance).unwrap();
    add(
        &engine,
        1,
        with_values(
            slot(10, "clap:com.example.gain"),
            &[ParamValue {
                index: 0,
                value: gain.normalize(-6.0).get(),
            }],
        ),
    );
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "gain", latency: 0 }]);
    let heard = from_the_start(&engine, 48_000);
    let factor = 10f32.powf(-6.0 / 20.0);
    let dry = dry(48_000);
    assert!(dry.iter().any(|sample| *sample != 0.0));
    for (k, (heard, dry)) in heard.iter().zip(&dry).enumerate() {
        assert!((heard - dry * factor).abs() < 1e-6, "frame {k}: {heard} against {}", dry * factor);
    }
}

#[test]
fn a_hosted_plug_in_opens_with_the_state_its_block_keeps() {
    use base64::Engine as _;
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    // The gain at -6 dB, saved by its host: the state an imported project
    // or a saved session gives the block, base64, and no values at all.
    let instance = host.instantiate(plugin_host_fake::gain()).unwrap();
    let gain = host.parameters(instance).unwrap().remove(0);
    host.set_value(instance, gain.id.clone(), gain.normalize(-6.0)).unwrap();
    let saved = host.save_state(instance).unwrap();
    host.release(instance).unwrap();
    let mut block = slot(10, "clap:com.example.gain");
    block.state = Some(base64::engine::general_purpose::STANDARD.encode(saved.0));
    add(&engine, 1, block);
    let heard = from_the_start(&engine, 48_000);
    let factor = 10f32.powf(-6.0 / 20.0);
    let dry = dry(48_000);
    for (k, (heard, dry)) in heard.iter().zip(&dry).enumerate() {
        assert!((heard - dry * factor).abs() < 1e-6, "frame {k}: {heard} against {}", dry * factor);
    }
}

/// A value set on a hosted plug-in and undone goes back in the running
/// plug-in to what its state had; and undone past a state loaded over it,
/// it is there again.
#[test]
fn undoing_a_value_puts_the_running_plug_in_back() {
    use base64::Engine as _;
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    let instance = host.instantiate(plugin_host_fake::gain()).unwrap();
    let gain = host.parameters(instance).unwrap().remove(0).id;
    let kept_at = |value: f64| {
        host.set_value(instance, gain.clone(), parameters::Normalized::new(value)).unwrap();
        base64::engine::general_purpose::STANDARD.encode(host.save_state(instance).unwrap().0)
    };
    let (quiet, loud) = (kept_at(0.25), kept_at(0.75));
    host.release(instance).unwrap();
    let mut block = slot(10, "clap:com.example.gain");
    block.state = Some(quiet);
    add(&engine, 1, block);
    let running = the_one_instance(&host);
    let now = || host.value(running, gain.clone()).unwrap().get();
    let undo = || {
        engine
            .project
            .execute(ProjectAction::History(project::HistoryAction::Undo))
            .unwrap()
    };
    assert!((now() - 0.25).abs() < 1e-6);
    set_value(&engine, 10, 0, 0.5);
    assert!((now() - 0.5).abs() < 1e-6);
    undo();
    assert!((now() - 0.25).abs() < 1e-6, "what its state had");
    set_value(&engine, 10, 0, 0.5);
    change(&engine, 10, |layer, block| ChainAction::SetBlockState {
        layer,
        block,
        state: Some(loud),
    });
    assert!((now() - 0.75).abs() < 1e-6, "a preset loaded");
    undo();
    assert!((now() - 0.5).abs() < 1e-6, "the value set over the state before it");
    undo();
    assert!((now() - 0.25).abs() < 1e-6);
    assert_eq!(the_one_instance(&host), running, "never made again");
}

/// A chain made wide while it plays (its track given four channels): its
/// effects run over all of them from there, and back over a pair again.
#[test]
fn a_chain_made_wider_under_its_effects_plays_on() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    let instance = host.instantiate(plugin_host_fake::gain()).unwrap();
    let gain = host.parameters(instance).unwrap().remove(0);
    host.release(instance).unwrap();
    let quieter = [ParamValue {
        index: 0,
        value: gain.normalize(-6.0).get(),
    }];
    for id in [10, 11] {
        add(&engine, 1, with_values(slot(id, "clap:com.example.gain"), &quieter));
    }
    let owner = Owner::Track(TrackId(1));
    let dry = dry(48_000);
    for width in [4, 6, 2] {
        let mut chain = engine.project.state().effects.chain(owner).unwrap().clone();
        (chain.inputs, chain.outputs) = (width, width);
        run(&engine, owner, ChainAction::ReplaceChain { chain });
        assert_eq!(engine.graph_fault(), None, "{width} channels");
        let heard = from_the_start(&engine, 48_000);
        let factor = 10f32.powf(-12.0 / 20.0);
        let off = heard.iter().zip(&dry).position(|(heard, dry)| (heard - dry * factor).abs() > 1e-6);
        assert_eq!(off, None, "{width} channels: both gains heard");
    }
}

#[test]
fn a_missing_plug_in_is_shown_unavailable_and_its_sound_passes_through_exactly() {
    let host = Arc::new(FakeHost::new());
    let hosted = engine(Some(&host));
    click_track(&hosted, 1, 0.0);
    add(&hosted, 1, slot(10, "vst3:not-installed"));
    add(&hosted, 1, slot(11, "fts:no-such-effect"));
    let unhosted = engine(None);
    click_track(&unhosted, 1, 0.0);
    add(&unhosted, 1, slot(10, "clap:com.example.gain"));

    let why = |engine: &Engine| -> Vec<Unmade> {
        statuses(engine)
            .into_iter()
            .map(|status| match status {
                EffectStatus::Unavailable { why } => why,
                ready => panic!("{ready:?}"),
            })
            .collect()
    };
    let hosted_why = why(&hosted);
    assert!(
        matches!(
            &hosted_why[0],
            Unmade::Host {
                error: PluginError::NoSuchPlugin { .. }
            }
        ),
        "{hosted_why:?}"
    );
    assert!(
        matches!(
            &hosted_why[1],
            Unmade::Host {
                error: PluginError::NoSuchPlugin { .. }
            }
        ),
        "the host has no such built-in either"
    );
    assert_eq!(hosted_why.len(), 2);
    assert!(matches!(&why(&unhosted)[0], Unmade::NoHost { .. }));
    let names: Vec<&str> = hosted.meters().iter().map(|meter| meter.name).collect();
    assert_eq!(
        names.iter().filter(|name| **name == "unavailable").count(),
        2,
        "seen in the meters: {names:?}"
    );

    let dry = dry(48_000);
    assert_eq!(
        from_the_start(&hosted, 48_000),
        dry,
        "two unavailable effects: the dry sound, to the bit"
    );
    assert_eq!(from_the_start(&unhosted, 48_000), dry);
}

#[test]
fn effects_run_in_chain_order_and_moving_one_moves_it() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:reverb"));
    add(&engine, 1, slot(11, "clap:com.example.gain"));
    let order = |engine: &Engine| -> Vec<&'static str> {
        engine
            .meters()
            .iter()
            .map(|meter| meter.name)
            .filter(|name| ["reverb", "gain"].contains(name))
            .collect()
    };
    engine.render_wav(u64::from(BLOCK)).unwrap();
    assert_eq!(order(&engine), ["reverb", "gain"]);
    change(&engine, 11, |layer, block| ChainAction::MoveBlock {
        layer,
        block,
        to: 0,
        to_layer: None,
    });
    engine.render_wav(u64::from(BLOCK)).unwrap();
    assert_eq!(order(&engine), ["gain", "reverb"]);
}

#[test]
fn bypassing_fades_to_the_dry_sound_in_ten_milliseconds_and_never_clicks() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    // The gain flipping the sound upside down: bypassing it is the hardest
    // case, the effect and the dry sound being opposites.
    add(
        &engine,
        1,
        with_values(slot(10, "clap:com.example.gain"), &[ParamValue { index: 1, value: 1.0 }]),
    );
    // Bypassed on the block that starts at 24,064 (47 × 512), while the
    // click that starts at 24,000 sounds (it lasts 960 frames).
    let first = from_the_start(&engine, 47 * 512);
    set_on(&engine, 10, false);
    let second = left(engine.render_wav(48_000 - 47 * 512).unwrap());
    let heard: Vec<f32> = first.into_iter().chain(second).collect();
    let dry = dry(48_000);
    let from = 47 * 512;
    for k in 0..48_000 {
        // The effect's share on frame k: 1 before the bypass, then 1/480 less a frame.
        let share = if k < from {
            1.0
        } else {
            (1.0 - (k - from + 1) as f32 / 480.0).max(0.0)
        };
        let expected = if share == 1.0 {
            -dry[k]
        } else if share == 0.0 {
            dry[k]
        } else {
            -dry[k] * share + dry[k] * (1.0 - share)
        };
        // Within f32 rounding: the slot mixes before the fader scales.
        assert!((heard[k] - expected).abs() < 1e-5, "frame {k}: {} against {expected}", heard[k]);
    }
    assert_eq!(heard[from + 480..], dry[from + 480..], "then the dry sound exactly");
    assert!(
        heard[from..from + 480].iter().any(|sample| *sample != 0.0),
        "the click sounds through the fade"
    );
}

#[test]
fn half_wet_mixes_the_effect_with_the_dry_sound_lined_up() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(
        &engine,
        1,
        Block {
            wet: 0.5,
            ..with_values(slot(10, "clap:com.example.gain"), &[ParamValue { index: 1, value: 1.0 }])
        },
    );
    let heard = from_the_start(&engine, 48_000);
    assert!(
        heard.iter().all(|sample| *sample == 0.0),
        "half of it upside down and half dry cancel"
    );
}

#[test]
fn the_graph_compensates_each_effects_declared_latency() {
    // Track 1: the click (no latency). Track 2: the fake host's tone, an
    // instrument reporting 64 frames, playing a note on beat 1 (24,000).
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(Q, Q, 69, 127));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Tone"),
            }
            .into(),
            ItemAction::AddItem {
                item: content.item(ItemId(2), TrackId(2), 0.0, 2.0),
            }
            .into(),
        ])
        .unwrap();
    add(&engine, 2, slot(20, "fts:test-tone"));
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            name: "test tone",
            latency: 64
        }]
    );
    let heard = from_the_start(&engine, 48_000);
    let dry = dry(48_000);
    // Everything is 64 frames late, together: the click as the dry click
    // moved 64 frames on, until the tone comes in at 24,000 + 64.
    assert!(heard[..64].iter().all(|sample| *sample == 0.0));
    assert_eq!(heard[64..24_064], dry[..24_000], "the click, delayed by the tone's latency");
    let tone: Vec<f32> = (24_064..24_064 + 960).map(|k| heard[k] - dry[k - 64]).collect();
    assert!(tone.iter().any(|sample| sample.abs() > 0.1), "the tone sounds from 24,064");
    assert!((24_000..24_064).all(|k| heard[k] == dry[k - 64]), "and not before");
}

#[test]
fn the_reverb_is_built_in_and_rings_on_after_the_click() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:reverb"));
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            name: "reverb",
            latency: 0
        }]
    );
    let heard = from_the_start(&engine, 24_000);
    let dry = dry(24_000);
    // The click lasts 20 ms (960 frames); the reverb rings past it.
    assert!(dry[2_000..24_000].iter().all(|sample| *sample == 0.0));
    assert!(heard[2_000..24_000].iter().any(|sample| sample.abs() > 1e-4), "its tail");
    // Its mix through the slot's parameters: the mix's number in the
    // `reverb` contract's list, all dry.
    let mix = reverb::position(reverb::id::MIX).expect("the reverb has a mix") as u32;
    set_value(&engine, 10, mix, 0.0);
    let later = from_the_start(&engine, 48_000);
    assert!(
        later[30_000..48_000].iter().all(|sample| sample.abs() < 1e-3),
        "dry once its mix is 0"
    );
}

#[test]
fn the_delay_is_built_in_and_repeats_the_click() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:delay"));
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "delay", latency: 0 }]);
    let heard = from_the_start(&engine, 24_000);
    let dry = dry(24_000);
    // The click lasts 20 ms (960 frames); its repeat comes an eighth
    // on (12,000 frames at 120 bpm), a new delay's time.
    assert!(dry[2_000..24_000].iter().all(|sample| *sample == 0.0));
    assert!(
        heard[2_000..11_900].iter().all(|sample| sample.abs() < 1e-6),
        "nothing before the repeat"
    );
    assert!(heard[11_900..14_000].iter().any(|sample| sample.abs() > 1e-3), "the repeat");
    // Its mix through the slot's parameters: the mix's number in the
    // `delay` contract's list, all dry.
    let mix = delay::position(delay::id::MIX).expect("the delay has a mix") as u32;
    set_value(&engine, 10, mix, 0.0);
    let later = from_the_start(&engine, 48_000);
    assert!(
        later[30_000..48_000].iter().all(|sample| sample.abs() < 1e-3),
        "dry once its mix is 0"
    );
}

#[test]
fn the_transient_designer_is_built_in_a_null_at_rest_and_shapes_the_click() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:transient"));
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            name: "transient",
            latency: 0
        }]
    );
    let dry = dry(24_000);
    assert_eq!(from_the_start(&engine, 24_000), dry, "at its defaults, a null");
    // The attack up, by its number in the `transient` contract's list.
    let attack = transient::position(transient::id::ATTACK).expect("the transient designer has an attack") as u32;
    set_value(&engine, 10, attack, 1.0);
    let shaped = from_the_start(&engine, 24_000);
    let peak = |sound: &[f32]| sound[..960].iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!(
        peak(&shaped) > peak(&dry) * 1.5,
        "the click's front lifted: {} against {}",
        peak(&shaped),
        peak(&dry)
    );
}

#[test]
fn replacing_a_slots_effect_makes_the_new_one() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:reverb"));
    let gain = slot(10, "clap:com.example.gain").kind;
    change(&engine, 10, |layer, block| ChainAction::ReplaceBlock {
        layer,
        block,
        kind: gain,
        name: "Gain".into(),
        state: None,
    });
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "gain", latency: 0 }]);
    change(&engine, 10, |layer, block| ChainAction::RemoveBlock { layer, block });
    assert_eq!(statuses(&engine), []);
}

#[test]
fn the_mic_modeller_is_built_in_or_says_its_models_are_missing() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:mic-modeling"));
    // Its models are private files: where they're installed it plays (its
    // look-ahead, 24 frames at 48 kHz, declared); elsewhere it's shown
    // unavailable and says why, its sound passing through.
    match statuses(&engine).as_slice() {
        [EffectStatus::Ready { name, latency }] => assert_eq!((*name, *latency), ("mic-modeling", 24)),
        [
            EffectStatus::Unavailable {
                why: Unmade::Failed { id, why },
            },
        ] => {
            assert_eq!(id, "fts:mic-modeling");
            assert!(why.contains("no model"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_drum_trigger_is_built_in_and_its_sound_passes_through_untouched_late_by_its_latency() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:drum-trigger"));
    // It finds a hit 1 ms (48 frames) after its onset (the default Sensitivity).
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            name: "drum-trigger",
            latency: 48
        }]
    );
    // It hears the clicks and makes notes of them (on its `midi` out); the
    // sound goes on as it came, that late.
    let heard = from_the_start(&engine, 48_000);
    assert_eq!(heard[..48], [0.0; 48]);
    assert_eq!(heard[48..], dry(48_000)[..48_000 - 48]);
}
#[test]
fn the_eq_is_built_in_flat_at_first_and_follows_the_slots_values() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:eq"));
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "eq", latency: 0 }]);
    let dry = dry(4_800);
    let heard = from_the_start(&engine, 4_800);
    // Two flat shelves: what went in, near enough.
    assert!(heard.iter().zip(&dry).all(|(a, b)| (a - b).abs() < 1e-3), "flat");
    assert!(dry.iter().any(|sample| sample.abs() > 0.1), "the click");
    // Its output through the slot's parameters: the output's number in the
    // `eq` contract's list, all the way down (-36 dB).
    let output = eq::position(eq::id::OUTPUT).expect("the EQ has an output") as u32;
    set_value(&engine, 10, output, 0.0);
    settled(&engine);
    let quieter = from_the_start(&engine, 4_800);
    let peak = |sound: &[f32]| sound.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(peak(&quieter) < peak(&dry) * 0.02, "{} against {}", peak(&quieter), peak(&dry));
}

/// One number, one EQ parameter: an `fts:eq` slot's number `n` and, in a
/// Signal chain, an `eq` block's `n` (after the instance's own numbers) are
/// both the `eq` contract's parameter `n`, by its id; and moving it moves
/// the sound the same way on both.
#[test]
fn an_eq_parameter_has_one_number_on_its_slot_and_in_a_signal_chain() {
    let contract = eq::parameters();
    let chain = signal::Chain::serial("eq", vec![signal::Block::signal("eq", "eq")]);
    let factories: [&dyn signal_dsp::BlockFactory; 1] = [&signal_dsp::BuiltinFactory];
    let options = signal_dsp::BuildOptions {
        sample_rate: 48_000.0,
        max_block: BLOCK as usize,
        port: None,
        factories: &factories,
        host: &signal_dsp::NoHost,
    };
    let (graph, report) = signal_dsp::graph::build(&chain, &options);
    assert!(report.all_active());
    let numbered = signal_engine::numbered(&graph);
    let block: Vec<&str> = numbered[signal_engine::HOST_PARAMETERS..]
        .iter()
        .map(|parameter| match parameter {
            signal_engine::SlotParameter::Block { spec, .. } => spec.id,
            signal_engine::SlotParameter::Host { .. } => panic!("the block's own, after the instance's"),
        })
        .collect();
    assert_eq!(block.len(), contract.len());
    for (n, (id, parameter)) in block.iter().zip(&contract).enumerate() {
        assert_eq!(parameters::ParameterId::name(*id), parameter.id, "number {n}");
    }

    // Number `output` all the way down (-36 dB): on the slot, and on the
    // chain's block (played by `signal-dsp` itself: an `fts:signal` slot
    // made from its state is silent here, a fault of its own).
    let output = eq::position(eq::id::OUTPUT).expect("the EQ has an output");
    let peak = |sound: &[f32]| sound.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:eq"));
    let before = peak(&from_the_start(&engine, 4_800));
    set_value(&engine, 10, output as u32, 0.0);
    settled(&engine);
    let on_the_slot = peak(&from_the_start(&engine, 4_800)) / before;

    let lowest = contract[output].plain(parameters::Normalized::new(0.0));
    let mut down = chain.clone();
    down.lanes[0].blocks[0].params.insert(block[output].into(), lowest);
    let play = |chain: &signal::Chain| {
        let (graph, _) = signal_dsp::graph::build(chain, &options);
        let (mut controller, mut processor) = signal_dsp::processor_pair();
        let _ = processor.install(graph);
        let mut left: Vec<f32> = (0..4_800).map(|i| if i % 1_000 == 0 { 0.5 } else { 0.0 }).collect();
        let mut right = left.clone();
        processor.process(&mut [&mut left[..], &mut right[..]], 2, 4_800, &[], &[]);
        controller.collect();
        peak(&left)
    };
    let in_the_chain = play(&down) / play(&chain);
    for ratio in [on_the_slot, in_the_chain] {
        assert!(
            (ratio - 10_f32.powf(-36.0 / 20.0)).abs() < 1e-4,
            "slot {on_the_slot}, chain {in_the_chain}"
        );
    }
}

/// Played a moment: a value just set is glided to, not stepped to.
fn settled(engine: &Engine) {
    drop(from_the_start(engine, 9_600));
}

#[test]
fn the_compressor_gate_and_limiter_are_built_in_and_take_their_slots_values() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:comp"));
    add(&engine, 1, slot(11, "fts:gate"));
    add(&engine, 1, slot(12, "fts:limiter"));
    // The gate opens in its Classic style (the plug-in's default): no
    // look-ahead.
    assert_eq!(
        statuses(&engine),
        [
            EffectStatus::Ready { name: "comp", latency: 0 },
            EffectStatus::Ready { name: "gate", latency: 0 },
            // Its true-peak switch starts on, and looks ahead.
            EffectStatus::Ready {
                name: "limiter",
                latency: 47
            },
        ]
    );
    let peak = |heard: &[f32]| heard.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let open = gate::position(gate::id::REDUCTION).expect("the gate has a reduction") as u32;
    set_value(&engine, 11, open, 1.0);
    let loud = peak(&from_the_start(&engine, 24_000));
    assert!(loud > 0.12, "the click comes through: {loud}");
    // The limiter's ceiling through the slot: its number in the `limiter`
    // contract's list, at its lowest (-20 dB).
    let ceiling = limiter::position(limiter::id::CEILING).expect("the limiter has a ceiling") as u32;
    set_value(&engine, 12, ceiling, 0.0);
    settled(&engine);
    let held = peak(&from_the_start(&engine, 24_000));
    assert!(held <= 0.1 + 1e-6 && held > 0.05, "held under -20 dB: {held}");
    // And the compressor's makeup, all the way down (-36 dB), is heard on
    // the second click (the core glides to a new makeup over a few ms).
    let makeup = comp::position(comp::id::MAKEUP).expect("the compressor has a makeup") as u32;
    set_value(&engine, 10, makeup, 0.0);
    let quiet = peak(&from_the_start(&engine, 48_000)[24_000..]);
    assert!(quiet < held * 0.1, "{quiet} against {held}");
}

#[test]
fn the_saturator_is_built_in_late_by_its_declared_latency_and_dry_at_mix_0() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:saturation"));
    // A triode plays at once (only a Bluebox's oversampling is late).
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            name: "saturation",
            latency: 0
        }]
    );
    let dry = dry(24_000);
    let heard = from_the_start(&engine, 24_000);
    assert_ne!(heard[..24_000], dry[..24_000], "a triode bends the click");
    // Its mix through the slot's parameters: the mix's number in the
    // `saturation` contract's list, all dry: the click itself.
    let mix = saturation::position(saturation::id::MIX).expect("the saturator has a mix") as u32;
    set_value(&engine, 10, mix, 0.0);
    settled(&engine);
    let later = from_the_start(&engine, 24_000);
    assert_eq!(later[..24_000], dry[..24_000]);
}

/// A capture written into `folder`: a one-cell LSTM `.nam` with fixed
/// weights (nam-engine's test capture), so no model file is needed.
fn capture_in(folder: &std::path::Path) -> std::path::PathBuf {
    const HIDDEN: usize = 3;
    let count = 4 * HIDDEN * (1 + HIDDEN) + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
    let weights: Vec<String> = (0..count).map(|k| format!("{:.6}", (k as f64 * 0.37).sin() * 0.6)).collect();
    let path = folder.join("amp.nam");
    std::fs::write(
        &path,
        format!(
            r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": 48000, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
            weights.join(", ")
        ),
    )
    .expect("write the capture");
    path
}

fn slot_with(id: u64, effect: &str, state: String) -> Block {
    Block {
        state: Some(state),
        ..slot(id, effect)
    }
}

/// The level of `samples` from 1,000 to 20,000 (the first click and after), as RMS.
fn level(samples: &[f32]) -> f64 {
    let part = &samples[1_000..20_000];
    (part.iter().map(|s| f64::from(*s) * f64::from(*s)).sum::<f64>() / part.len() as f64).sqrt()
}

#[test]
fn the_nam_and_the_amp_simulator_are_built_in_play_their_capture_and_follow_their_trims() {
    let folder = tempfile::tempdir().expect("a folder");
    let capture = capture_in(folder.path());
    let rig = serde_json::to_string(&amp_sim::Rig {
        amp: capture.display().to_string(),
        cab: None,
    })
    .expect("a rig");
    for (effect, name, state) in [("fts:nam", "nam", capture.display().to_string()), ("fts:amp-sim", "amp-sim", rig)] {
        let engine = engine(None);
        click_track(&engine, 1, 0.0);
        add(&engine, 1, slot_with(10, effect, state));
        assert_eq!(statuses(&engine), [EffectStatus::Ready { name, latency: 0 }]);
        let heard = from_the_start(&engine, 24_000);
        assert_ne!(heard, dry(24_000), "{effect}: the capture is heard");
        // The output trim, all the way down: 24 dB quieter.
        set_value(&engine, 10, nam::number::OUTPUT, 0.0);
        let down = from_the_start(&engine, 24_000);
        let ratio = level(&down) / level(&heard);
        assert!((ratio - 10_f64.powf(-24.0 / 20.0)).abs() < 1e-3, "{effect}: {ratio}");
    }
}

#[test]
fn a_nam_with_no_capture_is_unavailable_and_its_sound_passes_through() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot_with(10, "fts:nam", "/no/such/capture.nam".into()));
    assert!(matches!(statuses(&engine)[..], [EffectStatus::Unavailable { .. }]));
    assert_eq!(from_the_start(&engine, 24_000), dry(24_000));
}

#[test]
fn a_signal_blocks_slot_follows_its_values_numbered_as_the_signal_plugin() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:gain"));
    let peak = |samples: &[f32]| samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let loud = peak(&from_the_start(&engine, 4_800));
    assert!(loud > 0.1, "the click through the gain block");
    // Number 1 is the instance's output gain: at 0 it's -60 dB.
    set_value(&engine, 10, 1, 0.0);
    let quiet = peak(&from_the_start(&engine, 4_800));
    assert!(quiet < loud * 0.01, "{quiet} after the output gain went to -60 dB, {loud} before");
    // Taken off the slot, it's back at 0 dB.
    change(&engine, 10, |layer, block| ChainAction::ResetBlockParameter {
        layer,
        block,
        parameter: "1".into(),
    });
    assert_eq!(peak(&from_the_start(&engine, 4_800)), loud);
}

/// Two tracks clicking on the same beats, the first through `effect` set
/// to `before`, switched to `after` while playing (from the third beat): the
/// graph compensates the new latency from the block it takes effect, so the
/// second track's click lands on the first's, late by the graph's latency,
/// before and after: the master is the effect's track as it plays alone
/// plus the dry click that late, apart from the Δ frames of the move.
fn stays_aligned(effect: &str, before: &[ParamValue], after: &[ParamValue], latencies: (usize, usize)) {
    let play = |tracks: &[u64]| {
        let engine = engine(None);
        for track in tracks {
            click_track(&engine, *track, 0.0);
        }
        if tracks.contains(&1) {
            add(&engine, 1, with_values(slot(10, effect), before));
        }
        let mut heard = from_the_start(&engine, 36_000);
        if tracks.contains(&1) {
            for value in after.iter().filter(|value| !before.contains(value)) {
                set_value(&engine, 10, value.index, value.value);
            }
        }
        heard.extend(left(engine.render_wav(60_000).unwrap()));
        heard
    };
    let (both, alone, dry) = (play(&[1, 2]), play(&[1]), dry(96_000));
    assert!(dry.iter().any(|s| s.abs() > 0.1), "the click");
    let aligned = |from: usize, to: usize, late: usize| {
        for k in from..to {
            let expected = alone[k] + dry.get(k.wrapping_sub(late)).copied().unwrap_or(0.0);
            assert!(
                (both[k] - expected).abs() < 1e-5,
                "{effect}: frame {k}: {} against {expected} ({late} late)",
                both[k]
            );
        }
    };
    let (was, is) = latencies;
    aligned(0, 36_000, was);
    aligned(36_000 + was.abs_diff(is), 96_000, is);
}

fn value_of(parameters: &[parameters::Parameter], at: usize, plain: f64) -> ParamValue {
    ParamValue {
        index: at as u32,
        value: parameters[at].normalize(plain).get(),
    }
}

#[test]
fn two_tracks_stay_aligned_when_a_compressors_lookahead_changes_while_playing() {
    let (at, parameters) = (comp::position(comp::id::LOOKAHEAD).unwrap(), comp::parameters());
    // 2 ms is 96 frames, 8 ms 384.
    stays_aligned(
        "fts:comp",
        &[value_of(&parameters, at, 2.0)],
        &[value_of(&parameters, at, 8.0)],
        (96, 384),
    );
}

#[test]
fn deesser_latency_tracks_lookahead_and_split_oversampling() {
    let p = deesser::parameters();
    let settings = |ms, factor| {
        [
            value_of(&p, 1, 0.0),
            value_of(&p, 5, ms),
            value_of(&p, 8, 1.0),
            value_of(&p, 12, factor),
        ]
    };
    stays_aligned("fts:de-esser", &settings(2.0, 0.0), &settings(8.0, 1.0), (96, 395));
}

#[test]
fn two_tracks_stay_aligned_when_a_limiters_true_peak_switch_turns_while_playing() {
    let parameters = limiter::parameters();
    let at = limiter::position(limiter::id::TRUE_PEAK).unwrap();
    let (on, off) = ([value_of(&parameters, at, 1.0)], [value_of(&parameters, at, 0.0)]);
    stays_aligned("fts:limiter", &on, &off, (47, 0));
    stays_aligned("fts:limiter", &off, &on, (0, 47));
    // A song whose limiter says nothing of the switch has it on, as before.
    stays_aligned("fts:limiter", &[], &off, (47, 0));
}

#[test]
fn two_tracks_stay_aligned_when_a_gates_mode_changes_while_playing() {
    let (at, parameters) = (gate::position(gate::id::MODE).unwrap(), gate::parameters());
    let drum = value_of(&parameters, gate::position(gate::id::STYLE).unwrap(), 1.0);
    // The Drum style: a kick's 5 ms look-ahead (240 frames), a snare top's 1.5 ms (72).
    stays_aligned(
        "fts:gate",
        &[drum, value_of(&parameters, at, 0.0)],
        &[drum, value_of(&parameters, at, 1.0)],
        (240, 72),
    );
}

#[test]
fn two_tracks_stay_aligned_when_a_gate_moves_from_its_classic_style_to_drum_while_playing() {
    let parameters = gate::parameters();
    let style = gate::position(gate::id::STYLE).unwrap();
    // Classic plays at once; Drum on a kick 5 ms (240 frames) late.
    stays_aligned(
        "fts:gate",
        &[value_of(&parameters, style, 0.0)],
        &[value_of(&parameters, style, 1.0)],
        (0, 240),
    );
}

#[test]
fn compressor_ducks_from_channels_three_and_four_and_reports_only_its_own_trace() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    click_track(&engine, 2, 0.0);
    let parameters = comp::parameters();
    let setting = |id, plain| value_of(&parameters, comp::position(id).unwrap(), plain);
    add(
        &engine,
        2,
        with_values(
            slot(20, "fts:comp"),
            &[
                setting(comp::id::DUCKING, 1.0),
                setting(comp::id::THRESHOLD, -48.0),
                setting(comp::id::ATTACK, 0.01),
                setting(comp::id::RATIO, 10.0),
            ],
        ),
    );
    let route = |action| engine.project.execute(ProjectAction::Routing(action)).unwrap();
    route(routing::RoutingAction::SetParentSend {
        track: TrackId(1),
        on: false,
    });
    let dry = from_the_start(&engine, 12_000);
    assert!(
        engine
            .compressor_meters(20)
            .unwrap()
            .unwrap()
            .history
            .iter()
            .all(|p| p.gr_db == 0.0)
    );
    let send = routing::Send {
        tap: routing::Tap::PreFx,
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
    };
    route(routing::RoutingAction::AddSend { send });
    let ducked = from_the_start(&engine, 12_000);
    let energy = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
    assert!(energy(&ducked) < 0.5 * energy(&dry));
    let trace = engine.compressor_meters(20).unwrap().unwrap();
    assert!(trace.history.iter().any(|p| p.gr_db > 10.0 && p.output_db < p.input_db));
    assert!(engine.compressor_meters(21).unwrap().is_none());
}

#[test]
fn a_gate_keyed_by_a_send_into_its_tracks_channels_3_and_4_opens_on_the_key() {
    // Track 2 plays the click through a gate keyed by its sidechain; its
    // own click is under the gate's threshold, so only the key opens it.
    // Track 1 holds the click too and sends it, pre-FX, into track 2's
    // channels 3/4; it doesn't reach the master itself.
    let parameters = gate::parameters();
    let at = |id: &str| gate::position(id).unwrap();
    let gate = with_values(
        slot(20, "fts:gate"),
        &[
            value_of(&parameters, at(gate::id::KEY), 1.0),
            value_of(&parameters, at(gate::id::THRESHOLD), -20.0),
        ],
    );
    let render = |keyed: bool| {
        let engine = engine(None);
        click_track(&engine, 1, 0.0);
        click_track(&engine, 2, 0.0);
        add(&engine, 2, gate.clone());
        engine
            .project
            .execute(ProjectAction::Routing(routing::RoutingAction::SetParentSend {
                track: TrackId(1),
                on: false,
            }))
            .unwrap();
        if keyed {
            let send = routing::Send {
                tap: routing::Tap::PreFx,
                to: routing::Destination::Track {
                    track: TrackId(2),
                    channels: routing::Channels { start: 2, count: 2 },
                },
                ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
            };
            engine
                .project
                .execute(ProjectAction::Routing(routing::RoutingAction::AddSend { send }))
                .unwrap();
        }
        from_the_start(&engine, 24_000)
    };
    let peak = |heard: &[f32]| heard.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let (shut, opened) = (render(false), render(true));
    assert!(peak(&shut) < 1e-4, "no key: the gate stays shut ({})", peak(&shut));
    assert!(peak(&opened) > 0.1, "keyed by the send: it opens ({})", peak(&opened));
}

/// The click on tracks 1 and 2, track 2's through a gate its own click is
/// too quiet to open, keyed by what track 1 sends into its channels 3 and 4
/// before its fader; the gate's block says `key`, and `late_on` has a
/// compressor doing nothing but looking 2 ms ahead first in its chain. Built
/// in one step, as a session opens or renders. What's heard is track 2.
fn keyed_gate(key: Option<&str>, late_on: Option<u64>) -> Vec<f32> {
    let (gates, comps) = (gate::parameters(), comp::parameters());
    let on_gate = |id: &str, plain| value_of(&gates, gate::position(id).unwrap(), plain);
    let on_comp = |id: &str, plain| value_of(&comps, comp::position(id).unwrap(), plain);
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    click_track(&engine, 2, 0.0);
    let on = |track, block| {
        let action = ChainAction::AddBlock {
            layer: MAIN.into(),
            block,
            at: None,
        };
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(track)),
            action,
        })
    };
    let ahead = [
        on_comp(comp::id::LOOKAHEAD, 2.0),
        on_comp(comp::id::THRESHOLD, 0.0),
        on_comp(comp::id::RATIO, 1.0),
    ];
    let mut song: Vec<ProjectAction> = late_on
        .map(|track| on(track, with_values(slot(10, "fts:comp"), &ahead)))
        .into_iter()
        .collect();
    let gate = with_values(
        slot(20, "fts:gate"),
        &[on_gate(gate::id::KEY, 1.0), on_gate(gate::id::THRESHOLD, -20.0)],
    );
    song.push(on(
        2,
        Block {
            key: key.map(str::to_owned),
            ..gate
        },
    ));
    song.push(
        routing::RoutingAction::SetParentSend {
            track: TrackId(1),
            on: false,
        }
        .into(),
    );
    let to = routing::Destination::Track {
        track: TrackId(2),
        channels: routing::Channels { start: 2, count: 2 },
    };
    let send = routing::Send {
        tap: routing::Tap::PreFader,
        ..routing::Send::new(routing::SendId(1), TrackId(1), to)
    };
    song.push(routing::RoutingAction::AddSend { send }.into());
    engine.project.execute_all(song).unwrap();
    from_the_start(&engine, 24_000)
}

/// A built-in that says it listens to the sidechain hears it, as one that
/// says nothing does when it's the first that could: with two on a track,
/// saying so is how the second is keyed. (It was run as a chain listening to
/// a layer called `sidechain`, which there is none of, and never opened.)
#[test]
fn a_built_in_marked_for_the_sidechain_is_keyed_by_the_channels_it_names() {
    let peak = |heard: &[f32]| heard.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let unmarked = keyed_gate(None, None);
    assert!(peak(&unmarked) > 0.1, "keyed: it opens ({})", peak(&unmarked));
    for key in ["sidechain", "sidechain:3-4"] {
        assert_eq!(keyed_gate(Some(key), None), unmarked, "{key}");
    }
    let other = keyed_gate(Some("sidechain:5-6"), None);
    assert!(
        peak(&other) < 1e-4,
        "it listens to 5 and 6, and nothing is sent there ({})",
        peak(&other)
    );
    // A compressor before it takes a key too: marked, the gate gets it.
    let second = keyed_gate(Some("sidechain"), Some(2));
    assert!(peak(&second) > 0.1, "the second effect on the track, keyed ({})", peak(&second));
}

/// The key and the sound it opens meet on the same frame whichever of them
/// comes late: 2 ms of look-ahead (96 frames) on the track the key comes
/// from moves what's heard by its 96 frames and changes nothing else.
#[test]
fn a_keyed_gate_opens_on_the_sample_when_its_key_is_late() {
    const LATE: usize = 96;
    let (plain, heard) = (keyed_gate(Some("sidechain"), None), keyed_gate(Some("sidechain"), Some(1)));
    let worst = heard[LATE..]
        .iter()
        .zip(&plain)
        .map(|(heard, plain)| (heard - plain).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-3, "off by {worst}");
    assert!(heard[..LATE].iter().all(|s| s.abs() < 1e-4), "nothing before it");
}

/// Soloing the gated track keeps its key: the track keying it isn't
/// soloed, yet it feeds the gate (`mixer`'s solo rule, old `with_keys`):
/// soloing a kick mic doesn't shut the gate its trigger keys. (Before,
/// the key's track was Off under the solo and its key send silenced.)
#[test]
fn soloing_a_gated_track_keeps_the_key_that_opens_it() {
    let parameters = gate::parameters();
    let at = |id: &str| gate::position(id).unwrap();
    let gate = with_values(
        slot(20, "fts:gate"),
        &[
            value_of(&parameters, at(gate::id::KEY), 1.0),
            value_of(&parameters, at(gate::id::THRESHOLD), -20.0),
        ],
    );
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    click_track(&engine, 2, 0.0);
    add(&engine, 2, gate);
    let send = routing::Send {
        tap: routing::Tap::PreFx,
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
    };
    engine
        .project
        .execute(ProjectAction::Routing(routing::RoutingAction::AddSend { send }))
        .unwrap();
    engine
        .project
        .execute(ProjectAction::Mixer(mixer::MixerAction::SetSolo {
            id: TrackId(2),
            soloed: true,
        }))
        .unwrap();
    let state = engine.project.state();
    assert_eq!(
        state.mixer.pass(&state.tracks, &state.routing, TrackId(1)),
        mixer::Pass::Feed,
        "the key feeds, unheard"
    );
    let heard = from_the_start(&engine, 24_000);
    let peak = heard.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(peak > 0.1, "the soloed track's gate opens on its key ({peak})");
    // Track 1's own click isn't heard: only the gated track's comes through.
    assert!(peak < 0.75, "the key itself isn't heard beside it ({peak})");
}

#[test]
fn two_tracks_stay_aligned_when_a_saturator_moves_to_a_bluebox_while_playing() {
    let (at, parameters) = (saturation::position(saturation::id::PROFILE).unwrap(), saturation::parameters());
    let bluebox = saturation::profiles::profile_index("bluebox").unwrap() as f64;
    // A triode at once; a Bluebox's oversampling 37 frames late.
    stays_aligned(
        "fts:saturation",
        &[value_of(&parameters, at, 0.0)],
        &[value_of(&parameters, at, bluebox)],
        (0, 37),
    );
}

#[test]
fn two_tracks_stay_aligned_when_a_pitch_shifters_engine_changes_while_playing() {
    let (at, parameters) = (pitch::position(pitch::id::ENGINE).unwrap(), pitch::parameters());
    let latencies = pitch_engine::latencies(time::SampleRate::constant(48_000));
    // PSOLA, then the phase vocoder.
    stays_aligned(
        "fts:pitch",
        &[value_of(&parameters, at, 0.0)],
        &[value_of(&parameters, at, 3.0)],
        (latencies[0] as usize, latencies[3] as usize),
    );
}

#[test]
fn two_tracks_stay_aligned_when_an_eq_band_turns_spectral_while_playing() {
    let parameters = eq::parameters();
    // Band 1's on (field 0), dynamic range (7) and spectral switch (12).
    let (on, range, spectral) = (eq::STAGE_PARAMETERS, eq::STAGE_PARAMETERS + 7, eq::STAGE_PARAMETERS + 12);
    let latency = eq_engine::spectral_latency(time::SampleRate::constant(48_000), BLOCK) as usize;
    let before = [value_of(&parameters, on, 1.0), value_of(&parameters, range, -6.0)];
    let after = [before[0], before[1], value_of(&parameters, spectral, 1.0)];
    stays_aligned("fts:eq", &before, &after, (0, latency));
}

/// When a synced quarter-note delay, all wet, first sounds the click on
/// frame 0, the song at `bpm` (the song's tempo is the transport's:
/// `song_transport`).
fn first_repeat_at(bpm: f64) -> usize {
    let engine = engine(None);
    engine.project.execute(tempo_map::TempoAction::SetSongTempo { bpm }.into()).unwrap();
    click_track(&engine, 1, 0.0);
    let parameters = delay::parameters();
    let at = |name: &str| delay::position(name).expect("a delay parameter");
    // A straight quarter's place among the note values (`dsp_core::time::MusicalTime::ALL`:
    // whole, half, quarter, each straight, dotted, triplet; delay-engine's tests use the type).
    let quarter = 6;
    let params = vec![
        value_of(&parameters, at(delay::id::TIME_SYNC), 1.0),
        value_of(&parameters, at(delay::id::LINK), 1.0),
        value_of(&parameters, at(delay::id::NOTE_LEFT), quarter as f64),
        value_of(&parameters, at(delay::id::MIX), 1.0),
    ];
    add(&engine, 1, with_values(slot(10, "fts:delay"), &params));
    let heard = from_the_start(&engine, 60_000);
    heard.iter().position(|sample| sample.abs() > 1e-4).expect("a repeat")
}

#[test]
fn a_synced_delay_follows_the_transports_tempo() {
    // A quarter note at 48 kHz: 24,000 frames at 120 bpm, 48,000 at 60
    // (where the click itself comes on the beat after, at 48,000, too).
    assert!((24_000..24_010).contains(&first_repeat_at(120.0)), "{}", first_repeat_at(120.0));
    assert!((48_000..48_010).contains(&first_repeat_at(60.0)), "{}", first_repeat_at(60.0));
}

/// One hit, the click on track 1 at 0.3 s (frame 14,400: inside a block),
/// through a drum trigger; a synth on track 2; and (when `sent`) a MIDI
/// send from 1 to 2. What's heard up to before the next click, and the
/// effects' statuses.
fn triggering(sent: bool) -> (Vec<f32>, Vec<EffectStatus>) {
    let engine = engine(None);
    click_track(&engine, 1, 0.3);
    add(&engine, 1, slot(10, "fts:drum-trigger"));
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Synth"),
            }
            .into(),
        )
        .unwrap();
    add(&engine, 2, slot(20, "fts:synth"));
    if sent {
        let send = routing::Send {
            audio: None,
            midi: Some(routing::MidiRoute::default()),
            ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
        };
        engine
            .project
            .execute(ProjectAction::Routing(routing::RoutingAction::AddSend { send }))
            .unwrap();
    }
    (from_the_start(&engine, 38_000), statuses(&engine))
}

#[test]
fn a_drum_triggers_hits_play_an_instrument_on_another_track_in_time_with_the_drum() {
    let (both, statuses) = triggering(true);
    let (drum, _) = triggering(false);
    let first = |heard: &[f32]| heard.iter().position(|sample| sample.abs() > 1e-6).expect("a sound");
    // The trigger finds a hit 1 ms (48 frames) after its onset and says so;
    // the graph puts every track that late.
    assert_eq!(
        statuses,
        [
            EffectStatus::Ready {
                name: "drum-trigger",
                latency: 48
            },
            EffectStatus::Ready { name: "synth", latency: 0 }
        ]
    );
    let hit = first(&drum);
    assert_eq!(hit, 14_400 + 48, "the drum, compensated");
    // The synth alone (what the send added) starts on the hit: on the
    // frame its note starts, or a frame or two after (its oscillator starts at 0).
    let synth: Vec<f32> = both.iter().zip(&drum).map(|(both, drum)| both - drum).collect();
    let note = first(&synth);
    assert!((hit..hit + 4).contains(&note), "the note at {note}, the hit at {hit}");
}

#[test]
fn two_tracks_stay_aligned_when_a_drum_triggers_sensitivity_changes_while_playing() {
    let (at, parameters) = (
        drum_trigger::position(drum_trigger::id::SENSITIVITY).unwrap(),
        drum_trigger::parameters(),
    );
    // 1 ms is 48 frames, 5 ms 240.
    stays_aligned(
        "fts:drum-trigger",
        &[value_of(&parameters, at, 1.0)],
        &[value_of(&parameters, at, 5.0)],
        (48, 240),
    );
}

/// An envelope drawn on one of our effects is heard as that value set by
/// hand, and taken off, the effect sounds as it's set again.
#[test]
fn an_envelope_on_our_own_effect_moves_it() {
    for (effect, parameters, name, position) in [
        ("fts:comp", comp::parameters(), "makeup", 0.1),
        ("fts:gate", gate::parameters(), "threshold", 1.0),
        ("fts:reverb", reverb::parameters(), "mix", 0.9),
        ("fts:delay", delay::parameters(), "mix", 0.0),
    ] {
        let index = parameters
            .iter()
            .position(|parameter| parameter.id == parameters::ParameterId::name(name))
            .expect("one of its parameters") as u32;
        let engine = engine(None);
        click_track(&engine, 1, 0.0);
        add(&engine, 1, slot(10, effect));
        let set = from_the_start(&engine, 24_000);
        let envelope = automation::Envelope {
            points: vec![curve::Point::new(0.0, position)],
            ..automation::Envelope::new(
                automation::EnvelopeId(1),
                automation::Target::Parameter {
                    slot: effect_chains::BlockId(10),
                    index,
                },
            )
        };
        let execute = |action| engine.project.execute(ProjectAction::Automation(action)).unwrap();
        execute(automation::AutomationAction::AddEnvelope { envelope });
        let moved = from_the_start(&engine, 24_000);
        assert!(loudest(&set) > 0.01, "{effect}: the click sounds");
        assert!(apart(&moved, &set) > 0.01, "{effect}'s {name}: its envelope isn't heard");
        execute(automation::AutomationAction::RemoveEnvelope {
            id: automation::EnvelopeId(1),
        });
        // Past what was still ringing.
        let _ = from_the_start(&engine, 96_000);
        let again = from_the_start(&engine, 24_000);
        assert!(
            apart(&again, &set) < apart(&again, &moved),
            "{effect}: as it's set again, but for what still rings"
        );
    }
}

/// REAPER's bypass envelope on an FX decides whether it's bypassed, over
/// its bypass button (the Coco mix's Overheads: Saturn 2 switched off, its
/// envelope playing it): a −6 dB gain switched off, its bypass envelope at
/// 0, is heard; at 1 it's the dry sound.
#[test]
fn a_slots_bypass_envelope_decides_over_its_own_on() {
    let render = |bypass: f64| {
        let engine = engine(None);
        click_track(&engine, 1, 0.0);
        let mut block = slot(10, "fts:gain");
        block.params.insert("gain".into(), -6.0);
        add(&engine, 1, block);
        set_on(&engine, 10, false);
        let envelope = automation::Envelope {
            points: vec![curve::Point::new(0.0, bypass)],
            ..automation::Envelope::new(
                automation::EnvelopeId(1),
                automation::Target::Parameter {
                    slot: effect_chains::BlockId(10),
                    index: automation::SLOT_BYPASS,
                },
            )
        };
        engine
            .project
            .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }))
            .unwrap();
        from_the_start(&engine, 48_000)
    };
    let dry = dry(48_000);
    let (playing, bypassed) = (render(0.0), render(1.0));
    // The second beat, past the slot's fade in from off.
    let loudest = |heard: &[f32]| heard[20_000..].iter().fold(0f32, |most, sample| most.max(sample.abs()));
    assert!(loudest(&dry) > 0.1, "the click sounds");
    assert_eq!(bypassed[20_000..], dry[20_000..], "bypassed by its envelope: the dry sound");
    let ratio = loudest(&playing) / loudest(&dry);
    assert!(
        (ratio - 10f32.powf(-6.0 / 20.0)).abs() < 1e-3,
        "played by its envelope: -6 dB ({ratio})"
    );
}

/// Bypassing a latent effect keeps its latency, as REAPER keeps a
/// bypassed FX's: nothing moves in time, the bypassed track is its dry
/// sound as late as the effect made it, and the track beside it stays
/// with it (a REAPER project's bypassed lookahead plays where REAPER plays it).
#[test]
fn bypassing_a_latent_effect_while_playing_keeps_its_latency() {
    // A compressor looking 2 ms (96 frames) ahead on track 1, the click on
    // both tracks; bypassed between the second beat and the third.
    let (at, parameters) = (comp::position(comp::id::LOOKAHEAD).unwrap(), comp::parameters());
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    click_track(&engine, 2, 0.0);
    add(&engine, 1, with_values(slot(10, "fts:comp"), &[value_of(&parameters, at, 2.0)]));
    assert_eq!(engine.latency().unwrap(), 96);
    let mut heard = from_the_start(&engine, 36_000);
    set_on(&engine, 10, false);
    heard.extend(left(engine.render_wav(60_000).unwrap()));
    assert_eq!(engine.latency().unwrap(), 96, "a bypassed slot keeps its latency");
    let dry = dry(96_000);
    // On: the second beat lands 96 frames late on both tracks.
    let onset = |from: usize| from + heard[from..].iter().position(|s| s.abs() > 1e-6).unwrap();
    assert_eq!(onset(23_000), 24_096);
    // Bypassed: the third and fourth beats as late, both tracks dry: the
    // click twice over, 96 frames after its frame.
    for k in 47_096..96_000 {
        assert!(
            (heard[k] - 2.0 * dry[k - 96]).abs() < 1e-6,
            "frame {k}: {} against {}",
            heard[k],
            2.0 * dry[k - 96]
        );
    }
    set_on(&engine, 10, true);
    assert_eq!(engine.latency().unwrap(), 96);
}

/// A description written before chains (its effects as `fx` slot lists,
/// no `effects`) opens to the same chains and plays what they play: the
/// project's mapping (`From<Parts>`, through `effect_chains::slots::
/// block_of`), heard through the engine.
#[test]
fn a_description_with_slots_only_opens_and_plays_as_its_chains() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:reverb"));
    add(
        &engine,
        1,
        with_values(slot(11, "clap:com.example.gain"), &[ParamValue { index: 1, value: 1.0 }]),
    );
    set_on(&engine, 10, false);
    set_on(&engine, 10, true);
    let heard = from_the_start(&engine, 48_000);
    // As a build from before chains wrote it: no `effects`, the same
    // effects as `fx` slot lists.
    let mut written = serde_json::to_value(engine.project.state()).unwrap();
    assert!(written.get("fx").is_none(), "written as chains only: {written}");
    let slots = serde_json::to_value(effect_chains::slots::flat_view(&engine.project.state().effects).chains()).unwrap();
    assert_eq!(slots[0]["slots"].as_array().map(Vec::len), Some(2), "{slots}");
    written.as_object_mut().unwrap().remove("effects");
    written["fx"] = slots;
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("old.json");
    std::fs::write(&old, serde_json::to_string(&written).unwrap()).unwrap();
    let opened = self::engine(Some(&host));
    opened.open(&old).unwrap();
    assert_eq!(opened.project.state().effects, engine.project.state().effects);
    let played = from_the_start(&opened, 48_000);
    assert!(played.iter().zip(&dry(48_000)).any(|(a, b)| a != b), "its effects are heard");
    if let Some(k) = played.iter().zip(&heard).position(|(a, b)| a.to_bits() != b.to_bits()) {
        panic!("first difference at sample {k}: {} against {}", played[k], heard[k]);
    }
}

/// An amp, a capture player or a cabinet put on a track before its file is
/// chosen runs: the track sounds as it did, and nothing is reported. One
/// whose file is gone is still reported.
#[test]
fn an_effect_whose_file_is_not_chosen_yet_passes_its_sound() {
    let dry = dry(24_000);
    let playing = |block: Block| {
        let engine = engine(None);
        click_track(&engine, 1, 0.0);
        add(&engine, 1, block);
        (statuses(&engine), from_the_start(&engine, 24_000))
    };
    let turned = |mut block: Block, key: &str| {
        block.params.insert(key.into(), -6.0);
        block
    };
    let waiting = [
        slot(10, "fts:nam"),
        slot(10, "fts:amp-sim"),
        slot(10, "fts:cab"),
        turned(slot(10, "fts:cab"), "level"),
        slot_with(10, "fts:amp-sim", r#"{"cab":"/nowhere/2x12.wav"}"#.into()),
    ];
    for block in waiting {
        let what = format!("{:?} {:?} {:?}", block.kind, block.params, block.state);
        let (statuses, heard) = playing(block);
        assert!(matches!(statuses.as_slice(), [EffectStatus::Ready { .. }]), "{what}: {statuses:?}");
        assert!(
            heard.iter().zip(&dry).all(|(a, b)| a.to_bits() == b.to_bits()),
            "{what}: the sound it was given"
        );
    }
    let mut gone = slot(10, "fts:cab");
    gone.asset = Some(signal::AssetRef::path("/nowhere/2x12.wav"));
    let lost = [
        gone,
        slot_with(10, "fts:nam", "/nowhere/amp.nam".into()),
        slot_with(10, "fts:amp-sim", r#"{"amp":"/nowhere/amp.nam"}"#.into()),
    ];
    for block in lost {
        let what = format!("{:?}", block.kind);
        let (statuses, _) = playing(block);
        assert!(
            matches!(statuses.as_slice(), [EffectStatus::Unavailable { .. }]),
            "{what}: {statuses:?}"
        );
    }
}

#[test]
fn every_built_in_effect_sounds_the_same_at_the_devices_block_and_the_guards() {
    let folder = tempfile::tempdir().unwrap();
    let capture = capture_in(folder.path()).display().to_string();
    let rig = serde_json::to_string(&amp_sim::Rig {
        amp: capture.clone(),
        cab: None,
    })
    .unwrap();
    for &name in studio_parts::built_in_effects::ENGINES.iter().chain(crate::registry::BLOCKS) {
        let effect = format!("fts:{name}");
        let slot = match name {
            "nam" => slot_with(10, &effect, capture.clone()),
            "amp-sim" => slot_with(10, &effect, rig.clone()),
            _ => slot(10, &effect),
        };
        let make = |block| {
            let engine = studio_parts::start(Config {
                output: Output::Offline,
                block_frames: block,
                ..Config::default()
            })
            .unwrap();
            click_track(&engine, 1, 0.0);
            add(&engine, 1, slot.clone());
            engine
        };
        if name == "mic-modeling"
            && matches!(statuses(&make(128)).as_slice(),
            [EffectStatus::Unavailable { why: Unmade::Failed {why, ..} }] if why.contains("no model"))
        {
            eprintln!("mic-modeling unavailable: private model files missing");
            continue;
        }
        super::audio_across_blocks(name, |block| {
            let engine = make(block);
            assert!(
                matches!(statuses(&engine).as_slice(), [EffectStatus::Ready { .. }]),
                "{effect}: {:?}",
                statuses(&engine)
            );
            engine
        });
    }
}

#[test]
fn audio_items_sound_the_same_across_blocks() {
    let sine = super::instruments::Sine::new();
    let path = sine.spec.with_file_name("sine.wav");
    super::audio_across_blocks("stretched audio", |block| {
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            block_frames: block,
            ..Config::default()
        })
        .unwrap();
        let id = TrackId(1);
        let mut item = audio_item::AudioItem::new(path.display().to_string()).item(ItemId(1), id, 0.0125, 0.8);
        item.preserve_pitch = true;
        item.stretch_markers = [(0., 0.), (0.0419375, 0.0419375), (0.06964583333333333, 0.064125)]
            .into_iter()
            .map(|(at, source)| item::StretchMarker::new(at, source))
            .collect();
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(id, "Stretch"),
                }
                .into(),
                ItemAction::AddItem { item }.into(),
            ])
            .unwrap();
        engine
    });
}

/// `plugin_query.<name>` run with `fields`, as a person's request.
fn ask(engine: &Engine, name: &str, mut fields: serde_json::Value) -> Result<Option<serde_json::Value>, actions::Refusal> {
    fields["action"] = serde_json::json!(name);
    let body: action_call::Value = serde_json::from_value(fields).expect("an object");
    let action = actions::Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}"));
    engine.run(actions::Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// The one instance the engine made in `host`.
fn the_one_instance(host: &FakeHost) -> plugin_host::InstanceId {
    (0..16)
        .map(plugin_host::InstanceId)
        .find(|instance| host.instance(*instance).is_ok())
        .expect("the engine made an instance")
}

/// It would stay silent (or dry) till the song is opened again.
#[test]
fn a_plug_in_that_crashes_is_made_again_until_it_is_blocked() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let mut instance = the_one_instance(&host);
    for _ in 1..plugin_host::CRASHES_TO_BLOCK {
        host.crash(instance, "it fell over").unwrap();
        engine.report();
        assert!(
            matches!(statuses(&engine)[..], [EffectStatus::Ready { .. }]),
            "{:?}",
            statuses(&engine)
        );
        let again = (0..16)
            .map(plugin_host::InstanceId)
            .rfind(|instance| host.instance(*instance).is_ok())
            .unwrap();
        assert_ne!(again, instance, "another one");
        instance = again;
    }
    host.crash(instance, "it fell over").unwrap();
    engine.report();
    let made = engine.effects_made();
    assert!(
        matches!(statuses(&engine)[..], [EffectStatus::Unavailable { .. }]),
        "{:?}",
        statuses(&engine)
    );
    engine.report();
    assert_eq!(engine.effects_made(), made, "not tried for ever");
}

/// One that fell over as its song came in stayed silent until the song was
/// opened again. It's made once more, not at every report for ever.
#[test]
fn a_plug_in_that_crashes_as_it_is_made_is_made_once_more() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    host.crash_as_made(1);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    assert!(matches!(statuses(&engine)[..], [EffectStatus::Unavailable { .. }]));
    engine.report();
    assert!(matches!(statuses(&engine)[..], [EffectStatus::Ready { .. }]));

    let host = Arc::new(FakeHost::new());
    let engine = self::engine(Some(&host));
    click_track(&engine, 1, 0.0);
    host.crash_as_made(9);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    engine.report();
    let made = engine.effects_made();
    engine.report();
    assert!(matches!(statuses(&engine)[..], [EffectStatus::Unavailable { .. }]));
    assert_eq!(engine.effects_made(), made, "not tried for ever");
}

/// Asking what a plug-in changed is a round trip to a sandboxed one's
/// process, every few milliseconds: only an instance whose editor is open
/// is asked (a mix's hundreds were, and a render's copy doubled them).
#[test]
fn only_an_instance_whose_editor_is_open_is_asked_what_it_changed() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let instance = the_one_instance(&host);
    let gain = host.parameters(instance).unwrap()[0].id.clone();
    let touched_then_ticked = || {
        host.touch(instance, gain.clone(), parameters::Normalized::new(0.25)).unwrap();
        engine.writing_tick();
        !host.changes(instance).unwrap().is_empty()
    };
    assert!(touched_then_ticked(), "not asked while its editor is closed");
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    assert!(!touched_then_ticked(), "asked while its editor is open");
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    assert!(touched_then_ticked(), "not asked once it's closed again");
}

#[test]
fn a_hosted_plug_ins_editor_opens_and_closes_by_its_slot() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let opened = ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    assert!(opened.is_some(), "its window's token");
    assert_eq!(
        ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap(),
        opened,
        "open already: the same window"
    );
    assert_eq!(
        ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap(),
        Some(serde_json::Value::Null)
    );
    assert_eq!(
        ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})),
        Err(actions::Refusal::PluginHost(PluginError::EditorClosed))
    );
    assert_eq!(
        ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 99})),
        Err(actions::Refusal::PluginHost(PluginError::NoSuchPlugin { id: "slot 99".into() }))
    );
}

/// What a track whose channels 3 and 4 a key fills sends on: its own
/// channels 1 and 2 only, as REAPER sends a track's first pair to its
/// parent. Track 1 holds the click and sends it, post-fader, into silent
/// track 2's channels 3/4 (its parent send off); track 2 holds `effect`,
/// or nothing. The Coco mix keys every instrument folder's Pro-Q 4 with
/// the lead vocal so: heard, each folder had the vocal in it.
fn a_key_alone(effect: Option<&str>) -> Vec<f32> {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Keyed"),
            }
            .into(),
        )
        .unwrap();
    if let Some(effect) = effect {
        add(&engine, 2, slot(20, effect));
    }
    let route = |action| engine.project.execute(ProjectAction::Routing(action)).unwrap();
    route(routing::RoutingAction::SetParentSend {
        track: TrackId(1),
        on: false,
    });
    let send = routing::Send {
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
    };
    route(routing::RoutingAction::AddSend { send });
    from_the_start(&engine, 24_000)
}

#[test]
fn a_key_into_channels_3_and_4_of_a_track_with_no_effect_isnt_heard() {
    let peak = a_key_alone(None).iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(peak < 1e-6, "the key reached the master ({peak})");
}

#[test]
fn a_key_into_channels_3_and_4_of_a_track_with_a_hosted_plug_in_isnt_heard() {
    let peak = a_key_alone(Some("clap:com.example.gain"))
        .iter()
        .fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(peak < 1e-6, "the key reached the master ({peak})");
}

/// The Coco mix's BGVs, as its folder is routed: its parent send off, its
/// channels 1/2 sent to a bus (`AUXRECV`'s source channels 0). The key on
/// its channels 3/4 doesn't go with them.
#[test]
fn a_key_into_channels_3_and_4_isnt_sent_on_by_a_send_of_channels_1_and_2() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    for (id, name) in [(2, "BGVs"), (3, "BGV BUS")] {
        engine
            .project
            .execute(
                TrackAction::AddTrack {
                    track: Track::new(TrackId(id), name),
                }
                .into(),
            )
            .unwrap();
    }
    let route = |action| engine.project.execute(ProjectAction::Routing(action)).unwrap();
    route(routing::RoutingAction::SetParentSend {
        track: TrackId(1),
        on: false,
    });
    route(routing::RoutingAction::SetParentSend {
        track: TrackId(2),
        on: false,
    });
    let key = routing::Send {
        to: routing::Destination::Track {
            track: TrackId(2),
            channels: routing::Channels { start: 2, count: 2 },
        },
        ..routing::Send::to_track(routing::SendId(1), TrackId(1), TrackId(2))
    };
    let bus = routing::Send {
        audio: Some(routing::Channels { start: 0, count: 2 }),
        ..routing::Send::to_track(routing::SendId(2), TrackId(2), TrackId(3))
    };
    route(routing::RoutingAction::AddSend { send: key });
    route(routing::RoutingAction::AddSend { send: bus });
    let peak = from_the_start(&engine, 24_000).iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(peak < 1e-6, "the key reached the master through the bus ({peak})");
}

/// A hosted plug-in's sound that answers every block with silence, as one
/// with no licence on this computer does (FabFilter's, a trial ended).
struct Muted;

const MUTED_PORTS: &[processor::Port] = &[
    processor::Port::input::<audio::Audio>("in"),
    processor::Port::output::<audio::Audio>("out"),
];

impl processor::Processor for Muted {
    fn name(&self) -> &'static str {
        "muted"
    }

    fn ports(&self) -> &[processor::Port] {
        MUTED_PORTS
    }

    fn process(&mut self, block: &time::Block, _inputs: &processor::Inputs<'_>, outputs: &mut processor::Outputs<'_>) {
        if let Some(out) = outputs.get_mut::<audio::Audio>(0) {
            for channel in 0..out.channels() {
                out.channel_mut(channel)[..block.frames as usize].fill(0.0);
            }
        }
    }
}

/// An engine whose hosted plug-ins all sound as `Muted`.
fn engine_with_muted_plug_ins(host: &Arc<FakeHost>) -> Engine {
    let hosting = Hosting {
        host: Arc::clone(host) as plugin_host::PluginHostRef,
        sound: Box::new(|_, _, _| Ok(Box::new(Muted) as Box<dyn processor::Processor>)),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
    };
    let config = Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    };
    studio_parts::start_hosting(
        Config {
            transport: super::already_playing(&config),
            ..config
        },
        Some(hosting),
    )
    .expect("the offline output always opens")
}

#[test]
fn a_hosted_plug_in_that_hears_sound_and_puts_out_only_silence_is_said() {
    let host = Arc::new(FakeHost::new());
    let engine = engine_with_muted_plug_ins(&host);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    assert!(engine.silent_plugins().is_empty(), "nothing heard yet");
    // Three seconds of the click into it, and nothing out.
    let heard = from_the_start(&engine, 3 * 48_000);
    assert!(heard.iter().all(|sample| *sample == 0.0));
    engine.report();
    let silent = engine.silent_plugins();
    assert_eq!(silent.len(), 1, "{silent:?}");
    let said = &silent[0];
    assert_eq!(
        (said.plugin.as_str(), said.name.as_str(), said.track, said.track_name.as_deref()),
        ("clap:com.example.gain", "clap:com.example.gain", Some(TrackId(1)), Some("Click"))
    );
    assert!(said.seconds >= silence_watch::SAY_AFTER_SECONDS && said.seconds <= 3.0, "{said:?}");
}

#[test]
fn a_hosted_plug_in_that_sounds_is_never_said_silent() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let heard = from_the_start(&engine, 3 * 48_000);
    assert!(heard.iter().any(|sample| *sample != 0.0));
    engine.report();
    assert!(engine.silent_plugins().is_empty());
}

/// A session with the fake gain on track 1, its window open, moved there
/// to 0.25: the engine, the host, the instance, the parameter, its value
/// before and the folder.
fn a_window_edit() -> (
    Engine,
    Arc<FakeHost>,
    plugin_host::InstanceId,
    parameters::ParameterId,
    parameters::Normalized,
    tempfile::TempDir,
) {
    let folder = tempfile::tempdir().unwrap();
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    engine.new_session(&folder.path().join("Song")).unwrap();
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let instance = the_one_instance(&host);
    let gain = host.parameters(instance).unwrap()[0].id.clone();
    let before = host.value(instance, gain.clone()).unwrap();
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    host.touch(instance, gain.clone(), parameters::Normalized::new(0.25)).unwrap();
    assert_ne!(host.value(instance, gain.clone()).unwrap(), before, "the window moved it");
    (engine, host, instance, gain, before, folder)
}

/// `saved` (a session file or folder) opened in a new engine with a new
/// host: the gain's value there.
fn reopened(saved: &std::path::Path, gain: parameters::ParameterId) -> parameters::Normalized {
    let again = Arc::new(FakeHost::new());
    let opened = self::engine(Some(&again));
    opened.open(saved).unwrap();
    let instance = the_one_instance(&again);
    again.value(instance, gain).unwrap()
}

/// A parameter moved in a hosted plug-in's own window, then saved
/// and opened again in a new engine with a new host (#1638).
#[test]
fn a_plug_ins_window_edit_is_saved_with_the_session() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    for _ in 0..5 {
        engine.writing_tick();
    }
    let edited = host.value(instance, gain.clone()).unwrap();
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    let saved = engine.save().unwrap();
    assert_eq!(reopened(&saved, gain), edited, "the window's edit survives save and open");
}

/// Saved while the window is still open, before the engine has asked what
/// it changed: the save keeps it first.
#[test]
fn a_save_with_the_plug_ins_window_still_open_keeps_its_edit() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let edited = host.value(instance, gain.clone()).unwrap();
    let saved = engine.save().unwrap();
    assert_eq!(reopened(&saved, gain), edited);
}

/// Never saved: the edit is a step in the session's history, written as
/// it's made, so the session opened again (after a crash) has it.
#[test]
fn a_window_edit_is_in_the_history_without_a_save() {
    let (engine, host, instance, gain, _, folder) = a_window_edit();
    engine.writing_tick();
    let edited = host.value(instance, gain.clone()).unwrap();
    // Gone without a save (its history written out as it goes).
    drop(engine);
    assert_eq!(reopened(&folder.path().join("Song"), gain), edited);
}

/// Something chosen in the window that's no parameter's (a preset): the
/// plug-in says only that its state changed, and that's kept, unsaved.
#[test]
fn a_preset_chosen_in_a_window_is_in_the_history_without_a_save() {
    let (engine, host, instance, gain, _, folder) = a_window_edit();
    engine.writing_tick();
    host.choose(instance, gain.clone(), parameters::Normalized::new(0.75)).unwrap();
    engine.writing_tick();
    assert_eq!(engine.writing.take_unkept(), [10], "to be kept once it's quiet");
    // Left for another song before then: kept as it's left.
    engine.new_session(&folder.path().join("Other")).unwrap();
    let chosen = parameters::Normalized::new(0.75);
    assert_eq!(reopened(&folder.path().join("Song"), gain), chosen);
}

/// Done in a plug-in's window by someone with a window of Studio's here:
/// left for that one to write, once, so it's their undo that takes it back.
#[test]
fn a_window_edit_is_a_step_of_whoever_opened_it() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let by = session::Author::LOCAL;
    let other = session::Author {
        person: session::PersonId(8),
        device: session::DeviceId(8),
    };
    assert!(engine.take_passes(by).is_empty() && engine.take_passes(other).is_empty());
    let before = engine.project.state();
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    assert_eq!(engine.project.state(), before, "not the engine's to write");
    assert!(engine.take_passes(other).is_empty(), "nor another person's");
    let theirs = engine.take_passes(by);
    let [step] = theirs.as_slice() else {
        panic!("one step: {theirs:?}")
    };
    engine.project.execute_all(step.clone()).unwrap();
    let edited = host.value(instance, gain.clone()).unwrap();
    assert_ne!(engine.project.state(), before);
    engine.writing_tick();
    assert!(engine.take_passes(by).is_empty(), "handed over once");
    assert_eq!(host.value(instance, gain).unwrap(), edited, "nothing put back in it");
}

/// The window that writes an edit does it on its own copy, which is here a
/// little later: another edit made meanwhile waits, or the first one,
/// arriving, would be put back into the plug-in under the hand.
#[test]
fn a_window_edit_waits_for_the_one_before_it() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let by = session::Author::LOCAL;
    // Refused where it's shut already: what it holds is looked at all the same.
    let shut = || drop(ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})));
    engine.take_passes(by);
    shut();
    let first = engine.take_passes(by).concat();
    assert!(!first.is_empty());
    let later = parameters::Normalized::new(0.75);
    host.touch(instance, gain.clone(), later).unwrap();
    shut();
    assert!(engine.take_passes(by).is_empty(), "the first isn't here yet");
    engine.project.execute_all(first).unwrap();
    assert_eq!(host.value(instance, gain.clone()).unwrap(), later, "and isn't put back in it");
    shut();
    let second = engine.take_passes(by).concat();
    assert!(!second.is_empty(), "then the second is handed over");
    engine.project.execute_all(second).unwrap();
    assert_eq!(host.value(instance, gain).unwrap(), later);
}

/// Opened again and saved before its window has written what was done in it:
/// it's in the save all the same.
#[test]
fn a_window_edit_not_written_yet_is_in_the_save() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    engine.take_passes(session::Author::LOCAL);
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    let edited = host.value(instance, gain.clone()).unwrap();
    let saved = engine.save().unwrap();
    assert_eq!(reopened(&saved, gain), edited);
}

/// Only looked at: a window opened and closed is no edit, though the
/// document has no state for the plug-in yet.
#[test]
fn a_window_only_looked_at_makes_no_step() {
    let folder = tempfile::tempdir().unwrap();
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    engine.new_session(&folder.path().join("Song")).unwrap();
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let before = engine.project.state();
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    engine.writing_tick();
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    assert_eq!(engine.project.state(), before);
}

/// Opened again, open already or closed by hand meanwhile: what was chosen
/// in it before is kept, not taken for how the window opened.
#[test]
fn a_window_opened_again_keeps_what_was_chosen_in_it() {
    let (engine, host, instance, gain, _, folder) = a_window_edit();
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    // Nothing is said of it: the engine hasn't looked yet.
    host.choose(instance, gain.clone(), parameters::Normalized::new(0.75)).unwrap();
    ask(&engine, "plugin_query.open_editor", serde_json::json!({"slot": 10})).unwrap();
    ask(&engine, "plugin_query.close_editor", serde_json::json!({"slot": 10})).unwrap();
    engine.finish();
    drop(engine);
    assert_eq!(reopened(&folder.path().join("Song"), gain), parameters::Normalized::new(0.75));
}

/// A plug-in whose parameter an envelope moves says its state changed: no
/// step of its own while it plays, but it may be a preset chosen in its
/// window, so it's kept as the song is left.
#[test]
fn a_state_changed_by_an_envelope_is_no_step_of_its_own() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    engine.writing_tick();
    assert_eq!(engine.writing.take_unkept(), Vec::<u64>::new());
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope {
            envelope: automation::Envelope::new(
                automation::EnvelopeId(1),
                parameters::Address::new(parameters::Holder::Slot(10), gain.clone()),
            ),
        }))
        .unwrap();
    let before = engine.project.state();
    host.choose(instance, gain, parameters::Normalized::new(0.75)).unwrap();
    engine.writing_tick();
    assert_eq!(engine.project.state(), before);
    assert_eq!(engine.writing.take_unkept(), [10], "asked for as it's left");
}

/// One gesture in the window is one undo step, and undo puts the running
/// plug-in back where it was, not only the document.
#[test]
fn undoing_a_window_edit_puts_the_running_plug_in_back() {
    let (engine, host, instance, gain, before, _folder) = a_window_edit();
    let state_of = |engine: &Engine| {
        engine.project.state().effects.chain(Owner::Track(TrackId(1))).unwrap().lanes[0].blocks[0]
            .state
            .clone()
    };
    let was = state_of(&engine);
    engine.writing_tick();
    assert_ne!(state_of(&engine), was, "the gesture kept the plug-in's state in the document");
    let instances = || (0..16).filter(|n| host.instance(plugin_host::InstanceId(*n)).is_ok()).count();
    assert_eq!(instances(), 1, "kept without making the plug-in again");
    let edited = host.value(instance, gain.clone()).unwrap();
    let state = state_of(&engine);
    // Moved again, and that undone: the running plug-in is given the state
    // it had (not made again).
    host.touch(instance, gain.clone(), parameters::Normalized::new(0.75)).unwrap();
    engine.writing_tick();
    assert_ne!(state_of(&engine), state);
    engine
        .project
        .execute(ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    assert_eq!(state_of(&engine), state, "one step");
    assert_eq!(
        host.value(instance, gain.clone()).unwrap(),
        edited,
        "the running plug-in is back, live"
    );
    assert_eq!(instances(), 1);
    engine
        .project
        .execute(ProjectAction::History(project::HistoryAction::Redo))
        .unwrap();
    assert_eq!(
        host.value(instance, gain.clone()).unwrap(),
        parameters::Normalized::new(0.75),
        "and redone"
    );
    // Undone back to no state at all: made again, at its defaults.
    engine
        .project
        .execute(ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    engine
        .project
        .execute(ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    assert_eq!(state_of(&engine), was);
    // The one before is let go of a moment later.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while host.instance(instance).is_ok() {
        assert!(std::time::Instant::now() < end, "never let go of");
        engine.report();
        std::thread::yield_now();
    }
    assert_eq!(host.value(the_one_instance(&host), gain).unwrap(), before);
}

/// An envelope taken away leaves a hosted plug-in where its state has it (or
/// its default), not where the envelope had got to; or at the value its slot
/// sets.
#[test]
fn an_envelope_taken_away_puts_the_running_plug_in_back() {
    use base64::Engine as _;
    for (kept, set) in [(true, false), (false, false), (true, true)] {
        let host = Arc::new(FakeHost::new());
        let engine = engine(Some(&host));
        click_track(&engine, 1, 0.0);
        let apart = host.instantiate(plugin_host_fake::gain()).unwrap();
        let gain = host.parameters(apart).unwrap().remove(0).id;
        let mut block = slot(10, "clap:com.example.gain");
        if kept {
            host.set_value(apart, gain.clone(), parameters::Normalized::new(0.25)).unwrap();
            block.state = Some(base64::engine::general_purpose::STANDARD.encode(host.save_state(apart).unwrap().0));
        }
        let starts = host.value(apart, gain.clone()).unwrap();
        host.release(apart).unwrap();
        add(&engine, 1, block);
        let running = the_one_instance(&host);
        if set {
            set_value(&engine, 10, 0, 0.5);
        }
        let before = host.value(running, gain.clone()).unwrap();
        assert_eq!(before == starts, !set);

        let id = automation::EnvelopeId(1);
        let address = parameters::Address::new(parameters::Holder::Slot(10), gain.clone());
        let envelope = automation::Envelope {
            points: vec![curve::Point::new(0.0, 0.1)],
            ..automation::Envelope::new(id, address)
        };
        let automate = |action| engine.project.execute(ProjectAction::Automation(action)).unwrap();
        automate(automation::AutomationAction::AddEnvelope { envelope });
        // Where the envelope left it.
        host.set_value(running, gain.clone(), parameters::Normalized::new(0.1)).unwrap();
        automate(automation::AutomationAction::RemoveEnvelope { id });
        assert_eq!(
            host.value(the_one_instance(&host), gain).unwrap(),
            before,
            "with a state: {kept}, with a value: {set}"
        );
        assert_eq!(the_one_instance(&host), running, "never made again");
    }
}

#[test]
fn a_new_window_edit_supersedes_a_pass_even_when_the_opener_left() {
    let (engine, _, _, _, _, _folder) = a_window_edit();
    engine.take_passes(session::Author::LOCAL);
    let writing = &engine.writing;
    writing.left_for_opener(10, "first".into(), vec![]).unwrap();
    writing.opened_by(
        10,
        session::Author {
            person: session::PersonId(3),
            device: session::DeviceId(4),
        },
    );
    assert!(writing.left_for_opener(10, "second".into(), vec![]).is_err());
    assert!(writing.take_window_edits(None).is_empty());
}

#[test]
fn a_state_loaded_under_an_open_editor_is_not_an_edit() {
    use base64::Engine as _;
    let (engine, host, instance, _, _, _folder) = a_window_edit();
    // A preset that names its first value twice. The instance writes it once.
    let mut bytes = host.save_state(instance).unwrap().0;
    bytes.extend_from_within(..12);
    let preset = base64::engine::general_purpose::STANDARD.encode(bytes);
    change(&engine, 10, |layer, block| ChainAction::SetBlockState {
        layer,
        block,
        state: Some(preset.clone()),
    });
    engine.save().unwrap();
    assert_eq!(engine.project.state().effects.block(10).unwrap().2.state, Some(preset));
}

#[test]
fn a_block_value_waits_for_its_envelope_to_leave() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let id = automation::EnvelopeId(1);
    let envelope = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.1)],
        ..automation::Envelope::new(id, parameters::Address::new(parameters::Holder::Slot(10), gain.clone()))
    };
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }))
        .unwrap();
    let playing = parameters::Normalized::new(0.1);
    host.set_value(instance, gain.clone(), playing).unwrap();
    let playing = host.value(instance, gain.clone()).unwrap();
    set_value(&engine, 10, 0, 0.7);
    assert_eq!(host.value(instance, gain.clone()).unwrap(), playing);
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::RemoveEnvelope { id }))
        .unwrap();
    assert_eq!(host.value(instance, gain).unwrap(), parameters::Normalized::new(0.7));
}

#[test]
fn keeping_a_window_state_preserves_the_value_before_automation() {
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let before = host.value(instance, gain.clone()).unwrap();
    let id = automation::EnvelopeId(1);
    let envelope = automation::Envelope {
        points: vec![curve::Point::new(0.0, 0.1)],
        ..automation::Envelope::new(id, parameters::Address::new(parameters::Holder::Slot(10), gain.clone()))
    };
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }))
        .unwrap();
    host.set_value(instance, gain.clone(), parameters::Normalized::new(0.1)).unwrap();
    engine.keep_window_edits(&[10]);
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::RemoveEnvelope { id }))
        .unwrap();
    assert_eq!(host.value(instance, gain).unwrap(), before);
}

#[test]
fn a_window_tick_that_finishes_in_another_song_cannot_write_there() {
    let (engine, _host, _, _, _, folder) = a_window_edit();
    let document = engine.session.document();
    let edits = engine
        .writing
        .plugin_states(document, &engine.project, &engine.mix, &[10], std::time::Duration::from_secs(2))
        .0;
    assert_eq!(edits.len(), 1);
    engine.new_session(&folder.path().join("Other")).unwrap();
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "clap:com.example.gain"));
    let before = engine.project.state();
    engine.deliver_window_edits(document, edits);
    assert_eq!(engine.project.state(), before);
}

#[test]
fn a_stopped_bypass_drops_its_delay_until_an_enable_is_scheduled() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    let at = comp::position(comp::id::LOOKAHEAD).unwrap();
    let mut block = with_values(slot(10, "fts:comp"), &[value_of(&comp::parameters(), at, 2.0)]);
    block.bypass = true;
    add(&engine, 1, block);
    assert_eq!(engine.latency().unwrap(), 0);
    assert!(from_the_start(&engine, 48000) == dry(48000));
    engine.transport.execute(TransportAction::Stop).unwrap();
    let envelope = automation::Envelope {
        points: vec![curve::Point::new(0.0, 1.), curve::Point::new(1., 0.)],
        ..automation::Envelope::new(
            automation::EnvelopeId(1),
            automation::Target::Parameter {
                slot: effect_chains::BlockId(10),
                index: automation::SLOT_BYPASS,
            },
        )
    };
    engine
        .project
        .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }))
        .unwrap();
    assert_eq!(engine.latency().unwrap(), 96);
}

#[test]
fn a_rolling_bypass_retires_only_on_a_fresh_start() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    let at = comp::position(comp::id::LOOKAHEAD).unwrap();
    add(
        &engine,
        1,
        with_values(slot(10, "fts:comp"), &[value_of(&comp::parameters(), at, 2.0)]),
    );
    from_the_start(&engine, 36000);
    set_on(&engine, 10, false);
    assert_eq!(engine.latency().unwrap(), 96);
    engine.execute(crate::EngineAction::Transport(TransportAction::Stop)).unwrap();
    engine.render_wav(48000).unwrap();
    engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
    assert_eq!(engine.latency().unwrap(), 0);
    set_on(&engine, 10, true);
    assert_eq!(engine.latency().unwrap(), 96);
}

mod rigs;
mod startup;
mod unread;

#[test]
fn master_volume_and_named_insert_lanes_are_heard_and_bypass_independently() {
    use automation::{AutomationAction, Envelope, EnvelopeId, ModeOwner, Target};
    let engine = engine(None);
    click_track(&engine, 1, 0.);
    run(
        &engine,
        Owner::Master,
        ChainAction::AddBlock {
            layer: MAIN.into(),
            block: slot(10, "fts:comp"),
            at: None,
        },
    );
    let listen = || from_the_start(&engine, 90000);
    let execute = |action| engine.project.execute(ProjectAction::Automation(action)).unwrap();
    let set = listen();
    assert!(loudest(&set) > 0.01);
    let ride = |id, target: parameters::Address, value| {
        assert_eq!(engine.project.state().mode_owner(&target), Some(ModeOwner::Master));
        execute(AutomationAction::AddEnvelope {
            envelope: Envelope {
                points: vec![curve::Point::new(0., value)],
                visible: true,
                ..Envelope::new(EnvelopeId(id), target)
            },
        });
    };
    ride(1, Target::MasterVolume.address(), 0.5);
    let quieter = listen();

    ride(2, parameters::Address::new(parameters::Holder::Slot(10), "makeup"), 0.1);
    let changed = listen();

    execute(AutomationAction::SetEnvelopeBypassed {
        id: EnvelopeId(2),
        bypassed: true,
    });
    let back = listen();

    execute(AutomationAction::SetEnvelopeBypassed {
        id: EnvelopeId(1),
        bypassed: true,
    });
    let restored = listen();
    // These are changes to a running graph. Let the first click
    // finish the glide before comparing the next full beat.
    let peak = |s: &[f32]| loudest(&s[48000..]);
    assert!((peak(&quieter) / peak(&set) - 0.5).abs() < 0.01);
    assert!(apart(&changed[48000..], &quieter[48000..]) > 0.005);
    assert!(apart(&back[48000..], &quieter[48000..]) < 0.001);
    assert!(apart(&restored[48000..], &set[48000..]) < 0.001);
}

fn loudest(heard: &[f32]) -> f32 {
    heard.iter().fold(0f32, |most, sample| most.max(sample.abs()))
}
fn apart(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0f32, |most, (a, b)| most.max((a - b).abs()))
}

#[test]
fn a_window_that_does_not_answer_is_named_and_can_be_saved_later() {
    use std::time::Instant;
    let (engine, host, instance, gain, _, _folder) = a_window_edit();
    let (release, wait) = std::sync::mpsc::channel();
    // Hold the worker past the deadline, then retry while it is
    // outstanding. The real host must not get another request yet.
    let document = engine.session.document();
    let worker = Arc::clone(&host);
    let late = engine.writing.ask_window(document, instance, move || {
        wait.recv().unwrap();
        worker.save_state(instance).ok()
    });
    assert!(late.until(Instant::now()).is_none());
    let (kept, missing) = engine
        .writing
        .plugin_states(document, &engine.project, &engine.mix, &[10], std::time::Duration::ZERO);
    assert!(kept.is_empty() && missing.is_some());
    assert!(engine.editor_changes_pending());
    let warning = engine.take_told().unwrap();
    assert!(warning.contains("com.example.gain") && warning.contains("last change"), "{warning}");
    release.send(()).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    assert_eq!(late.until(deadline).unwrap(), host.save_state(instance).unwrap());
    assert!(Arc::ptr_eq(
        &late,
        &engine.writing.ask_window(document, instance, || panic!("duplicate read"))
    ));
    assert!(engine.project.state().effects.block(10).unwrap().2.state.is_none());
    let saved = engine.save().unwrap();
    assert_eq!(reopened(&saved, gain.clone()), host.value(instance, gain).unwrap());
}

#[test]
fn failed_editor_read_holds_save_leave_and_quit() {
    let (engine, _, instance, _, _, folder) = a_window_edit();
    let document = engine.session.document();
    for attempt in 0..3 {
        engine.writing.ask_window(document, instance, || None);
        let why = match attempt {
            0 => engine.save().unwrap_err().to_string(),
            1 => engine.new_session(&folder.path().join("Other")).unwrap_err().to_string(),
            _ => engine.keep_editor_changes().unwrap_err(),
        };
        assert!(why.contains("last change"), "{why}");
        assert_eq!(engine.session.document(), document);
    }
    engine.keep_editor_changes().unwrap();
    assert!(engine.project.state().effects.block(10).unwrap().2.state.is_some());
}

#[test]
fn phase_switch_fades_the_group_once_while_playing() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.);
    add(
        &engine,
        1,
        with_values(
            slot(10, "clap:com.example.gain").phase(signal::Phase::Tone),
            &[ParamValue { index: 1, value: 1. }],
        ),
    );
    add(&engine, 1, slot(11, "clap:com.example.gain").phase(signal::Phase::Tone));
    let from = 47 * 512;
    engine.wait_for_plugins(std::time::Duration::from_secs(60)).unwrap();
    let first = from_the_start(&engine, from);
    run(
        &engine,
        Owner::Track(TrackId(1)),
        ChainAction::BypassPhase {
            layer: MAIN.into(),
            phase: signal::Phase::Tone,
            bypass: true,
        },
    );
    let second = left(engine.render_wav(48000 - from).unwrap());
    let reference = dry(48000);
    let mut peak = 0f32;
    let mut error = 0f32;
    for (k, sample) in first.into_iter().chain(second).enumerate() {
        let n = (k + 1).saturating_sub(from as usize).min(480) as f32;
        let ideal = reference[k] * (2. * n / 480. - 1.);
        error = error.max((sample - ideal).abs());
        if n > 0. && n < 480. {
            peak = peak.max(2. * reference[k].abs() / 480.);
        }
    }
    eprintln!("phase switch peak change due to fade {peak}, peak error from linear fade {error}");
    assert!(peak > 0. && error < 1e-5);
    assert_eq!(engine.phase_levels().len(), 1);
}

#[test]
fn phase_automation_controls_the_whole_group_in_plain_db() {
    let render = |on: f64, db: f64| {
        let engine = engine(None);
        click_track(&engine, 1, 0.);
        add(
            &engine,
            1,
            Block::signal("10", "gain").phase(signal::Phase::Tone).param("gain", -6.),
        );
        for (id, key, value) in [(1, "on", on), (2, "makeup", db)] {
            let address = parameters::Address::new(
                parameters::Holder::Track(1),
                parameters::ParameterId::name(format!("phase.tone.{key}")),
            );
            let envelope = automation::Envelope {
                points: vec![curve::Point::new(0., value)],
                ..automation::Envelope::new(automation::EnvelopeId(id), address)
            };
            engine
                .project
                .execute(ProjectAction::Automation(automation::AutomationAction::AddEnvelope { envelope }))
                .unwrap();
        }
        from_the_start(&engine, 48000)
    };
    let dry = dry(48000);
    for (on, db, factor) in [(0., 12., 1.), (1., 6., 1.), (1., 0., 10f32.powf(-6. / 20.))] {
        let heard = render(on, db);
        assert!(
            heard.iter().zip(&dry).all(|(a, b)| (a - b * factor).abs() < 1e-5),
            "on {on}, makeup {db}"
        );
    }
}

#[test]
fn phase_makeup_matches_signal_sample_for_sample() {
    let block = Block::signal("10", "gain").phase(signal::Phase::Tone);
    let mut chain = signal::Chain::serial("check", vec![block.clone()]);
    chain.lanes[0].trims.push(signal::PhaseTrim {
        phase: signal::Phase::Tone,
        gain_db: -6.,
    });
    let factories: [&dyn signal_dsp::BlockFactory; 1] = [&signal_dsp::BuiltinFactory];
    let options = signal_dsp::BuildOptions {
        sample_rate: 48000.,
        max_block: BLOCK as usize,
        port: None,
        factories: &factories,
        host: &signal_dsp::NoHost,
    };
    let (graph, report) = signal_dsp::graph::build(&chain, &options);
    assert!(report.all_active());
    let (mut controller, mut processor) = signal_dsp::processor_pair();
    let _ = processor.install(graph);
    let mut left = dry(48000);
    let mut right = left.clone();
    for (l, r) in left.chunks_mut(BLOCK as usize).zip(right.chunks_mut(BLOCK as usize)) {
        let n = l.len();
        processor.process(&mut [l, r], 2, n, &[], &[]);
    }
    controller.collect();
    let engine = engine(None);
    click_track(&engine, 1, 0.);
    add(&engine, 1, block);
    run(
        &engine,
        Owner::Track(TrackId(1)),
        ChainAction::SetPhaseMakeup {
            layer: MAIN.into(),
            phase: signal::Phase::Tone,
            gain_db: -6.,
        },
    );
    let ordinary = from_the_start(&engine, 48000);
    assert_eq!(
        ordinary.iter().zip(&left).position(|(a, b)| a != b),
        None,
        "peak difference {}",
        apart(&ordinary, &left)
    );
}
