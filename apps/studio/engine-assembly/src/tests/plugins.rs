//! Real CLAP plug-ins in a project: the ones built in this workspace
//! (`test-plugins`), found by the engine's CLAP host (`clap-host`, scanned
//! by its helper) and rendered offline to what each computes by hand; the
//! graph lining the rest up behind a plug-in's latency; the plug-in host's
//! actions served by name.

use super::studio_parts;
use crate::{Config, Engine, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use effect_making::EffectStatus;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{Project, ProjectAction};
use serde_json::{Value, json};
use test_plugins::sound;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
const RATE: f64 = 48_000.0;

fn gain_delay() -> String {
    format!("clap:{}", test_plugins::GAIN_DELAY)
}

/// An offline engine hosting the test plug-ins' folder, its scan's helper
/// built beside the tests (where the engine looks for it).
fn engine() -> Engine {
    let folder = test_plugins::bundles().good.clone();
    test_plugins::binary("clap-host", "clap-scan");
    // CLAP plug-ins run sandboxed: the child program beside the tests.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let engine = playing();
    crate::tests::host_and_find(&engine, vec![folder]);
    engine
}

/// An offline engine already playing, so [`from_the_start`]'s stop, seek
/// and play land on one block and nothing fades in: heard from frame 0.
fn playing() -> Engine {
    let config = Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    };
    studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .expect("the offline output always opens")
}

/// Track `track` holding the click as MIDI: four clicks at full velocity
/// on beats 0 to 3.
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

fn add(engine: &Engine, track: u64, block: signal::Block) {
    engine
        .project
        .execute(add_block(effect_chains::Owner::Track(TrackId(track)), block))
        .unwrap();
}

/// The gain-and-delay effect in slot `id`, its Gain at `db`.
fn gain_slot(id: u64, db: f64) -> signal::Block {
    let mut block = effect_block(id, &gain_delay(), "");
    // Gain's range is -60 to 12 dB, linear.
    block.params.insert("0".into(), (db + 60.0) / 72.0);
    block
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

/// The click track with no effect, rendered by an engine with no host.
fn dry(frames: u64) -> Vec<f32> {
    let engine = playing();
    click_track(&engine, 1);
    from_the_start(&engine, frames)
}

fn statuses(engine: &Engine) -> Vec<EffectStatus> {
    engine.effects().into_iter().map(|report| report.status).collect()
}

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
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

#[test]
fn a_hosted_clap_effect_renders_to_what_it_computes_by_hand() {
    let engine = engine();
    click_track(&engine, 1);
    add(&engine, 1, gain_slot(10, -6.0));
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            // A third-party plug-in in a mix runs in a sandbox of its own.
            name: "sandboxed plug-in",
            latency: sound::DELAY
        }]
    );
    let heard = from_the_start(&engine, 48_000);
    let dry = dry(48_000);
    let factor = sound::gain_factor(-6.0, false);
    let delay = sound::DELAY as usize;
    assert!(dry.iter().any(|sample| *sample != 0.0));
    assert!(heard[..delay].iter().all(|sample| *sample == 0.0), "nothing before its latency");
    for (k, (heard, dry)) in heard[delay..].iter().zip(&dry).enumerate() {
        assert_eq!(*heard, dry * factor, "frame {k}");
    }
}

#[test]
fn a_hosted_clap_instrument_plays_a_midi_item_on_its_frames() {
    let engine = engine();
    // A4 for a quarter note from beat 1: frames 24,000 to 48,000.
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(Q, Q, 69, 127));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Synth"),
            }
            .into(),
            ItemAction::AddItem {
                item: content.item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
            add_block(
                effect_chains::Owner::Track(TrackId(1)),
                effect_block(10, &format!("clap:{}", test_plugins::SYNTH), "Synth"),
            ),
        ])
        .unwrap();
    assert_eq!(
        statuses(&engine),
        [EffectStatus::Ready {
            // A third-party plug-in in a mix runs in a sandbox of its own.
            name: "sandboxed plug-in",
            latency: 0
        }]
    );
    let heard = from_the_start(&engine, 72_000);
    // Level 0.5 (its default) times velocity 127 of 127.
    for (frame, heard) in heard.iter().enumerate() {
        let wanted = match frame as u64 {
            on @ 24_000..48_000 => sound::sample(69, 0.0, 0.5, on - 24_000, RATE),
            _ => 0.0,
        };
        assert_eq!(*heard, wanted, "frame {frame}");
    }
}

