//! A song's programmed light show plays by itself (the recital's
//! standalone rehearsal: Ableton closed, Studio's own transport, the
//! launcher's `STUDIO_REFERENCE=1`). A setlist's song, its lighting item
//! and a muted `Reference` track, opened in reference mode with no link:
//! play, and its cues fire on their beats in the bytes the outlet sends,
//! offline to the sample and on the real-time path (the lighting tick on
//! a thread of its own, as on the show's sound card).
//!
//! The song is `follow_support`'s: four pars, Left red fading in over the
//! item's first two beats, Right blue at half from its fourth, the item
//! from 1 s for 8 s at 120 bpm.

use super::follow_support;
use super::studio_parts;

use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use setlist::{Details, EntryId, Hearing, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
use time::SampleRate;
use transport::TransportAction;

const RATE: u32 = 48_000;
/// The song's `Reference` track.
const REFERENCE: track::TrackId = track::TrackId(2);

/// Universe 1's channels: each par is dimmer, red, green, blue.
const LEFT_DIMMER: usize = 0;
const LEFT_RED: usize = 1;
const RIGHT_DIMMER: usize = 8;
const RIGHT_BLUE: usize = 11;

fn write_wav(path: &Path, seconds: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for _ in 0..RATE * seconds {
        writer.write_sample(0.125_f32).unwrap();
    }
    writer.finalize().unwrap();
}

/// `Songs/Lit/`: the lit song with a muted `Reference` track of its own
/// audio (what reference mode plays), saved through `engine`; and setlist
/// `rehearsal` holding it, open, on it.
fn lit_setlist(engine: &Engine, root: &Path) -> PathBuf {
    let folders = setlist_files::Folders {
        songs: root.join("Songs"),
        setlists: root.join("Setlists"),
    };
    let folder = folders.songs.join("Lit");
    engine.new_session(&folder).unwrap();
    write_wav(&folder.join("Media/reference.wav"), 10);
    let mut song = serde_json::to_value(follow_support::lit_song()).unwrap();
    // The reference: a track of its own, its audio under the whole song.
    song["tracks"]
        .as_array_mut()
        .expect("tracks")
        .push(serde_json::json!({"id": REFERENCE.0, "name": "Reference"}));
    song["items"].as_array_mut().expect("items").push(serde_json::json!(
        {"id": 2, "track": REFERENCE.0, "kind": "audio", "position": 0, "length": 10.0, "data": {"source": "Media/reference.wav"}}
    ));
    let description = folder.join("song.json");
    std::fs::write(&description, song.to_string()).unwrap();
    engine.open(&description).unwrap();
    engine
        .execute(EngineAction::Project(project::ProjectAction::Mixer(mixer::MixerAction::SetMute {
            id: mixer::StripId::Track(REFERENCE),
            muted: true,
        })))
        .unwrap();
    engine.save().unwrap();
    std::fs::remove_file(description).unwrap();
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("rehearsal".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Rehearsal".into(),
            details: Details::default(),
        })
        .unwrap();
    store
        .execute(SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: Piece::song(song::SongId("lit".into()), ""),
            at: None,
        })
        .unwrap();
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    performer.perform(PerformAction::GoToSong { entry: EntryId(1) }).unwrap();
    folder
}

fn engine(output: Output) -> Engine {
    let engine = studio_parts::start(Config {
        output,
        block_frames: 256,
        rate: SampleRate::constant(RATE),
        ..Config::default()
    })
    .unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    // The launcher's way: reference mode before any setlist opens.
    engine.hear(Hearing::Reference).unwrap();
    engine
}

/// Universe 1 as the outlet last sent it; dark before it has sent any.
fn universe(engine: &Engine) -> [u8; 512] {
    engine.lights().and_then(|lights| lights.universe(1).copied()).unwrap_or([0; 512])
}

/// Offline, rendered to `seconds` from where it is (a block at a time).
fn render_to(engine: &Engine, at: &mut f64, seconds: f64) -> [u8; 512] {
    let mut samples = Vec::new();
    while *at + 1e-9 < seconds {
        let frames = (((seconds - *at) * f64::from(RATE)).round() as u64).min(4_800);
        engine.render_into(frames, &mut samples).unwrap();
        samples.clear();
        *at += frames as f64 / f64::from(RATE);
    }
    universe(engine)
}

