//! Effects in the graph, through the assembly: a slot's effect id becomes a
//! processor (built in, or hosted through the plug-in host: the fake's two
//! made-up plug-ins), in chain order; a missing one is shown unavailable and
//! its sound passes through; bypass fades to the dry sound with no click;
//! wet mixes with the dry sound lined up; and the graph compensates each
//! effect's declared latency. The sound is the click as MIDI on track 1, so
//! no media is needed.

use std::sync::Arc;

use fx_chain::{Chain, EffectId, FxAction, ParamValue, Slot, SlotId};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use plugin_host::{PluginError, PluginHost};
use plugin_host_fake::FakeHost;
use project::{Project, ProjectAction};
use studio_engine::{Config, EffectStatus, Engine, Hosting, Output, Unmade};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;

fn engine(host: Option<&Arc<FakeHost>>) -> Engine {
    let hosting = host.map(|host| {
        let sound = Arc::clone(host);
        Hosting {
            host: Arc::clone(host) as plugin_host::PluginHostRef,
            sound: Box::new(move |instance, rate| sound.processor(instance, rate)),
        }
    });
    studio_engine::start_hosting(
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            ..Config::default()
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
        content.notes.insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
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

fn slot(id: u64, effect: &str) -> Slot {
    Slot::new(SlotId(id), EffectId::new(effect), effect)
}

fn add(engine: &Engine, track: u64, slot: Slot) {
    fx(
        engine,
        FxAction::AddEffect {
            chain: Chain::Track(TrackId(track)),
            slot,
            at: None,
        },
    );
}

fn fx(engine: &Engine, action: FxAction) {
    engine.project.execute(ProjectAction::Fx(action)).unwrap();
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
        Slot {
            params: vec![ParamValue {
                index: 0,
                value: gain.normalize(-6.0).get(),
            }],
            ..slot(10, "clap:com.example.gain")
        },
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
fn a_missing_plug_in_is_shown_unavailable_and_its_sound_passes_through_exactly() {
    let host = Arc::new(FakeHost::new());
    let hosted = engine(Some(&host));
    click_track(&hosted, 1, 0.0);
    add(&hosted, 1, slot(10, "vst3:not-installed"));
    add(&hosted, 1, slot(11, "fts:no-such-effect"));
    add(&hosted, 1, slot(12, "not an id"));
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
    assert!(matches!(&hosted_why[0], Unmade::Host { error: PluginError::NoSuchPlugin { .. } }), "{hosted_why:?}");
    assert!(matches!(&hosted_why[1], Unmade::Host { error: PluginError::NoSuchPlugin { .. } }), "the host has no such built-in either");
    assert!(matches!(&hosted_why[2], Unmade::NotAnEffectId { .. }));
    assert!(matches!(&why(&unhosted)[0], Unmade::NoHost { .. }));
    let names: Vec<&str> = hosted.meters().iter().map(|meter| meter.name).collect();
    assert_eq!(names.iter().filter(|name| **name == "unavailable").count(), 3, "seen in the meters: {names:?}");

    let dry = dry(48_000);
    assert_eq!(from_the_start(&hosted, 48_000), dry, "three unavailable effects: the dry sound, to the bit");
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
    fx(
        &engine,
        FxAction::MoveEffect {
            id: SlotId(11),
            to: 0,
            chain: None,
        },
    );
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
        Slot {
            params: vec![ParamValue { index: 1, value: 1.0 }],
            ..slot(10, "clap:com.example.gain")
        },
    );
    // Bypassed on the block that starts at 24,064 (47 × 512), while the
    // click that starts at 24,000 sounds (it lasts 960 frames).
    let first = from_the_start(&engine, 47 * 512);
    fx(&engine, FxAction::SetEffectEnabled { id: SlotId(10), enabled: false });
    let second = left(engine.render_wav(48_000 - 47 * 512).unwrap());
    let heard: Vec<f32> = first.into_iter().chain(second).collect();
    let dry = dry(48_000);
    let from = 47 * 512;
    for k in 0..48_000 {
        // The effect's share on frame k: 1 before the bypass, then 1/480 less a frame.
        let share = if k < from { 1.0 } else { (1.0 - (k - from + 1) as f32 / 480.0).max(0.0) };
        let expected = if share == 1.0 { -dry[k] } else if share == 0.0 { dry[k] } else { -dry[k] * share + dry[k] * (1.0 - share) };
        // Within f32 rounding: the slot mixes before the fader scales.
        assert!((heard[k] - expected).abs() < 1e-5, "frame {k}: {} against {expected}", heard[k]);
    }
    assert_eq!(heard[from + 480..], dry[from + 480..], "then the dry sound exactly");
    assert!(heard[from..from + 480].iter().any(|sample| *sample != 0.0), "the click sounds through the fade");
}

#[test]
fn half_wet_mixes_the_effect_with_the_dry_sound_lined_up() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(
        &engine,
        1,
        Slot {
            params: vec![ParamValue { index: 1, value: 1.0 }],
            wet: 0.5,
            ..slot(10, "clap:com.example.gain")
        },
    );
    let heard = from_the_start(&engine, 48_000);
    assert!(heard.iter().all(|sample| *sample == 0.0), "half of it upside down and half dry cancel");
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
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "test tone", latency: 64 }]);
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
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "reverb", latency: 0 }]);
    let heard = from_the_start(&engine, 24_000);
    let dry = dry(24_000);
    // The click lasts 20 ms (960 frames); the reverb rings past it.
    assert!(dry[2_000..24_000].iter().all(|sample| *sample == 0.0));
    assert!(heard[2_000..24_000].iter().any(|sample| sample.abs() > 1e-4), "its tail");
    // Its mix through the slot's parameters: the mix's number in the
    // `reverb` contract's list, all dry.
    let mix = reverb::position(reverb::id::MIX).expect("the reverb has a mix") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: mix, value: 0.0 });
    let later = from_the_start(&engine, 48_000);
    assert!(later[30_000..48_000].iter().all(|sample| sample.abs() < 1e-3), "dry once its mix is 0");
}