#[test]
fn the_graph_lines_everything_up_behind_a_hosted_plugins_latency() {
    // Two click tracks, one through the gain-and-delay at 0 dB: lined up,
    // the two are one click twice as loud, 64 frames late.
    let engine = engine();
    click_track(&engine, 1);
    click_track(&engine, 2);
    add(&engine, 2, gain_slot(20, 0.0));
    let heard = from_the_start(&engine, 48_000);
    let dry = dry(48_000);
    let delay = sound::DELAY as usize;
    assert!(heard[..delay].iter().all(|sample| *sample == 0.0));
    for (k, (heard, dry)) in heard[delay..].iter().zip(&dry).enumerate() {
        assert_eq!(*heard, dry + dry, "frame {k}");
    }
}

#[test]
fn the_plugin_hosts_actions_are_served_by_name() {
    let engine = engine();
    click_track(&engine, 1);
    add(&engine, 1, gain_slot(10, -6.0));
    from_the_start(&engine, u64::from(BLOCK));

    let listed = run(&engine, "plugin_query.list_effects", json!({"track": 1})).unwrap().unwrap();
    assert_eq!(listed[0]["name"], "FTS Test Gain Delay");
    assert_eq!(listed[0]["parameters"], 2);
    let instance = listed[0]["instance"].as_u64().expect("a hosted effect names its instance");

    let parameters = run(
        &engine,
        "plugin_query.list_effect_parameters",
        json!({"slot": 10, "filter": "gain"}),
    )
    .unwrap()
    .unwrap();
    assert_eq!(parameters.as_array().map(Vec::len), Some(1), "{parameters}");
    assert_eq!(parameters[0]["value"], "-6.00 dB", "the plug-in's own text");
    let shown = engine.shown_values(&[10, 11]);
    assert_eq!(shown.keys().collect::<Vec<_>>(), [&10], "11 isn't there");
    assert_eq!((shown[&10].len(), shown[&10][0].as_str()), (2, "-6.00 dB"));

    // Stopped, it's silent; started again, it sounds.
    run(&engine, "plugin_host.stop_processing", json!({"instance": instance})).unwrap();
    let refused = run(&engine, "plugin_host.stop_processing", json!({"instance": instance}));
    assert!(
        matches!(refused, Err(Refusal::PluginHost(plugin_host::PluginError::NotActive))),
        "{refused:?}"
    );
    assert!(from_the_start(&engine, 24_000).iter().all(|sample| *sample == 0.0));
    run(&engine, "plugin_host.start_processing", json!({"instance": instance})).unwrap();
    assert!(from_the_start(&engine, 24_000).iter().any(|sample| *sample != 0.0));
    let deactivate = run(&engine, "plugin_host.deactivate", json!({"instance": instance}));
    assert!(
        matches!(deactivate, Err(Refusal::PluginHost(plugin_host::PluginError::StillProcessing))),
        "{deactivate:?}"
    );
    let activate = run(
        &engine,
        "plugin_host.activate",
        json!({"instance": instance, "rate": 48_000, "max_frames": BLOCK}),
    );
    assert!(
        matches!(activate, Err(Refusal::PluginHost(plugin_host::PluginError::AlreadyActive))),
        "{activate:?}"
    );

    // Reloaded while it plays: the same sound, from a copy of the bundle.
    let before = from_the_start(&engine, 48_000);
    let path = test_plugins::bundles().gain_delay.display().to_string();
    let report = run(&engine, "plugin_query.reload_plugin", json!({"path": path})).unwrap().unwrap();
    assert_eq!(
        (report["instances"].as_u64(), report["reloaded"].as_u64()),
        (Some(1), Some(1)),
        "{report}"
    );
    assert_eq!(from_the_start(&engine, 48_000), before);
    let nowhere = run(&engine, "plugin_query.reload_plugin", json!({"path": "/no/such.clap"}));
    assert!(
        matches!(nowhere, Err(Refusal::PluginQuery(plugin_host::ReloadError::NotABundle { .. }))),
        "{nowhere:?}"
    );
}

