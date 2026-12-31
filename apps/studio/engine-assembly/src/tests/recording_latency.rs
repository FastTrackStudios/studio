//! A recording made while the song plays through a latent plug-in: what
//! was heard came out late by the device's round trip and by the graph's
//! latency (the plug-in's, which the graph compensates), so the take moves
//! earlier by both and its click sits on the song's click. The offline
//! device's inputs hear its own output 600 frames late (a cable); the
//! click track plays through the test plug-ins' Gain Delay (64 frames).

use super::studio_parts;
use crate::{Config, Output};
use audio_device::Latency;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::{Input, MixerAction};
use project::{Project, ProjectAction};
use test_plugins::sound;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const ROUND_TRIP: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};
const DELAY: i64 = 600;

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
fn a_take_recorded_through_a_latent_plug_in_moves_earlier_by_the_graphs_latency_too() {
    test_plugins::binary("clap-host", "clap-scan");
    // CLAP plug-ins run sandboxed: the child program beside the tests.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
    crate::tests::host_and_find(&engine, vec![test_plugins::bundles().good.clone()]);
    engine.new_session(folder.path()).expect("a new session");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    let mut gain_delay = effect_block(10, &format!("clap:{}", test_plugins::GAIN_DELAY), "Delayed click");
    // Gain's range is -60 to 12 dB, linear: 0 dB.
    gain_delay.params.insert("0".into(), 60.0 / 72.0);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
            add_block(effect_chains::Owner::Track(TrackId(1)), gain_delay),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring: mixer::Monitoring::On,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: true,
            }),
        ])
        .unwrap();
    assert_eq!(engine.latency().unwrap(), sound::DELAY);
    assert!(engine.set_low_latency(crate::LowLatency::Off));
    let warning = engine.monitor_warning(TrackId(2)).unwrap();
    assert!(warning.contains("Delayed click") && warning.contains("13.83 ms"), "{warning}");
    assert!(engine.set_low_latency(crate::LowLatency::Automatic));
    assert!(engine.monitor_route(TrackId(2)).direct);
    assert!(engine.set_low_latency(crate::LowLatency::Always));
    assert!(engine.monitor_route(TrackId(2)).direct);
    assert_eq!(engine.latency().unwrap(), sound::DELAY);

    engine
        .run_recorder(recording::RecorderAction::StartRecording, session::Author::LOCAL)
        .unwrap();
    engine.render_wav(48_000).unwrap();
    engine
        .run_recorder(recording::RecorderAction::StopRecording, session::Author::LOCAL)
        .unwrap();

    let state = engine.project.state();
    let take: Vec<&item::Item> = state.items.on(TrackId(2)).collect();
    let [take] = take[..] else { panic!("{take:?}") };
    let frames = |seconds: f64| (seconds * 48_000.0).round() as i64;
    assert_eq!(
        (frames(take.position), frames(take.offset)),
        (0, DELAY + i64::from(sound::DELAY)),
        "read from the round trip plus the graph's latency on"
    );
}

/// Nothing recorded it, but the armed input was kept: what the band heard is
/// a take where it was heard, one step to undo.
#[test]
fn audio_just_played_is_a_take_where_it_was_heard() {
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.new_session(folder.path()).expect("a new session");
    engine.transport.execute(TransportAction::SetMetronome { on: true }).unwrap();
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .unwrap();
    let capture = || engine.run_recorder(recording::RecorderAction::CaptureRecent { track: None }, session::Author::LOCAL);
    let play = |frames| {
        engine.transport.execute(TransportAction::Play).unwrap();
        engine.render_into(frames, &mut Vec::new()).unwrap();
        engine.transport.execute(TransportAction::Stop).unwrap();
        engine.render_into(512, &mut Vec::new()).unwrap();
    };
    play(24_064);
    assert_eq!(capture(), Err(recording::RecordingError::NothingKept));

    engine
        .change_settings(device_settings::DeviceAction::Recording(device_settings::RecordingDefaults {
            keep_before: 60,
            ..Default::default()
        }))
        .unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    play(48_128);
    capture().unwrap();
    let state = engine.project.state();
    let [take] = state.items.on(TrackId(1)).collect::<Vec<_>>()[..] else {
        panic!("one take: {:?}", state.items)
    };
    let frames = |seconds: f64| (seconds * 48_000.0).round() as i64;
    assert_eq!(
        (frames(take.position), frames(take.offset), frames(take.length)),
        (0, DELAY, 48_128)
    );
    engine
        .execute(crate::EngineAction::Project(ProjectAction::History(project::HistoryAction::Undo)))
        .unwrap();
    assert_eq!(engine.project.state().items.on(TrackId(1)).count(), 0);
}