/// Studio's own transport, reference mode, nothing linked: the show's
/// cues fire on their beats and go out with the item, and the reference
/// is what's heard.
#[test]
fn the_programmed_show_plays_on_studio_s_own_transport_in_reference_mode() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Offline);
    lit_setlist(&engine, root.path());
    assert_eq!(engine.hearing(), Hearing::Reference);
    assert_eq!(engine.following().lock, None, "nothing linked: Local");
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let mut at = 0.0;

    let before = render_to(&engine, &mut at, 0.5);
    assert!(before.iter().all(|level| *level == 0), "dark before the item: {:?}", &before[..16]);
    // The red cue fading in over beats 2 to 4 (1 s to 2 s).
    let fading = render_to(&engine, &mut at, 1.5);
    assert!(
        (60..200).contains(&fading[LEFT_DIMMER]),
        "Left half way up at 1.5 s: {:?}",
        &fading[..16]
    );
    assert_eq!(fading[RIGHT_DIMMER], 0, "Right not yet");
    let red = render_to(&engine, &mut at, 2.5);
    assert!(
        red[LEFT_DIMMER] > 250 && red[LEFT_RED] > 250,
        "Left full red at 2.5 s: {:?}",
        &red[..16]
    );
    assert_eq!(red[RIGHT_DIMMER], 0, "Right not before beat 6 (3 s)");
    // The blue cue at half from beat 6 (3 s).
    let blue = render_to(&engine, &mut at, 3.5);
    assert!(
        (110..145).contains(&blue[RIGHT_DIMMER]) && blue[RIGHT_BLUE] > 250,
        "Right blue at half at 3.5 s: {:?}",
        &blue[..16]
    );
    assert!(blue[LEFT_DIMMER] > 250, "Left stays up");
    // The item over (1 s + 8 s): back to dark.
    let after = render_to(&engine, &mut at, 9.5);
    assert!(after.iter().all(|level| *level == 0), "dark after the item: {:?}", &after[..16]);

    // What was heard: the muted reference, alone.
    engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
    engine
        .execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let mut samples = Vec::new();
    engine.render_into(2_048, &mut samples).unwrap();
    assert!(
        (samples[2_000 * 2] - 0.125).abs() < 1e-3,
        "the reference is heard: {}",
        samples[2_000 * 2]
    );
}

/// The same on the real-time path: the null device's clock, the lighting
/// tick on its own thread (as with the show's sound card). The show
/// comes up on its beat while the transport plays, from Studio's Play.
#[test]
fn the_programmed_show_plays_on_the_real_time_path() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Null);
    lit_setlist(&engine, root.path());
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let at = |engine: &Engine| {
        use transport::Transport as _;
        let state = engine.transport.state();
        state.rate.seconds(state.position_at(engine.transport.now())).0
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut seen = (false, false);
    while std::time::Instant::now() < deadline && at(&engine) < 4.5 {
        let now = at(&engine);
        let lights = universe(&engine);
        if now < 0.9 {
            assert_eq!(lights[LEFT_DIMMER], 0, "dark before the item at {now:.2} s");
        }
        seen.0 |= lights[LEFT_DIMMER] > 250 && lights[LEFT_RED] > 250;
        seen.1 |= lights[RIGHT_DIMMER] > 100 && lights[RIGHT_BLUE] > 250;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(at(&engine) >= 4.5, "the transport played on: {:.2} s", at(&engine));
    assert_eq!(seen, (true, true), "both cues went out while it played");
}

fn freeze(engine: &Engine, level: Option<f32>) {
    let action = actions::Action::Playback(playback::PlaybackAction::Freeze { level });
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action,
        })
        .unwrap();
}