#[test]
fn a_plugin_the_host_doesnt_have_stays_unavailable_with_why_and_passes_through() {
    let engine = engine();
    click_track(&engine, 1);
    add(&engine, 1, effect_block(10, "clap:com.example.not-installed", ""));
    let why = format!("{:?}", statuses(&engine));
    assert!(why.contains("Unavailable") && why.contains("NoSuchPlugin"), "{why}");
    assert_eq!(from_the_start(&engine, 48_000), dry(48_000));
}

/// Automation of a hosted plug-in's parameter is heard in REAPER's steps:
/// a steady level through the gain-and-delay effect, its Gain moved from
/// -12 dB to 0 dB over a second by an envelope (read), comes out as the
/// level times the plug-in's gain at the envelope's value on the first
/// frame of each 512-frame step (`effect_slot::HOSTED_STEP`), from the
/// first frame played on (the envelope's value, not the slot's own, where
/// both land on the frame playing starts), once its 64 frames of delay are
/// through. The envelope
/// names the gain by its stable id (`0`, its CLAP id).
#[test]
fn automating_a_hosted_plug_ins_gain_is_heard_in_reapers_steps_from_the_first_frame() {
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use curve::Point;
    const LEVEL: f32 = 0.5;
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("steady.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for _ in 0..96_000 {
        writer.write_sample(LEVEL).expect("write");
    }
    writer.finalize().expect("finish the wav");
    let engine = engine();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Steady"),
            }
            .into(),
            ItemAction::AddItem {
                item: audio_item::AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
        ])
        .unwrap();
    add(&engine, 1, gain_slot(10, 0.0));
    // Gain's range is -60 to 12 dB, linear: -12 dB is 48/72, 0 dB 60/72.
    let (from, to) = (48.0 / 72.0, 60.0 / 72.0);
    let envelope = Envelope {
        points: vec![Point::new(0.0, from), Point::new(1.0, to)],
        ..Envelope::new(
            EnvelopeId(1),
            parameters::Address::new(parameters::Holder::Slot(10), parameters::ParameterId::Number(0)),
        )
    };
    engine
        .project
        .execute(ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
        .unwrap();
    let heard = from_the_start(&engine, 48_000);
    let step = effect_slot::HOSTED_STEP as usize;
    #[expect(
        clippy::needless_range_loop,
        reason = "n is the frame: it indexes what was heard and sets the expected value"
    )]
    for n in sound::DELAY as usize..48_000 {
        // The effect delays the sound and gains it on the way out: frame n
        // is gained by the value told on its own step's first frame.
        let told = n - n % step;
        let value = from + (to - from) * (told as f64 / RATE);
        let expected = LEVEL * sound::gain_factor(-60.0 + 72.0 * value, false);
        let off = (f64::from(heard[n]) / f64::from(expected) - 1.0).abs();
        assert!(
            off < 1e-6,
            "frame {n}: {} against {expected} (the value told at frame {told})",
            heard[n]
        );
    }
}

/// A built-in effect lists its parameters as a hosted plug-in does: by its
/// contract's ids and names, each with its value and its text, the slot's
/// value or the contract's default.
#[test]
fn a_built_in_effect_lists_its_parameters_by_its_contracts_names() {
    let engine = engine();
    click_track(&engine, 1);
    let mix = reverb::position(reverb::id::MIX).unwrap() as u32;
    let mut reverb = effect_block(10, "fts:reverb", "");
    reverb.params.insert(mix.to_string(), 1.0);
    // Kept both ways: its name's is the one that plays.
    let decay = reverb::position(reverb::id::DECAY).unwrap();
    reverb
        .params
        .extend([(decay.to_string(), 0.9), (reverb::id::DECAY.to_owned(), 0.25)]);
    add(&engine, 1, reverb);
    let listed = run(&engine, "plugin_query.list_effect_parameters", json!({"slot": 10}))
        .unwrap()
        .unwrap();
    let listed = listed.as_array().expect("a list");
    assert_eq!(listed.len(), reverb::PARAMETER_COUNT, "every parameter of the contract");
    let mix_listed = &listed[mix as usize];
    assert_eq!(mix_listed["name"], json!("Mix"));
    assert_eq!(mix_listed["id"], json!(reverb::id::MIX));
    assert_eq!(mix_listed["normalized"], json!(1.0));
    assert_eq!(listed[decay]["normalized"], json!(0.25));
    // One the slot doesn't hold reads the contract's default.
    let size = reverb::position(reverb::id::SIZE).unwrap();
    let default = reverb::parameters()[size].default;
    assert_eq!(
        listed[size]["normalized"],
        json!(reverb::parameters()[size].normalize(default).get())
    );
    // And a filter keeps those whose name it's in.
    let filtered = run(
        &engine,
        "plugin_query.list_effect_parameters",
        json!({"slot": 10, "filter": "pre-delay"}),
    )
    .unwrap()
    .unwrap();
    assert!(
        filtered
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"].as_str().unwrap().to_lowercase().contains("pre-delay"))
    );
}

