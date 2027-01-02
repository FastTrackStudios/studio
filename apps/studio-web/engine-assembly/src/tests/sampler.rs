//! A track of the song's own on a sampled instrument ([`tones`]).

use super::null::{desktop_with, web_with};
use super::tones::{KEY, TRACK, packed, tones, track_on};
use crate::{Command, Heard, WebEngine};
use mixer::{Input, MixerAction, Monitoring};
use project::ProjectState;
use sample_stream::cache::PackCodec;
use song_fixture::RATE;
use transport::TransportAction;

fn loudest(sound: &[f32], from: f64, to: f64) -> f32 {
    let frame = |seconds: f64| 2 * (seconds * f64::from(RATE)) as usize;
    sound[frame(from)..frame(to)]
        .iter()
        .fold(0.0, |most, sample| most.max(sample.abs()))
}

/// How many times the left side goes up through zero in a second.
fn pitch(sound: &[f32], from: f64, to: f64) -> f64 {
    let frame = |seconds: f64| 2 * (seconds * f64::from(RATE)) as usize;
    let left: Vec<f32> = sound[frame(from)..frame(to)].iter().step_by(2).copied().collect();
    left.windows(2).filter(|two| two[0] < 0.0 && two[1] >= 0.0).count() as f64 / (to - from)
}

fn playing(engine: &mut WebEngine, seconds: f64) -> Vec<f32> {
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    engine.render_interleaved((seconds * f64::from(RATE)) as u64, 128)
}

#[test]
fn a_song_s_sampler_track_is_the_desktop_s() {
    let made = tempfile::tempdir().unwrap();
    // Not compressed: rendered offline the desktop streams those, with gaps.
    let pack = packed(made.path(), "tones", 440.0, PackCodec::PcmI16).display().to_string();
    let folder = tempfile::tempdir().unwrap();
    let (project, reference) = desktop_with(folder.path(), track_on(&pack), None);
    let (heard, _) = web_with(folder.path(), &project, 4, |engine| {
        engine.install_instrument(&pack, std::fs::read(&pack).unwrap()).unwrap();
    });
    let (without, _) = web_with(folder.path(), &project, 4, |_| {});
    let furthest = |other: &[f32]| heard.iter().zip(other).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(furthest(&without) > 0.02, "it sounds");
    let off = furthest(&reference);
    assert!(off < 1e-6, "{:.1} dBFS from the desktop's", 20.0 * off.log10());
}

/// Nothing goes on decoding in a page: a long compressed sample is held
/// whole, each of those a key takes in turn.
#[test]
fn every_sample_of_a_key_is_held_whole_and_heard_to_its_end() {
    let made = tempfile::tempdir().unwrap();
    let pack = tones(made.path(), "tones", 440.0);
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(ProjectState::default().apply_all(&track_on("tones")).unwrap()).unwrap();
    engine.install_instrument("tones", std::fs::read(&pack).unwrap()).unwrap();
    assert_eq!(engine.instruments.bytes(), 2 * 2 * RATE as usize, "two seconds of 16 bits");
    let sound = playing(&mut engine, 2.0);
    for (from, hz) in [(0.0, 440.0), (1.0, 660.0)] {
        assert!(loudest(&sound, from + 0.6, from + 0.9) > 0.02, "the stroke at {from}");
        let heard = pitch(&sound, from + 0.2, from + 0.9);
        assert!((heard - hz).abs() < 5.0, "{heard} Hz, not {hz}");
    }
}

#[test]
fn a_track_given_another_instrument_plays_that_one() {
    let made = tempfile::tempdir().unwrap();
    let mut engine = WebEngine::new(RATE).unwrap();
    for (name, hz) in [("low", 220.0), ("high", 880.0)] {
        let pack = tones(made.path(), name, hz);
        engine.load(ProjectState::default().apply_all(&track_on(name)).unwrap()).unwrap();
        assert_eq!(engine.instruments_wanted().into_iter().collect::<Vec<_>>(), [name]);
        engine.install_instrument(name, std::fs::read(&pack).unwrap()).unwrap();
        engine.command(Command::Transport(TransportAction::Seek { seconds: 0.0 })).unwrap();
        let heard = pitch(&playing(&mut engine, 1.0), 0.3, 0.9);
        assert!((heard - hz as f64).abs() < 5.0, "{heard} Hz on {name}");
        engine.command(Command::Transport(TransportAction::Stop)).unwrap();
        engine.render_interleaved(u64::from(RATE), 128);
    }
}

/// Added as the song plays, its samples come in with the blocks.
#[test]
fn an_instrument_added_while_the_song_plays_is_heard_soon_after() {
    let made = tempfile::tempdir().unwrap();
    let pack = tones(made.path(), "tones", 440.0);
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(ProjectState::default()).unwrap();
    playing(&mut engine, 0.2);
    engine.load(ProjectState::default().apply_all(&track_on("tones")).unwrap()).unwrap();
    engine.install_instrument("tones", std::fs::read(&pack).unwrap()).unwrap();
    assert_eq!(engine.instruments.bytes(), 0, "nothing holds a block up");
    let sound = engine.render_interleaved(2 * u64::from(RATE), 128);
    assert!(loudest(&sound, 0.9, 1.6) > 0.02);
}

