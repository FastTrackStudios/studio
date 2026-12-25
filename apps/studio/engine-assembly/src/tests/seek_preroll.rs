//! A seek while playing, pre-rolled: the transport stops, lands, and plays
//! after the project's pre-roll, so an instrument that plays its timeline
//! ahead (Signal) builds the new place as it would from a stop. Taken back
//! by a play, a stop or another seek; not made while live input is heard,
//! unless the project says so, nor offline.
//!
//! On a null engine (a real-time clock, no sound card): what's *sent* is
//! asserted, so nothing waits on a block.

use super::studio_parts;
use crate::{Config, Engine, Output};
use mixer::{MixerAction, Monitoring};
use project::{Project as _, ProjectAction, SeekPrerollAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

/// A null engine playing, its pre-roll `ms` long.
fn playing(output: Output, ms: u32) -> Engine {
    let engine = studio_parts::start(Config {
        output,
        ..Config::default()
    })
    .expect("opens");
    engine
        .project
        .execute_all(vec![SeekPrerollAction::SetLength { ms }.into()])
        .unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.move_transport(TransportAction::Play).unwrap();
    engine
}

/// Where the transport has been sent, in seconds, and whether it plays.
fn sent(engine: &Engine) -> (f64, bool) {
    let state = engine.transport.sent();
    (state.anchor.0 as f64 / f64::from(state.rate.hz()), state.playing)
}

#[test]
fn a_seek_while_playing_stops_lands_and_plays_after_its_preroll() {
    let engine = playing(Output::Null, 30);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    assert_eq!(sent(&engine), (2.0, false), "stopped at the new place, waiting");
    engine.wait_for_preroll();
    assert!(sent(&engine).1, "and then playing");
}

#[test]
fn a_stop_during_the_preroll_takes_its_play_back() {
    let engine = playing(Output::Null, 1_000);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    engine.move_transport(TransportAction::Stop).unwrap();
    engine.wait_for_preroll();
    assert!(!sent(&engine).1, "a stop stays stopped");
}

#[test]
fn a_play_during_the_preroll_plays_at_once() {
    let engine = playing(Output::Null, 1_000);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    engine.move_transport(TransportAction::Play).unwrap();
    assert_eq!(sent(&engine), (2.0, true));
    engine.wait_for_preroll();
}

#[test]
fn a_seek_during_the_preroll_rolls_again_from_there() {
    let engine = playing(Output::Null, 30);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    engine.move_transport(TransportAction::Seek { seconds: 5.0 }).unwrap();
    assert_eq!(sent(&engine), (5.0, false));
    engine.wait_for_preroll();
    assert!(sent(&engine).1);
}

#[test]
fn a_tempo_during_the_preroll_leaves_it_rolling() {
    let engine = playing(Output::Null, 30);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    engine.move_transport(TransportAction::SetTempo { bpm: 100.0 }).unwrap();
    engine.wait_for_preroll();
    assert!(sent(&engine).1, "the pre-roll still plays");
}

#[test]
fn off_for_playback_a_seek_plays_on() {
    let engine = playing(Output::Null, 30);
    engine
        .project
        .execute_all(vec![SeekPrerollAction::SetForPlayback { on: false }.into()])
        .unwrap();
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    assert!(sent(&engine).1, "never stopped");
}

#[test]
fn live_input_heard_plays_on_unless_the_project_says_so() {
    let engine = playing(Output::Null, 30);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(1),
                monitoring: Monitoring::On,
            }),
        ])
        .unwrap();
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    assert!(sent(&engine).1, "someone playing along isn't left in silence");
    engine
        .project
        .execute_all(vec![SeekPrerollAction::SetForLiveInput { on: true }.into()])
        .unwrap();
    engine.move_transport(TransportAction::Seek { seconds: 4.0 }).unwrap();
    assert_eq!(sent(&engine), (4.0, false), "asked for, it's made");
    engine.wait_for_preroll();
}

#[test]
fn offline_nothing_waits() {
    let engine = playing(Output::Offline, 30);
    engine.move_transport(TransportAction::Seek { seconds: 2.0 }).unwrap();
    assert!(sent(&engine).1);
}

/// A section pressed in a window is the same seek: pre-rolled too. Its stop
/// stays where it is: where the playhead goes after is the window's own.
#[test]
fn a_seek_from_a_window_is_pre_rolled_and_its_stop_stays() {
    let engine = std::sync::Arc::new(playing(Output::Null, 30));
    let window = engine.played();
    window.execute(TransportAction::Seek { seconds: 2.0 }).unwrap();
    assert_eq!(sent(&engine), (2.0, false), "stopped at the new place, waiting");
    engine.wait_for_preroll();
    assert!(sent(&engine).1, "and then playing");
    window.execute(TransportAction::Stop).unwrap();
    let (at, playing) = sent(&engine);
    assert!(at >= 2.0 && !playing);
}