/// Heard where drawn (automation 13, rule 1): a volume ramp on a track
/// whose effect is 64 frames late (the gain-and-delay at 0 dB) lands on the
/// audio it was drawn over: the item's sample at T comes out 64 frames
/// later, scaled by the envelope's value at T (the fader evaluates at the
/// place of the audio arriving at it, the timeline delayed as the audio is).
#[test]
fn a_ramp_after_a_latent_plug_in_is_heard_on_its_frames() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner, Target};
    use curve::Point;
    const LEVEL: f32 = 0.5;
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("steady.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for _ in 0..2 * RATE as u32 {
        writer.write_sample(LEVEL).expect("write");
    }
    writer.finalize().expect("finish the wav");
    let engine = engine();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Steady"),
            }
            .into(),
            ItemAction::AddItem {
                item: audio_item::AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
        ])
        .unwrap();
    add(&engine, 1, gain_slot(10, 0.0));
    let ramp = Envelope {
        points: vec![Point::new(0.0, 0.25), Point::new(1.0, 1.0)],
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    engine
        .project
        .execute(ProjectAction::Automation(AutomationAction::AddEnvelope { envelope: ramp.clone() }))
        .unwrap();
    engine
        .project
        .execute(ProjectAction::Automation(AutomationAction::SetTrackMode {
            owner: ModeOwner::Track(TrackId(1)),
            mode: Mode::Read,
        }))
        .unwrap();
    let heard = from_the_start(&engine, 48_000);
    #[expect(
        clippy::needless_range_loop,
        reason = "n is the frame: it indexes what was heard and sets the expected value"
    )]
    for n in sound::DELAY as usize..48_000 {
        let drawn_at = (n - sound::DELAY as usize) as f64 / RATE;
        let expected = LEVEL * ramp.value_at(drawn_at).unwrap() as f32;
        assert!(
            (heard[n] - expected).abs() <= expected * 1e-6,
            "frame {n}: {} against {expected}",
            heard[n]
        );
    }
}

fn both(wav: Vec<u8>) -> Vec<(f32, f32)> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    let samples: Vec<f32> = reader.samples::<f32>().map(|sample| sample.expect("a sample")).collect();
    samples.chunks(2).map(|pair| (pair[0], pair[1])).collect()
}

#[test]
fn a_plug_in_reading_its_tracks_timeline_is_given_its_notes_and_plays_them_itself() {
    test_plugins::binary("clap-host", "clap-scan");
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .expect("the offline output always opens");
    crate::tests::host_and_find(&engine, vec![test_plugins::bundles().reading.clone()]);
    click_track(&engine, 1);
    add(&engine, 1, effect_block(10, &format!("clap:{}", test_plugins::TIMELINE), ""));
    // Its claim is read on the report timer.
    engine.report();
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    // It reads the timeline again on its main thread once it sees the
    // revision move: a block or more later.
    let mut heard = Vec::new();
    for _ in 0..400 {
        heard = both(engine.render_wav(u64::from(BLOCK)).unwrap());
        if heard.last().is_some_and(|(notes, _)| *notes == 4.0) {
            break;
        }
    }
    let (notes, revision) = *heard.last().expect("a frame");
    // The click's four notes; the host has no `echo` action, so nothing added.
    assert_eq!(notes, 4.0, "{:?}", &heard[heard.len() - 4..]);
    assert!(revision >= 1.0, "revision {revision}");
    let reports = engine.effects();
    assert!(reports.iter().any(|report| report.plays_from_timeline), "{reports:?}");
}