/// The track listening to `device`, stopped, its key struck by the page.
fn listening(device: Option<u8>) -> (tempfile::TempDir, WebEngine) {
    let made = tempfile::tempdir().unwrap();
    let pack = tones(made.path(), "tones", 440.0);
    let mut actions = track_on("tones");
    actions.extend([
        MixerAction::SetInput {
            id: TRACK,
            input: Some(Input::Midi { device, channel: None }),
            port: None,
        }
        .into(),
        MixerAction::SetMonitoring {
            id: TRACK,
            monitoring: Monitoring::On,
        }
        .into(),
        MixerAction::SetRecordArm { id: TRACK, armed: true }.into(),
    ]);
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(ProjectState::default().apply_all(&actions).unwrap()).unwrap();
    engine.install_instrument("tones", std::fs::read(&pack).unwrap()).unwrap();
    engine.render_interleaved(u64::from(RATE) / 10, 128);
    engine.command(Command::Strike(vec![KEY])).unwrap();
    (made, engine)
}

#[test]
fn the_page_s_keyboard_is_heard_only_where_the_virtual_one_would_be() {
    for (device, heard) in [(None, true), (Some(mixer::VIRTUAL_KEYBOARD), true), (Some(0), false)] {
        let (_made, mut engine) = listening(device);
        let sound = engine.render_interleaved(u64::from(RATE) / 4, 128);
        assert_eq!(loudest(&sound, 0.05, 0.25) > 0.02, heard, "{device:?}");
    }
}

/// A note just written still held as Play is pressed on it: let go first.
#[test]
fn a_struck_note_does_not_end_the_song_s_own() {
    let (_made, mut engine) = listening(None);
    engine.render_interleaved(u64::from(RATE) / 10, 128);
    let sound = playing(&mut engine, 1.0);
    assert!(loudest(&sound, 0.6, 0.9) > 0.02, "the song's note goes on");
}

/// The mastering section in a page: the mix until it's asked for, then at
/// the mix's loudness, and the mix again with the next song.
#[test]
fn a_song_is_heard_with_its_mastering_at_the_mixs_loudness() {
    let made = tempfile::tempdir().unwrap();
    let pack = tones(made.path(), "tones", 440.0);
    let plain = ProjectState::default().apply_all(&track_on("tones")).unwrap();
    let trim = signal::Block {
        params: [("in_gain".to_owned(), 12.0), ("ceiling".to_owned(), -1.0)].into(),
        ..signal::Block::new("90", signal::BlockKind::Signal("master-limiter".into()))
    };
    let action = effect_chains::EffectsAction {
        owner: effect_chains::Owner::Mastering,
        action: signal::ChainAction::AddBlock {
            layer: "Main".into(),
            block: trim,
            at: None,
        },
    };
    let song = plain.apply(&action.into()).unwrap();
    let sound = |project: &ProjectState, on: bool| {
        let mut engine = WebEngine::new(RATE).unwrap();
        engine.load(project.clone()).unwrap();
        engine.install_instrument("tones", std::fs::read(&pack).unwrap()).unwrap();
        engine.command(Command::Mastering(on)).unwrap();
        // An edit while it's heard so leaves it so.
        let unmute = mixer::MixerAction::SetMute {
            id: mixer::StripId::MASTER,
            muted: false,
        };
        engine.command(Command::Project(unmute.into())).unwrap();
        let sound = playing(&mut engine, 1.0);
        let louder = engine.report().mastering_louder_db;
        engine.load(project.clone()).unwrap();
        assert!(engine.report().mastering_louder_db.is_none(), "another song starts as its mix");
        (sound, louder)
    };
    let (mix, _) = sound(&plain, false);
    let (without, none) = sound(&song, false);
    assert!(mix == without && none.is_none(), "not asked for: the mix, to the sample");
    let (mastered, louder) = sound(&song, true);
    assert!((louder.unwrap() - 12.04).abs() < 0.3, "{louder:?}");
    let (mix, mastered) = (loudest(&mix, 0.6, 0.9), loudest(&mastered, 0.6, 0.9));
    assert!(mix > 0.02 && (mastered / mix - 1.0).abs() < 0.03, "{mastered} against {mix}");
}

/// Asked for over a song with nothing in its section, it isn't said to be
/// heard; an effect put in then is, once half a second has sounded.
#[test]
fn the_section_is_said_to_be_heard_only_while_it_is() {
    let made = tempfile::tempdir().unwrap();
    let pack = tones(made.path(), "tones", 440.0);
    let mut engine = WebEngine::new(RATE).unwrap();
    engine.load(ProjectState::default().apply_all(&track_on("tones")).unwrap()).unwrap();
    engine.install_instrument("tones", std::fs::read(&pack).unwrap()).unwrap();
    assert_eq!(engine.report().mastering, Heard::Mix);
    engine.command(Command::Mastering(true)).unwrap();
    playing(&mut engine, 1.0);
    assert_eq!(engine.report().mastering, Heard::Nothing, "asked for, and not there");

    let limiter = signal::Block::new("90", signal::BlockKind::Signal("master-limiter".into()));
    let add = effect_chains::EffectsAction {
        owner: effect_chains::Owner::Mastering,
        action: signal::ChainAction::AddBlock {
            layer: "Main".into(),
            block: limiter,
            at: None,
        },
    };
    engine.command(Command::Project(add.into())).unwrap();
    assert_eq!(engine.report().mastering, Heard::Waits, "in, and its level not known yet");
    engine
        .command(Command::Transport(TransportAction::SeekNow { seconds: 0.0 }))
        .unwrap();
    engine.render_interleaved(u64::from(RATE), 128);
    assert_eq!(engine.report().mastering, Heard::Mastered);
    engine.command(Command::Mastering(false)).unwrap();
    engine.render_interleaved(u64::from(RATE) / 10, 128);
    assert_eq!(engine.report().mastering, Heard::Mix);
}
