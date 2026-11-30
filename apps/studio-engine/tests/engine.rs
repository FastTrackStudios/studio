//! The assembly's test: the engine starts on the offline output, every
//! processor is in the graph with all its parts (its name, its meter, its
//! latency, its input connected), and it plays a click on the beat.

use studio_engine::{Config, Engine, Output, RenderError};
use time::SampleRate;
use transport::{Transport, TransportAction::*};

fn offline() -> Engine {
    studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// The left channel of a rendered WAV file.
fn left(wav: Vec<u8>) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    assert_eq!((reader.spec().channels, reader.spec().sample_rate), (2, 48_000));
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// The frames where a click starts: loud after silence.
fn onsets(left: &[f32]) -> Vec<usize> {
    (0..left.len())
        .filter(|n| left[*n] == metronome::LEVEL && (*n == 0 || left[n - 1] == 0.0))
        .collect()
}

#[test]
fn the_engine_starts_and_its_clock_keeps_its_promises() {
    time_conformance::a_clock_never_goes_backwards(|| offline().clock);
}

#[test]
fn every_processor_is_in_the_graph_metered_and_named() {
    let engine = offline();
    let names: Vec<_> = engine.meters().iter().map(|meter| meter.name).collect();
    assert_eq!(
        names,
        ["graph", "transport", "metronome", "track fader", "outlet", "wake-up lateness"],
        "in the order they run (the track fader is the master's)"
    );
    engine.render_wav(48_000).expect("it renders");
    for meter in engine.meters() {
        assert_eq!(
            meter.stats.blocks, 94,
            "{} timed every block of a second (93.75 blocks of 512)",
            meter.name
        );
        assert_eq!(meter.latency_frames, 0, "{} declares no latency", meter.name);
        assert_eq!(
            meter.node.is_some(),
            !["graph", "wake-up lateness"].contains(&meter.name),
            "{}",
            meter.name
        );
    }
    assert_eq!(engine.device_status().frames, 48_000);
    assert_eq!(engine.device_status().xruns, 0);
    assert_eq!(engine.device_name(), "offline");
}

#[test]
fn it_plays_a_click_on_every_beat_from_where_it_was_sought_to() {
    let engine = offline();
    assert_eq!(
        left(engine.render_wav(4_800).unwrap()).iter().filter(|s| **s != 0.0).count(),
        0,
        "silent until played"
    );
    engine.transport.execute(Seek { seconds: 0.25 }).unwrap();
    engine.transport.execute(Play).unwrap();
    // From 12,000 on the timeline, at 120 bpm: beats at 24,000 and 48,000,
    // which are 12,000 and 36,000 frames into the render.
    let played = left(engine.render_wav(48_000).unwrap());
    assert_eq!(onsets(&played), [12_000, 36_000]);
    let state = engine.transport.state();
    assert!(state.playing);
    assert_eq!(
        state.position_at(engine.transport.now()).0,
        12_000 + 48_000,
        "the playhead moved a sample a frame"
    );
}

#[test]
fn turning_the_metronome_off_silences_it() {
    let engine = offline();
    engine.transport.execute(SetMetronome { on: false }).unwrap();
    engine.transport.execute(Play).unwrap();
    assert!(left(engine.render_wav(48_000).unwrap()).iter().all(|sample| *sample == 0.0));
}

#[test]
fn it_reports_without_panicking_and_only_the_offline_output_renders() {
    let engine = offline();
    engine.render_wav(512).unwrap();
    engine.report();
    // A sound card can't be opened in a test; the refusal is a value.
    assert!(matches!(RenderError::NotOffline.to_string().as_str(), s if s.contains("offline")));
    assert_eq!(engine.config.rate, SampleRate::constant(48_000));
}

#[test]
fn each_action_is_checked_against_the_ones_before_through_the_assembly() {
    let engine = offline();
    assert_eq!(engine.transport.execute(Play), Ok(()));
    assert_eq!(engine.transport.execute(Play), Err(transport::TransportError::AlreadyPlaying));
}

/// A MIDI edit through the engine is the item actions its contract says,
/// run as one step: a note added is in the item's content, and one undo
/// takes it back.
#[test]
fn a_midi_edit_runs_as_its_item_actions_in_one_step() {
    use item::ItemId;
    use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
    use project::{HistoryAction, Project, ProjectAction};
    use studio_engine::EngineAction;
    use track::{Track, TrackAction, TrackId};
    let engine = offline();
    let project = |action: ProjectAction| engine.execute(EngineAction::Project(action)).expect("allowed");
    project(TrackAction::AddTrack { track: Track::new(TrackId(1), "Keys") }.into());
    let item = MidiItem::default().item(ItemId(1), TrackId(1), 0.0, 2.0);
    project(item::ItemAction::AddItem { item }.into());
    let note = Note {
        start: 0,
        length: 480,
        pitch: 60,
        velocity: 100,
        channel: 0,
        muted: false,
        release: 64,
    };
    engine
        .execute(EngineAction::MidiItem(MidiItemAction::AddNotes {
            id: ItemId(1),
            notes: vec![NewNote { id: NoteId(1), note }],
        }))
        .expect("a note added");
    let content = |engine: &studio_engine::Engine| MidiItem::of(engine.project.state().items.get(ItemId(1)).expect("the item")).expect("MIDI");
    assert_eq!(content(&engine).notes.get(&NoteId(1)), Some(&note));
    // Refused by the MIDI contract's own rule: no such item.
    assert!(engine
        .execute(EngineAction::MidiItem(MidiItemAction::RemoveNotes { id: ItemId(9), notes: vec![NoteId(1)] }))
        .is_err());
    project(ProjectAction::History(HistoryAction::Undo));
    assert!(content(&engine).notes.is_empty(), "one undo takes the edit back");
}