/// A hosted plug-in's sidechain, end to end: the click sent into track
/// 2's channels 3 and 4 reaches the Sidechain plug-in's key (its output is
/// 10 times the key; track 2 has no sound of its own), with track 1 not
/// heard itself. Unmarked, the first plug-in with a sidechain takes it;
/// marked, the marked ones do.
#[test]
fn a_send_into_channels_3_and_4_keys_a_hosted_plug_ins_sidechain() {
    test_plugins::binary("clap-host", "clap-scan");
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let sidechain = format!("clap:{}", test_plugins::SIDECHAIN);
    let render = |keyed: bool, blocks: Vec<signal::Block>| {
        let engine = playing();
        crate::tests::host_and_find(&engine, vec![test_plugins::bundles().keyed.clone()]);
        click_track(&engine, 1);
        engine
            .project
            .execute(
                TrackAction::AddTrack {
                    track: Track::new(TrackId(2), "Keyed"),
                }
                .into(),
            )
            .unwrap();
        for block in blocks {
            add(&engine, 2, block);
        }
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
    let dry = dry(24_000);
    let loudest = dry.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
    assert!(loudest > 0.0);
    let ratio = |heard: &[f32]| heard.iter().fold(0.0_f32, |p, s| p.max(s.abs())) / loudest;
    let one = vec![effect_block(10, &sidechain, "")];
    assert_eq!(
        ratio(&render(false, one.clone())),
        0.0,
        "no send: no key, and track 2 makes no sound"
    );
    let keyed = ratio(&render(true, one));
    assert!((keyed - 10.0).abs() < 0.5, "the click, ten times, through the key ({keyed})");
    // Two in a row, the second marked: only it is keyed, the first passes
    // its (silent) sound on.
    let marked = signal::Block {
        key: Some("sidechain".into()),
        ..effect_block(11, &sidechain, "")
    };
    let both = ratio(&render(true, vec![effect_block(10, &sidechain, ""), marked]));
    assert!((both - 10.0).abs() < 0.5, "keyed once, by the marked one ({both})");
}

/// A real sandboxed plug-in's own value changed as its window changes it
/// (in its own process, the document not told), saved while the window is
/// open: the session opened in a new engine has a new sandboxed instance at
/// that value (#1638).
#[test]
fn a_real_plug_ins_own_change_is_saved_while_its_window_is_open() {
    use plugin_host::PluginHost as _;
    let folder = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&folder.path().join("Song")).unwrap();
    click_track(&engine, 1);
    add(&engine, 1, gain_slot(10, -6.0));
    from_the_start(&engine, u64::from(BLOCK));
    // The plug-in's own text for its gain. A busy machine (the whole suite
    // on every core) can be slow to make its sandboxed instance: until
    // then the slot lists no text, so a block is played and it's asked
    // again, for a minute at most.
    let gain_text = |engine: &Engine| {
        let began = std::time::Instant::now();
        loop {
            let listed = run(engine, "plugin_query.list_effect_parameters", json!({"slot": 10, "filter": "gain"}))
                .unwrap()
                .unwrap();
            if let Some(text) = listed[0]["value"].as_str() {
                return text.to_owned();
            }
            assert!(
                began.elapsed() < std::time::Duration::from_secs(60),
                "no value text in a minute: {listed}"
            );
            from_the_start(engine, u64::from(BLOCK));
        }
    };
    assert_eq!(gain_text(&engine), "-6.00 dB");
    let listed = run(&engine, "plugin_query.list_effects", json!({"track": 1})).unwrap().unwrap();
    let instance = plugin_host::InstanceId(listed[0]["instance"].as_u64().expect("its instance"));
    let host = engine.plugin_host().expect("hosting");
    let gain = host.parameters(instance).unwrap()[0].id.clone();
    engine.transport.execute(TransportAction::Stop).unwrap();
    engine.render_wav(u64::from(BLOCK)).unwrap();
    host.set_value(instance, gain, parameters::Normalized::new((-20.0 + 60.0) / 72.0))
        .unwrap();
    engine.writing.editor_shown(instance, true);
    assert_eq!(gain_text(&engine), "-20.00 dB", "the plug-in holds it; the document doesn't");
    // No block between the change and Save.
    let saved = engine.save().unwrap();
    drop(engine);
    let again = self::engine();
    again.open(&saved).unwrap();
    from_the_start(&again, u64::from(BLOCK));
    assert_eq!(gain_text(&again), "-20.00 dB", "kept in the session, loaded into the new instance");
}

