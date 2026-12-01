//! A monitored input is heard through its track: its fader (and chain and
//! routing) apply, as REAPER's and old Studio's input monitoring did. With
//! no sound card, the offline device's inputs hear its own output 600
//! frames late (a cable from the outputs back to the inputs), so a
//! monitored track at half volume makes every frame the dry mix plus half
//! of what was played 600 frames before. Off, or on auto while playing (not
//! recording), it's the dry mix alone.

use audio_device::Latency;
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::{Input, MixerAction, Monitoring, StripId};
use project::{Project, ProjectAction};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;
const ROUND_TRIP: Latency = Latency {
    input_frames: 200,
    output_frames: 400,
};
const DELAY: usize = 600;
const FRAMES: u64 = 48_000;

/// The click on track 1; track 2 "Mic" armed on input 0 at half volume,
/// monitored as `monitoring` (none: no Mic track at all). The left side
/// of the first second, played from the start.
fn played(monitoring: Option<Monitoring>) -> Vec<f32> {
    let engine: Engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        loopback: Some(ROUND_TRIP),
        ..Config::default()
    })
    .expect("the offline output always opens");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let mut content = MidiItem::new();
    for beat in 0..4 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 2.0);
    MidiRole::Click.write_into(&mut item.data);
    let mut actions: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Click"),
        }
        .into(),
        ItemAction::AddItem { item }.into(),
    ];
    if let Some(monitoring) = monitoring {
        actions.extend([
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
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(2),
                monitoring,
            }),
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(2)),
                gain: 0.5,
            }),
        ]);
    }
    engine.project.execute_all(actions).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(FRAMES).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

#[test]
fn a_monitored_input_is_heard_through_its_tracks_fader() {
    let dry = played(None);
    assert!(dry.iter().any(|sample| *sample != 0.0), "the click plays");
    let heard = played(Some(Monitoring::On));
    for n in 0..heard.len() {
        let back = if n >= DELAY { 0.5 * heard[n - DELAY] } else { 0.0 };
        assert_eq!(
            heard[n],
            dry[n] + back,
            "frame {n}: the dry mix and half of what played {DELAY} frames before"
        );
    }
    assert_ne!(heard, dry, "the input was heard");
}

#[test]
fn off_or_on_auto_while_playing_the_input_isnt_heard() {
    let dry = played(None);
    assert_eq!(played(Some(Monitoring::Off)), dry);
    assert_eq!(played(Some(Monitoring::Auto)), dry, "auto, playing, not recording: tape style");
}
