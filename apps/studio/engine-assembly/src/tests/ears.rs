//! Click, count and guide in the players' ears and never in the house
//! (#1020), on a six-channel null device: outputs 1 and 2 are the house's,
//! 3 and 4 the drummer's, 5 and 6 the singer's.

use routing::{Audience, Channels, Destination, RoutingAction, Send, SendId};

use super::old_support::Song;
use project::Project as _;
use track::TrackId;
use transport::Transport as _;

const PAIRS: [Channels; 2] = [Channels { start: 2, count: 2 }, Channels { start: 4, count: 2 }];
/// The band's level, the click's, the count's and the guide's.
const LEVELS: [f32; 4] = [0.25, 0.1, 0.2, 0.4];

fn send(id: u64, from: u64, to: u64, gain: f64) -> RoutingAction {
    RoutingAction::AddSend {
        send: Send {
            gain,
            ..Send::to_track(SendId(id), TrackId(from), TrackId(to))
        },
    }
}

/// The band (1), a click (2), a count (3) and a guide (4), each one level
/// all through, and a bus for the drummer (5) and for the singer (6).
fn song() -> Song {
    let song = Song::configured(
        "ears",
        None,
        crate::Config {
            output: crate::Output::Null,
            channels: 6,
            block_frames: 128,
            tape_frames: 480_000,
            ..Default::default()
        },
    );
    for (id, (name, level)) in (1..).zip(["Band", "Click", "Count", "Guide"].into_iter().zip(LEVELS)) {
        song.track(id, name, None);
        song.audio(id, id, 0., &vec![level; 480_000]);
    }
    for (id, name, outputs) in [(5, "Drummer", PAIRS[0]), (6, "Singer", PAIRS[1])] {
        song.track(id, name, None);
        song.act(RoutingAction::SetOutputAudience {
            outputs,
            audience: Audience::Ears,
        });
        song.act(RoutingAction::AddSend {
            send: Send {
                to: Destination::Hardware { outputs },
                ..Send::to_hardware(SendId(id), TrackId(id))
            },
        });
    }
    for track in 2..=6 {
        song.act(RoutingAction::SetParentSend {
            track: TrackId(track),
            on: false,
        });
    }
    // The drummer: click, half the count. The singer: count and guide.
    for add in [send(11, 2, 5, 1.0), send(12, 3, 5, 0.5), send(13, 3, 6, 1.0), send(14, 4, 6, 0.5)] {
        song.act(add);
    }
    for track in 2..=4 {
        song.act(RoutingAction::SetEarsOnly {
            track: TrackId(track),
            on: true,
        });
    }
    song
}

/// Play a third of a second; each pair's left side from a quarter of it in.
fn heard(song: &Song) -> [Vec<f32>; 3] {
    let engine = song.engine();
    engine.report();
    let heard = engine.device_heard().expect("the null device");
    let start = heard.frames();
    song.play_from(0.);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while heard.frames() < start + 40_000 {
        assert!(std::time::Instant::now() < deadline, "the null device stopped");
        std::thread::yield_now();
    }
    let (width, tape) = heard.tape().unwrap();
    [0, 2, 4].map(|output| {
        tape.iter()
            .skip((start as usize + 8_000) * width + output)
            .step_by(width)
            .take(28_000)
            .copied()
            .collect()
    })
}

fn is(heard: &[f32], level: f32) -> bool {
    heard.iter().all(|sample| (sample - level).abs() < 1e-5)
}

#[test]
fn each_player_hears_their_own_click_count_and_guide_and_the_house_none() {
    let song = song();
    let [house, drummer, singer] = heard(&song);
    assert!(is(&house, 0.25), "the band alone: {}", house[0]);
    assert!(is(&drummer, 0.1 + 0.2 * 0.5), "{}", drummer[0]);
    assert!(is(&singer, 0.2 + 0.4 * 0.5), "{}", singer[0]);
}

#[test]
fn one_players_click_turned_off_leaves_the_others_as_they_were() {
    let song = song();
    song.act(RoutingAction::SetSendMute {
        id: SendId(12),
        muted: true,
    });
    let [house, drummer, singer] = heard(&song);
    assert!(is(&house, 0.25) && is(&drummer, 0.1) && is(&singer, 0.4));
}

#[test]
fn the_metronome_is_in_the_ears_and_not_the_house() {
    let song = song();
    song.engine()
        .transport
        .execute(transport::TransportAction::SetMetronome { on: true })
        .unwrap();
    let [house, drummer, singer] = heard(&song);
    assert!(is(&house, 0.25), "not one beat");
    for (who, level) in [(&drummer, 0.2), (&singer, 0.4)] {
        assert!(who.iter().any(|sample| (sample - level).abs() > 0.2), "a beat");
    }
}

#[test]
fn a_send_of_the_click_to_the_house_is_refused() {
    let song = song();
    let refused = song.engine().project.execute_all(vec![
        RoutingAction::AddSend {
            send: Send::to_track(SendId(20), TrackId(2), TrackId(1)),
        }
        .into(),
    ]);
    assert!(
        matches!(
            refused,
            Err(project::ProjectError::Routing(routing::RoutingError::WouldReachHouse {
                track: TrackId(2),
                ..
            }))
        ),
        "{refused:?}"
    );
}