/// The level [`a_gain_held_by_its_envelope`]'s item plays.
const STEADY: f32 = 0.5;

/// Track 1 playing two seconds of a steady level through the gain-and-delay
/// effect in slot 10 at 0 dB, its Gain held at -12 dB by envelope 1. The wav
/// is in `dir`.
fn a_gain_held_by_its_envelope(dir: &std::path::Path) -> Engine {
    use automation::{AutomationAction, Envelope, EnvelopeId};
    let path = dir.join("steady.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("create the wav");
    for _ in 0..96_000 {
        writer.write_sample(STEADY).expect("write");
    }
    writer.finalize().expect("finish the wav");
    let engine = engine();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Steady"),
            }
            .into(),
            ItemAction::AddItem {
                item: audio_item::AudioItem::new(path.display().to_string()).item(ItemId(1), TrackId(1), 0.0, 2.0),
            }
            .into(),
        ])
        .unwrap();
    add(&engine, 1, gain_slot(10, 0.0));
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 48.0 / 72.0)],
        ..Envelope::new(
            EnvelopeId(1),
            parameters::Address::new(parameters::Holder::Slot(10), parameters::ParameterId::Number(0)),
        )
    };
    engine
        .project
        .execute(ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }))
        .unwrap();
    engine
}

/// Every frame of `heard`, from a tenth of a second in, is [`STEADY`] gained by `db`.
fn is_gained_by(heard: &[f32], db: f64, when: &str) {
    let expected = STEADY * sound::gain_factor(db, false);
    for (n, sample) in heard.iter().enumerate().skip(4_800) {
        assert!(
            (sample / expected - 1.0).abs() < 1e-5,
            "{when}, frame {n}: {sample} against {expected}"
        );
    }
}

/// An envelope moves its own block's parameter wherever the block stands in
/// the chain: two of the same effect, the first one's gain held at -12 dB by
/// an envelope, the second at its own -6 dB. Swapped, it is still -18 dB; an
/// envelope that kept its place in the chain would play -12 dB.
#[test]
fn an_envelope_follows_its_block_when_the_chain_is_reordered() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = a_gain_held_by_its_envelope(dir.path());
    add(&engine, 1, gain_slot(11, -6.0));
    let order = || -> Vec<String> {
        let state = engine.project.state();
        let chain = state
            .effects
            .chain(effect_chains::Owner::Track(TrackId(1)))
            .expect("track 1's chain");
        chain
            .layer(signal::MAIN)
            .expect("its one layer")
            .blocks
            .iter()
            .map(|block| block.id.clone())
            .collect()
    };
    let envelopes = engine.project.state().automation.envelopes().to_vec();
    assert_eq!(order(), ["10", "11"]);
    is_gained_by(&from_the_start(&engine, 9_600), -18.0, "in the order they were added");
    let action = signal::ChainAction::MoveBlock {
        layer: signal::MAIN.into(),
        block: "11".into(),
        to: 0,
        to_layer: None,
    };
    engine
        .project
        .execute(ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(TrackId(1)),
            action,
        }))
        .unwrap();
    assert_eq!(order(), ["11", "10"], "swapped");
    is_gained_by(&from_the_start(&engine, 9_600), -18.0, "swapped");
    assert_eq!(
        engine.project.state().automation.envelopes(),
        envelopes,
        "the envelope itself is as it was"
    );
}

/// Loading a preset, of the block, of its layer or of the whole chain, sets
/// the parameter's own value and leaves its envelope on it, still played.
#[test]
fn a_preset_change_keeps_every_envelope_on_its_parameter() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = a_gain_held_by_its_envelope(dir.path());
    engine.open_library(&super::presets::library(dir.path()));
    let owner = json!({"track": 1});
    let set_own = |db: f64| {
        let value = json!({"owner": owner, "layer": "Main", "block": "10", "parameter": "0", "value": (db + 60.0) / 72.0});
        run(&engine, "effects.set_block_parameter", value).unwrap();
    };
    let own = || {
        let state = engine.project.state();
        let (_, _, block) = state.effects.block(10).expect("block 10 is there");
        block.params["0"] * 72.0 - 60.0
    };
    let envelopes = engine.project.state().automation.envelopes().to_vec();
    set_own(6.0);
    for level in ["block", "layer", "chain"] {
        let value = json!({"id": level, "name": level, "owner": owner, "layer": "Main", "block": "10"});
        run(&engine, &format!("presets.save_{level}_preset"), value).unwrap();
    }
    for level in ["block", "layer", "chain"] {
        set_own(-30.0);
        let value = json!({"id": level, "owner": owner, "layer": "Main", "block": "10"});
        run(&engine, &format!("presets.load_{level}_preset"), value).unwrap();
        assert!((own() - 6.0).abs() < 1e-9, "the {level} preset is loaded: {} dB", own());
        assert_eq!(
            engine.project.state().automation.envelopes(),
            envelopes,
            "the {level} preset left the envelope as it was"
        );
        is_gained_by(&from_the_start(&engine, 9_600), -12.0, &format!("with the {level} preset"));
    }
}