/// Busking over the show: the Console's STOP (`playback.freeze`) holds
/// the stage while the song plays on, as pressed; but it's a moment of
/// that song: the transport starting again lets go of it, so a freeze
/// taken on a dark stage never keeps the next song's show dark.
#[test]
fn a_freeze_holds_while_it_plays_and_play_lets_go_of_it() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Offline);
    lit_setlist(&engine, root.path());
    let tick = |engine: &Engine| engine.link_tick(engine.midi_now_us());
    // Played through to its dark end, frozen there, stopped: the stage
    // held dark (what a STOP in a dark moment leaves).
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    tick(&engine);
    let mut at = 0.0;
    assert!(
        render_to(&engine, &mut at, 9.5).iter().all(|level| *level == 0),
        "dark past the item"
    );
    freeze(&engine, Some(1.0));
    engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
    tick(&engine);
    // Back to the top and Play: the control loop sees the start, the
    // freeze let go, the show plays on its beat.
    engine
        .execute(EngineAction::Transport(TransportAction::Seek { seconds: 0.0 }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    tick(&engine);
    at = 0.0;
    let red = render_to(&engine, &mut at, 2.5);
    assert!(
        red[LEFT_DIMMER] > 250 && red[LEFT_RED] > 250,
        "the show plays from Play, the freeze let go: {:?}",
        &red[..16]
    );

    // STOP pressed while it plays: held there as the song goes on.
    freeze(&engine, Some(1.0));
    tick(&engine);
    let held = render_to(&engine, &mut at, 3.5);
    assert_eq!(held[RIGHT_DIMMER], 0, "frozen as it was at 2.5 s: Right's cue not seen");
    assert!(held[LEFT_DIMMER] > 250, "Left held up");
    tick(&engine);
    assert_eq!(render_to(&engine, &mut at, 4.0)[RIGHT_DIMMER], 0, "still held while it plays");
    // Stopped and played again: let go, the show as it is there.
    engine.execute(EngineAction::Transport(TransportAction::Stop)).unwrap();
    tick(&engine);
    engine
        .execute(EngineAction::Transport(TransportAction::Seek { seconds: 3.4 }))
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    tick(&engine);
    at = 3.4;
    let blue = render_to(&engine, &mut at, 3.6);
    assert!(
        (110..145).contains(&blue[RIGHT_DIMMER]),
        "Right's cue seen again after Play: {:?}",
        &blue[..16]
    );
}

/// A black out sent to a frozen stage is seen, and the grand master dims one.
#[test]
fn a_black_out_and_the_grand_master_reach_a_frozen_stage() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Offline);
    lit_setlist(&engine, root.path());
    let press = |action: playback::PlaybackAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::Playback(action),
            })
            .unwrap();
    };
    let master = |level: f32| playback::PlaybackAction::SetMasters {
        intensity: Some(level),
        fx_size: None,
        fx_speed: None,
    };
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    engine.link_tick(engine.midi_now_us());
    let mut at = 0.0;
    assert!(render_to(&engine, &mut at, 2.5)[LEFT_DIMMER] > 250);
    freeze(&engine, Some(1.0));
    press(master(0.0));
    assert_eq!(render_to(&engine, &mut at, 2.6)[LEFT_DIMMER], 0, "the master down");
    press(master(1.0));
    assert!(render_to(&engine, &mut at, 2.7)[LEFT_DIMMER] > 250, "and up: still frozen");
    press(playback::PlaybackAction::HoldOverShow { on: true });
    let dark = render_to(&engine, &mut at, 3.0);
    assert_eq!((dark[LEFT_DIMMER], dark[RIGHT_DIMMER]), (0, 0), "blacked out");
}

/// A panic is the room's: another song opened doesn't end it, and one
/// cleared there isn't back with the song it was pressed in.
#[test]
fn a_panic_lasts_through_a_song_change() {
    use light_safety::SafetyAction;
    use project::Project as _;
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Offline);
    let (first, second) = (root.path().join("First"), root.path().join("Second"));
    engine.new_session(&first).unwrap();
    engine.save().unwrap();
    engine.new_session(&second).unwrap();
    engine.save().unwrap();
    let press = |action: SafetyAction| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::LightSafety(action),
            })
            .unwrap();
    };
    let on = || (engine.project.state().safety.panic, engine.lights.panicked());
    engine.open(&first).unwrap();
    press(SafetyAction::Panic);
    assert_eq!(on(), (true, true));
    engine.open(&second).unwrap();
    assert_eq!(on(), (true, true), "on in the next song");
    press(SafetyAction::ClearPanic);
    assert_eq!(on(), (false, false));
    engine.open(&first).unwrap();
    assert_eq!(on(), (false, false), "and not back with the first");
}

/// Going on to a song with no lights while playing: the stage stays as it is
/// till that song lands, then goes dark.
#[test]
fn the_stage_stays_lit_till_a_song_with_no_lights_lands() {
    let root = tempfile::tempdir().unwrap();
    let engine = engine(Output::Offline);
    engine.new_session(&root.path().join("Songs/Plain")).unwrap();
    engine.save().unwrap();
    lit_setlist(&engine, root.path());
    engine
        .setlist_store()
        .unwrap()
        .execute(SetlistAction::AddEntry {
            setlist: SetlistId("rehearsal".into()),
            piece: Piece::song(song::SongId("plain".into()), ""),
            at: None,
        })
        .unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    engine.link_tick(engine.midi_now_us());
    let mut at = 0.0;
    assert!(render_to(&engine, &mut at, 2.5)[LEFT_DIMMER] > 250);
    engine
        .performer()
        .unwrap()
        .perform(PerformAction::GoToSong { entry: EntryId(2) })
        .unwrap();
    // Offline it lands at once, for the control loop to see.
    assert!(universe(&engine)[LEFT_DIMMER] > 250, "not landed yet");
    render_to(&engine, &mut at, 3.5);
    engine.link_tick(engine.midi_now_us());
    assert_eq!(universe(&engine)[LEFT_DIMMER], 0, "landed");
}
