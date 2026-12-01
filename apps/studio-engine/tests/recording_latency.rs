//! A recording made while the song plays through a latent plug-in: what
//! was heard came out late by the device's round trip and by the graph's
//! latency (the plug-in's, which the graph compensates), so the take moves
//! earlier by both and its click sits on the song's click. The offline
//! device's inputs hear its own output 600 frames late (a cable); the
//! click track plays through the test plug-ins' Gain Delay (64 frames).

use audio_device::Latency;
use fx_chain::{Chain, EffectId, FxAction, ParamValue, Slot, SlotId};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::{Input, MixerAction};
use project::{Project, ProjectAction};
use studio_engine::{Config, Output};
use test_plugins::sound;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const ROUND_TRIP: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};
const DELAY: i64 = 600;

#[test]
fn a_take_recorded_through_a_latent_plug_in_moves_earlier_by_the_graphs_latency_too() {
    test_plugins::binary("clap-host", "clap-scan");
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.host_plugins(vec![test_plugins::bundles().good.clone()]);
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
    let gain_delay = Slot {
        // Gain's range is -60 to 12 dB, linear: 0 dB.
        params: vec![ParamValue {
            index: 0,
            value: 60.0 / 72.0,
        }],
        ..Slot::new(SlotId(10), EffectId::new(&format!("clap:{}", test_plugins::GAIN_DELAY)), "")
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
            ProjectAction::Fx(FxAction::AddEffect {
                chain: Chain::Track(TrackId(1)),
                slot: gain_delay,
                at: None,
            }),
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(2),
                input: Some(Input::Audio { channel: 0 }),
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(2),
                armed: true,
            }),
        ])
        .unwrap();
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