fn stopped_host<H: plugin_host::PluginHost + plugin_audio::PluginSound + 'static>(host: H, format: plugin_host::Format) -> Engine {
    use std::sync::Arc;
    let host = Arc::new(host);
    host.scan(vec![format]);
    let sound = Arc::clone(&host);
    let hosting = effect_making::Hosting {
        host: host as plugin_host::PluginHostRef,
        sound: Box::new(move |id, rate, _| sound.sound(id, rate)),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
    };
    studio_parts::start_hosting(
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            ..Config::default()
        },
        Some(hosting),
    )
    .unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum EditorCase {
    SaveImmediately,
    Bypassed,
    Vst3,
}

fn stopped_round_trip(make: impl Fn() -> Engine, id: &str, case: EditorCase) {
    use plugin_host::PluginHost as _;
    use project_file::{ProjectFileAnswer, ProjectFileQuery, ProjectFiles as _};
    let folder = tempfile::tempdir().unwrap();
    let engine = make();
    engine.new_session(&folder.path().join("Song")).unwrap();
    click_track(&engine, 1);
    let mut block = effect_block(10, id, "Gain");
    block.bypass = case == EditorCase::Bypassed;
    add(&engine, 1, block);
    engine.wait_for_plugins(std::time::Duration::from_secs(60)).unwrap();
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.render_wav(u64::from(BLOCK)).unwrap();
    let instance = |engine: &Engine| {
        let listed = run(engine, "plugin_query.list_effects", json!({"track":1})).unwrap().unwrap();
        plugin_host::InstanceId(listed[0]["instance"].as_u64().unwrap())
    };
    let before = instance(&engine);
    let host = engine.plugin_host().unwrap();
    let gain = host.parameters(before).unwrap()[0].clone();
    let expected = host.text_value(before, gain.id.clone(), "-12 dB".into()).unwrap();
    if case == EditorCase::Vst3 {
        let probe = host.parameters(before).unwrap()[1].id.clone();
        host.set_value(before, probe, parameters::Normalized::new(1.0)).unwrap();
    }
    assert_ne!(host.value(before, gain.id.clone()).unwrap(), expected);
    let saved = engine.save().unwrap();
    let unsaved = || {
        matches!(
            engine.session.read(ProjectFileQuery::ListVersions),
            ProjectFileAnswer::Versions { unsaved: Some(true), .. }
        )
    };
    assert!(!unsaved());
    run(&engine, "plugin_query.open_editor", json!({"slot":10})).unwrap();
    // The CLAP editor asks for a flush, the VST3 view calls performEdit.
    // No block runs before saving.
    if case != EditorCase::SaveImmediately {
        // Drive the ordinary control loop until the host answers the
        // request. No audio and no explicit save are needed for Unsaved.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while engine.project.state().effects.block(10).unwrap().2.state.is_none() {
            engine.writing_tick();
            assert!(std::time::Instant::now() < deadline, "no editor gesture");
            std::thread::yield_now();
        }
        assert!(unsaved());
    }
    if case == EditorCase::Bypassed {
        let held = engine.project.state().effects.block(10).unwrap().2.state.clone();
        engine
            .project
            .execute(ProjectAction::History(project::HistoryAction::Undo))
            .unwrap();
        assert!(engine.project.state().effects.block(10).unwrap().2.state.is_none());
        engine
            .project
            .execute(ProjectAction::History(project::HistoryAction::Redo))
            .unwrap();
        assert_eq!(engine.project.state().effects.block(10).unwrap().2.state, held);
        engine.finish();
    } else {
        engine.save().unwrap();
        assert!(!unsaved());
    }
    assert!(engine.project.state().effects.block(10).unwrap().2.state.is_some());
    drop(host);
    drop(engine);
    let again = make();
    again.open(&saved).unwrap();
    again.wait_for_plugins(std::time::Duration::from_secs(60)).unwrap();
    again.render_wav(u64::from(BLOCK)).unwrap();
    let restored = again.plugin_host().unwrap().value(instance(&again), gain.id).unwrap();
    assert!((restored.get() - expected.get()).abs() < 0.00001, "{restored:?} vs {expected:?}");
}