#[test]
fn the_delay_is_built_in_and_repeats_the_click() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:delay"));
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "delay", latency: 0 }]);
    let heard = from_the_start(&engine, 24_000);
    let dry = dry(24_000);
    // The click lasts 20 ms (960 frames); its repeat comes 375 ms (18,000
    // frames) on, the contract's default time.
    assert!(dry[2_000..24_000].iter().all(|sample| *sample == 0.0));
    assert!(heard[2_000..17_000].iter().all(|sample| sample.abs() < 1e-6), "nothing before the repeat");
    assert!(heard[17_000..20_000].iter().any(|sample| sample.abs() > 1e-3), "the repeat");
    // Its mix through the slot's parameters: the mix's number in the
    // `delay` contract's list, all dry.
    let mix = delay::position(delay::id::MIX).expect("the delay has a mix") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: mix, value: 0.0 });
    let later = from_the_start(&engine, 48_000);
    assert!(later[30_000..48_000].iter().all(|sample| sample.abs() < 1e-3), "dry once its mix is 0");
}

#[test]
fn the_transient_designer_is_built_in_a_null_at_rest_and_shapes_the_click() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:transient"));
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "transient", latency: 0 }]);
    let dry = dry(24_000);
    assert_eq!(from_the_start(&engine, 24_000), dry, "at its defaults, a null");
    // The attack up, by its number in the `transient` contract's list.
    let attack = transient::position(transient::id::ATTACK).expect("the transient designer has an attack") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: attack, value: 1.0 });
    let shaped = from_the_start(&engine, 24_000);
    let peak = |sound: &[f32]| sound[..960].iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!(peak(&shaped) > peak(&dry) * 1.5, "the click's front lifted: {} against {}", peak(&shaped), peak(&dry));
}

