//! Click, count and guide in the players' ears and never in the house
//! (#1020), routed as to a sound card of six channels: outputs 1 and 2 are the house's,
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
fn song(test: &str) -> Song {
    let song = Song::configured(
        &format!("ears-{test}"),
        None,
        crate::Config {
            output: crate::Output::Offline,
            channels: 6,
            block_frames: 128,
            ..Default::default()
        },
    );
    // A render has the house's mix and none of the card's other outputs.
    song.engine().mix.lock().unwrap().rendering = effect_making::Rendering::Live;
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

/// Play half a second; each pair's left side from a sixth of it in.
fn heard(song: &Song) -> [Vec<f32>; 3] {
    let engine = song.engine();
    engine.wait_for_media();
    // The changes so far taken, as an engine that's running has.
    engine.render_wav(2_048).unwrap();
    song.play_from(0.);
    let mut samples = Vec::new();
    engine.render_into(36_000, &mut samples).unwrap();
    [0, 2, 4].map(|output| samples.iter().skip(8_000 * 6 + output).step_by(6).copied().collect())
}

fn is(heard: &[f32], level: f32) -> bool {
    heard.iter().all(|sample| (sample - level).abs() < 1e-5)
}

#[test]
fn each_player_hears_their_own_click_count_and_guide_and_the_house_none() {
    let song = song("players");
    let [house, drummer, singer] = heard(&song);
    assert!(is(&house, 0.25), "the band alone: {}", house[0]);
    assert!(is(&drummer, 0.1 + 0.2 * 0.5), "{}", drummer[0]);
    assert!(is(&singer, 0.2 + 0.4 * 0.5), "{}", singer[0]);
}

#[test]
fn one_players_click_turned_off_leaves_the_others_as_they_were() {
    let song = song("muted");
    song.act(RoutingAction::SetSendMute {
        id: SendId(12),
        muted: true,
    });
    let [house, drummer, singer] = heard(&song);
    for (heard, level) in [(&house, 0.25), (&drummer, 0.1), (&singer, 0.4)] {
        assert!(is(heard, level), "{} for {level}", heard[0]);
    }
}

#[test]
fn the_metronome_is_in_the_ears_and_not_the_house() {
    let song = song("metronome");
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
    let song = song("refused");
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

#[test]
fn a_spoken_call_sounds_in_ears_and_not_in_the_house() {
    use call::{CallAction, CallKind};
    let song = song("spoken");
    let voice = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(voice.path().join("Guide")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut word = hound::WavWriter::create(voice.path().join("Guide/English Female - Chorus.wav"), spec).unwrap();
    for _ in 0..9_600 {
        word.write_sample(0.5_f32).unwrap();
    }
    word.finalize().unwrap();
    // The guide's instrument on a Guide track of its own, in the singer's ears.
    song.track(7, "Guide", None);
    song.act(super::instruments::add_block(
        effect_chains::Owner::Track(TrackId(7)),
        signal::Block {
            state: Some(voice.path().display().to_string()),
            ..super::instruments::effect_block(70, "fts:guide", "Guide")
        },
    ));
    song.act(RoutingAction::SetParentSend {
        track: TrackId(7),
        on: false,
    });
    song.act(send(15, 7, 6, 1.0));
    // At 120: a chorus of two bars, its last one from 2 s.
    song.act(marker::MarkerAction::AddRegion {
        region: marker::Region::new(marker::MarkId(1), 0.0, 4.0, "Chorus"),
    });
    let engine = song.engine();
    let by = session::Author::LOCAL;
    let say = CallAction::Say {
        kind: CallKind::Again,
        text: None,
        lands_at: None,
    };
    engine.do_call(&CallAction::SetSpoken { on: true }, by).unwrap();
    let hear = |frames: u64| {
        let mut samples = Vec::new();
        // Looked at every 50 ms, as a window does.
        for _ in 0..frames / 2_400 {
            engine.link_tick(0);
            engine.render_into(2_400, &mut samples).unwrap();
        }
        [0, 4].map(|output| samples.iter().skip(output).step_by(6).copied().collect::<Vec<f32>>())
    };
    let start = || {
        engine.wait_for_media();
        engine.render_wav(2_048).unwrap();
        song.play_from(0.);
        hear(12_000);
        engine.do_call(&say, by).unwrap();
        let heard = hear(132_000);
        engine.do_call(&CallAction::Clear, by).unwrap();
        heard
    };
    // The house could hear that track: it isn't spoken on.
    let [house, singer] = start();
    assert!(is(&house, 0.25) && is(&singer, 0.4), "nothing said");
    let unsaid = engine.call_now().unsaid;
    assert!(unsaid.as_ref().is_some_and(|why| why.contains("the players' alone")), "{unsaid:?}");
    song.act(RoutingAction::SetEarsOnly {
        track: TrackId(7),
        on: true,
    });
    song.engine();
    let [house, singer] = start();
    assert!(is(&house, 0.25), "not a word in the house");
    let word: Vec<usize> = (0..singer.len()).filter(|at| (singer[*at] - 0.4).abs() > 0.1).collect();
    assert!((9_000..=9_600).contains(&word.len()), "the whole word, once: {}", word.len());
    // A bar before it happens: at 2 s, heard from a quarter of one on.
    assert!((84_000..88_000).contains(&word[0]), "{}", word[0]);
    assert_eq!(engine.call_now().unsaid, None);
}