#[test]
fn stopped_clap_editor_gesture_survives_save_and_reopen() {
    let make = || {
        stopped_host(
            clap_host::ClapHost::new(clap_host::Setup {
                folders: vec![test_plugins::bundles().good.clone()],
                editors: clap_host::main_thread::Editors {
                    floating: true,
                    windows: None,
                    main_loop: None,
                },
                ..Default::default()
            }),
            plugin_host::Format::Clap,
        )
    };
    stopped_round_trip(make, &gain_delay(), EditorCase::SaveImmediately);
    stopped_round_trip(make, &gain_delay(), EditorCase::Bypassed);
}

#[test]
fn stopped_vst3_controller_turn_survives_save_and_reopen() {
    stopped_round_trip(
        || {
            stopped_host(
                vst3_host::Vst3Host::new(vst3_host::Setup {
                    folders: vec![test_plugins::vst3().folder.clone()],
                    editors: true,
                    windows: None,
                    find: None,
                    main_loop: None,
                    offline: false,
                }),
                plugin_host::Format::Vst3,
            )
        },
        &format!("vst3:{}", test_plugins::VST3_GAIN_DELAY),
        EditorCase::Vst3,
    );
}

#[cfg(target_os = "linux")]
#[test]
fn stopped_sandboxed_clap_gesture_survives_save_and_reopen() {
    stopped_round_trip(engine, &gain_delay(), EditorCase::SaveImmediately);
}

#[test]
fn phase_folders_keep_real_inserts_and_their_delays_in_both_hosts() {
    let render = |sandbox: bool, grouped: bool| {
        let engine = if sandbox {
            engine()
        } else {
            stopped_host(
                clap_host::ClapHost::new(clap_host::Setup {
                    folders: vec![test_plugins::bundles().good.clone()],
                    ..Default::default()
                }),
                plugin_host::Format::Clap,
            )
        };
        click_track(&engine, 1);
        let gain = gain_slot(10, -6.);
        add(&engine, 1, if grouped { gain.phase(signal::Phase::Tone) } else { gain });
        engine.wait_for_plugins(std::time::Duration::from_secs(60)).unwrap();
        let heard = from_the_start(&engine, 48000);
        assert!(
            matches!(statuses(&engine).as_slice(), [EffectStatus::Ready { latency: sound::DELAY, .. }]),
            "{:?}",
            statuses(&engine)
        );
        assert_eq!(engine.latency().unwrap(), sound::DELAY);
        assert!(heard.iter().any(|sample| sample.abs() > 1e-5));
        if grouped {
            engine
                .project
                .execute(ProjectAction::Effects(effect_chains::EffectsAction {
                    owner: effect_chains::Owner::Track(TrackId(1)),
                    action: signal::ChainAction::BypassPhase {
                        layer: signal::MAIN.into(),
                        phase: signal::Phase::Tone,
                        bypass: true,
                    },
                }))
                .unwrap();
            assert_eq!(engine.latency().unwrap(), sound::DELAY);
            let faded = left(engine.render_wav(48000).unwrap());
            let dry = dry(96000);
            let delayed = &dry[48000 - sound::DELAY as usize..];
            assert_eq!(
                faded[1024..].iter().zip(&delayed[1024..]).position(|(a, b)| a != b),
                None,
                "sandbox {sandbox}"
            );
        }
        heard
    };
    for sandbox in [true, false] {
        let flat = render(sandbox, false);
        let grouped = render(sandbox, true);
        assert_eq!(flat.iter().zip(&grouped).position(|(a, b)| a != b), None, "sandbox {sandbox}");
    }
}