#[test]
fn replacing_a_slots_effect_makes_the_new_one() {
    let host = Arc::new(FakeHost::new());
    let engine = engine(Some(&host));
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:reverb"));
    fx(
        &engine,
        FxAction::ReplaceEffect {
            id: SlotId(10),
            effect: EffectId::new("clap:com.example.gain"),
            name: "Gain".into(),
            state: None,
        },
    );
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "gain", latency: 0 }]);
    fx(&engine, FxAction::RemoveEffect { id: SlotId(10) });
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
        [EffectStatus::Unavailable { why: Unmade::Failed { id, why } }] => {
            assert_eq!(id, "fts:mic-modeling");
            assert!(why.contains("no model"), "{why}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_drum_trigger_is_built_in_and_its_sound_passes_through_untouched() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:drum-trigger"));
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "drum-trigger", latency: 0 }]);
    // It hears the clicks and makes notes of them (on its `midi` out); the
    // sound goes on as it came.
    assert_eq!(from_the_start(&engine, 48_000), dry(48_000));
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
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: output, value: 0.0 });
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
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: output as u32, value: 0.0 });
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
        assert!((ratio - 10_f32.powf(-36.0 / 20.0)).abs() < 1e-4, "slot {on_the_slot}, chain {in_the_chain}");
    }
}

#[test]
fn the_compressor_gate_and_limiter_are_built_in_and_take_their_slots_values() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:comp"));
    add(&engine, 1, slot(11, "fts:gate"));
    add(&engine, 1, slot(12, "fts:limiter"));
    // The gate's look-ahead on a kick (its default): 5 ms.
    assert_eq!(
        statuses(&engine),
        [
            EffectStatus::Ready { name: "comp", latency: 0 },
            EffectStatus::Ready { name: "gate", latency: 240 },
            EffectStatus::Ready { name: "limiter", latency: 0 },
        ]
    );
    let peak = |heard: &[f32]| heard.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    let open = gate::position(gate::id::REDUCTION).expect("the gate has a reduction") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(11), index: open, value: 1.0 });
    let loud = peak(&from_the_start(&engine, 24_000));
    assert!(loud > 0.12, "the click comes through: {loud}");
    // The limiter's ceiling through the slot: its number in the `limiter`
    // contract's list, at its lowest (-20 dB).
    let ceiling = limiter::position(limiter::id::CEILING).expect("the limiter has a ceiling") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(12), index: ceiling, value: 0.0 });
    let held = peak(&from_the_start(&engine, 24_000));
    assert!(held <= 0.1 + 1e-6 && held > 0.05, "held under -20 dB: {held}");
    // And the compressor's makeup, all the way down (-36 dB), is heard on
    // the second click (the core glides to a new makeup over a few ms).
    let makeup = comp::position(comp::id::MAKEUP).expect("the compressor has a makeup") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: makeup, value: 0.0 });
    let quiet = peak(&from_the_start(&engine, 48_000)[24_000..]);
    assert!(quiet < held * 0.1, "{quiet} against {held}");
}

#[test]
fn the_saturator_is_built_in_late_by_its_declared_latency_and_dry_at_mix_0() {
    let engine = engine(None);
    click_track(&engine, 1, 0.0);
    add(&engine, 1, slot(10, "fts:saturation"));
    // The Bluebox's oversampling at 48 kHz, declared on every profile.
    assert_eq!(statuses(&engine), [EffectStatus::Ready { name: "saturation", latency: 37 }]);
    let dry = dry(24_000);
    let heard = from_the_start(&engine, 24_000);
    assert!(heard[..37].iter().all(|sample| *sample == 0.0));
    assert_ne!(heard[37..24_000], dry[..23_963], "a triode bends the click");
    // Its mix through the slot's parameters: the mix's number in the
    // `saturation` contract's list, all dry: the click itself, 37 frames on.
    let mix = saturation::position(saturation::id::MIX).expect("the saturator has a mix") as u32;
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: mix, value: 0.0 });
    let later = from_the_start(&engine, 24_000);
    assert_eq!(later[37..24_000], dry[..23_963]);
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

fn slot_with(id: u64, effect: &str, state: String) -> Slot {
    Slot {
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
        fx(&engine, FxAction::SetParameter { id: SlotId(10), index: nam::number::OUTPUT, value: 0.0 });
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
    fx(&engine, FxAction::SetParameter { id: SlotId(10), index: 1, value: 0.0 });
    let quiet = peak(&from_the_start(&engine, 4_800));
    assert!(quiet < loud * 0.01, "{quiet} after the output gain went to -60 dB, {loud} before");
    // Taken off the slot, it's back at 0 dB.
    fx(&engine, FxAction::RemoveParameter { id: SlotId(10), index: 1 });
    assert_eq!(peak(&from_the_start(&engine, 4_800)), loud);
}

