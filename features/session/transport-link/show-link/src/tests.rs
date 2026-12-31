//! The link over the fake carrier: a follower hears where the set is and
//! projects it on its own clock, offset by the pings; the host sends on a
//! change, a heartbeat and to a follower that came, not on every poll.

use std::sync::Arc;

use carrier::{CarrierRef, PeerId};
use carrier_fake::FakeNetwork;
use show_position::{ShowPosition, SongOf};

use super::*;

const IGNITION: PeerId = PeerId(7);

fn pair(network: &FakeNetwork) -> (ShowHost, ShowLink) {
    let host: CarrierRef = Arc::new(network.join(HOST));
    let follower: CarrierRef = Arc::new(network.join(IGNITION));
    (ShowHost::new(host), ShowLink::new(follower))
}

fn cue(entry: u64, seconds: f64, playing: bool, stamp: f64) -> Cue {
    Cue {
        entry: Some(entry),
        position: ShowPosition {
            song: Some(SongOf {
                setlist: "recital".into(),
                song: 1,
            }),
            seconds,
            stamp,
            playing,
            ..ShowPosition::default()
        },
        section: None,
        looping: None,
        nth: None,
        queued: None,
    }
}

#[test]
fn a_follower_hears_where_the_set_is_and_projects_it_on_its_own_clock() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    assert_eq!(link.wanted(0.0), None, "nothing heard yet");
    assert_eq!(link.status(0.0), Status::Waiting);
    link.poll(1_000.0);
    host.poll(1_000.0);
    host.publish(cue(2, 10.0, true, 1_000.0), 1_000.0);
    assert!(link.poll(1_000.0), "the cue came");
    assert_eq!(link.setlist(), Some("recital"));
    let wanted = link.wanted(1_500.0).expect("a cue");
    assert_eq!((wanted.entry, wanted.playing), (Some(2), true));
    assert!((wanted.seconds - 10.5).abs() < 1e-9, "half a second on: {wanted:?}");
}

#[test]
fn the_offset_between_the_clocks_comes_from_the_pings() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    // The follower's clock is 5 s behind the host's.
    link.poll(0.0);
    host.poll(5_010.0);
    link.poll(20.0);
    assert!(
        (link.offset() - 5_000.0).abs() < 1e-9,
        "the host's clock minus ours: {}",
        link.offset()
    );
    assert_eq!(link.status(20.0), Status::Up { rtt_ms: 20.0 });
    host.publish(cue(1, 30.0, true, 6_000.0), 6_000.0);
    link.poll(1_000.0);
    // At our 1 000 the host's clock reads 6 000: just as it was stamped.
    let wanted = link.wanted(1_000.0).expect("a cue");
    assert!((wanted.seconds - 30.0).abs() < 1e-9, "{wanted:?}");
}

#[test]
fn the_host_sends_on_a_change_a_heartbeat_and_to_a_follower_that_came() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    host.poll(0.0);
    host.publish(cue(1, 0.0, true, 0.0), 0.0);
    assert!(link.poll(0.0), "sent to the follower that came");
    // Playing on as it said: no news until the heartbeat.
    host.publish(cue(1, 0.1, true, 100.0), 100.0);
    assert!(!link.poll(100.0), "the same position moving on isn't a change");
    host.publish(cue(1, 0.25, true, 250.0), 250.0);
    assert!(link.poll(250.0), "the heartbeat");
    // Stopped: sent at once (past the minimum gap).
    host.publish(cue(1, 0.3, false, 300.0), 300.0);
    assert!(link.poll(300.0), "a stop is a change");
    assert!(!link.wanted(300.0).expect("a cue").playing);
    // Another song within the gap waits for it…
    host.publish(cue(2, 0.0, false, 310.0), 310.0);
    assert!(!link.poll(310.0), "no sooner than the gap");
    host.publish(cue(2, 0.0, false, 325.0), 325.0);
    assert!(link.poll(325.0), "…then goes");
    assert_eq!(link.wanted(325.0).expect("a cue").entry, Some(2));
}

#[test]
fn a_follower_that_loses_the_host_reads_lost_and_follows_on_from_the_last_cue() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    link.poll(0.0);
    host.poll(0.0);
    host.publish(cue(3, 60.0, true, 0.0), 0.0);
    link.poll(0.0);
    // The host's carrier dropped: it leaves the relay.
    drop(host);
    link.poll(10.0);
    assert!(matches!(link.status(3_000.0), Status::Lost { .. }), "{:?}", link.status(3_000.0));
    let wanted = link.wanted(3_000.0).expect("the last cue kept");
    assert!(wanted.playing && (wanted.seconds - 63.0).abs() < 0.1, "playing on: {wanted:?}");
}

#[test]
fn a_followers_presses_go_to_the_host_in_order_and_nowhere_without_it() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    host.poll(0.0);
    link.poll(0.0);
    assert!(
        link.ask(Ask::Seek {
            seconds: 42.5,
            from: Some(2)
        }) && link.ask(Ask::Play)
            && link.ask(Ask::GoToSong { entry: 3, beside: None })
    );
    assert_eq!(
        host.poll(10.0),
        [
            Ask::Seek {
                seconds: 42.5,
                from: Some(2)
            },
            Ask::Play,
            Ask::GoToSong { entry: 3, beside: None }
        ]
    );
    assert_eq!(host.poll(20.0), [], "each once");
    drop(host);
    link.poll(30.0);
    assert!(!link.ask(Ask::Stop), "no host: the press goes nowhere");
}

#[test]
fn a_new_section_is_sent_at_once_and_read_by_the_follower() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    host.poll(0.0);
    host.publish(
        Cue {
            section: Some("Verse 1".into()),
            ..cue(1, 0.0, true, 0.0)
        },
        0.0,
    );
    assert!(link.poll(0.0));
    assert_eq!(link.section(), Some("Verse 1"));
    // The same section playing on: no news before the heartbeat.
    host.publish(
        Cue {
            section: Some("Verse 1".into()),
            ..cue(1, 0.05, true, 50.0)
        },
        50.0,
    );
    assert!(!link.poll(50.0), "the same section isn't news");
    // Into the chorus, well before the heartbeat: sent now.
    host.publish(
        Cue {
            section: Some("Chorus".into()),
            ..cue(1, 0.1, true, 100.0)
        },
        100.0,
    );
    assert!(link.poll(100.0), "a new section is a change");
    assert_eq!(link.section(), Some("Chorus"));
}

#[test]
fn followers_and_hosts_from_before_sections_travelled_read_each_other() {
    /// The cue as it was before the section (the show build's).
    #[derive(serde::Serialize, serde::Deserialize)]
    enum OldToFollower {
        Cue(OldCue),
    }
    #[derive(serde::Serialize, serde::Deserialize)]
    struct OldCue {
        entry: Option<u64>,
        position: ShowPosition,
    }
    // A new host's cue, section and all, read by an old follower.
    let new = serde_json::to_vec(&ToFollower::Cue(Cue {
        section: Some("Bridge".into()),
        ..cue(3, 1.0, true, 0.0)
    }))
    .unwrap();
    let OldToFollower::Cue(old) = serde_json::from_slice::<OldToFollower>(&new).expect("an old follower reads it");
    assert_eq!((old.entry, old.position.seconds), (Some(3), 1.0));
    // An old host's cue read by a new follower: no section.
    let old = serde_json::to_vec(&OldToFollower::Cue(OldCue {
        entry: Some(4),
        position: ShowPosition::default(),
    }))
    .unwrap();
    let Ok(ToFollower::Cue(read)) = serde_json::from_slice::<ToFollower>(&old) else {
        panic!("a new follower reads it")
    };
    assert_eq!((read.entry, read.section, read.looping), (Some(4), None, None));
}

/// Session goes round a section: the follower turns back where it does, on
/// the last word it had, not when the next one comes.
#[test]
fn a_loop_turns_back_on_time_on_the_follower() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    link.poll(0.0);
    host.poll(0.0);
    let round = Cue {
        looping: Some((10.0, 20.0)),
        ..cue(2, 19.5, true, 0.0)
    };
    host.publish(round, 0.0);
    assert!(link.poll(0.0));
    let at = |now| link.wanted(now).expect("a cue").seconds;
    assert!((at(400.0) - 19.9).abs() < 1e-9);
    assert!((at(600.0) - 10.1).abs() < 1e-9, "{}", at(600.0));
    assert_eq!(link.looping(), Some((10.0, 20.0)));
}

/// The host's app started again: its clock starts over. Its first cue waits
/// for the clocks' new offset instead of being read hours out.
#[test]
fn a_host_started_again_is_read_on_its_new_clock() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    // The host has run for an hour, the follower for none.
    link.poll(0.0);
    host.poll(3_600_000.0);
    link.poll(0.0);
    host.publish(cue(2, 10.0, true, 3_600_000.0), 3_600_000.0);
    link.poll(0.0);
    assert!((link.wanted(0.0).expect("a cue").seconds - 10.0).abs() < 0.01);
    drop(host);
    link.poll(1_000.0);
    // Again, from zero, on the next song.
    let mut host = ShowHost::new(Arc::new(network.join(HOST)));
    host.poll(0.0);
    host.publish(cue(3, 5.0, true, 0.0), 0.0);
    link.poll(2_000.0);
    assert_eq!(link.wanted(2_000.0).expect("a cue").entry, Some(2), "not placed yet");
    host.poll(0.0);
    assert!(link.poll(2_000.0), "news once it's placed");
    let wanted = link.wanted(2_000.0).expect("a cue");
    assert_eq!(wanted.entry, Some(3));
    assert!((wanted.seconds - 5.0).abs() < 0.01, "{wanted:?}");
}

/// The old follower's three: a place said before a seek, before a stop and
/// before the next song, each arriving after it. None takes the song back.
#[test]
fn what_was_overtaken_on_the_network_never_takes_the_song_back() {
    let network = FakeNetwork::new();
    let carrier = network.join(HOST);
    let mut link = ShowLink::new(Arc::new(network.join(IGNITION)));
    link.poll(0.0);
    let say = |cue: Cue| carrier.send(To::Everyone, encode(&ToFollower::Cue(cue))).expect("it's there");
    let _ = carrier.receive();
    carrier
        .send(To::Everyone, encode(&ToFollower::Pong { sent: 0.0, host: 0.0 }))
        .expect("it's there");
    let later = [
        cue(1, 60.0, true, 1_000.0),
        cue(1, 61.0, false, 2_000.0),
        cue(2, 0.0, true, 3_000.0),
    ];
    let late = [cue(1, 0.9, true, 900.0), cue(1, 60.9, true, 1_900.0), cue(1, 61.0, false, 2_900.0)];
    for (known, overtaken) in later.into_iter().zip(late) {
        let now = known.position.stamp;
        say(known.clone());
        assert!(link.poll(now));
        let wanted = link.wanted(now);
        say(overtaken);
        assert!(!link.poll(now), "no news");
        assert_eq!((link.cue(), link.wanted(now)), (Some(&known), wanted));
    }
    // Started again with nobody told: its clock is another.
    say(cue(1, 5.0, false, -60_000.0));
    assert!(link.poll(3_100.0));
}

/// A backup computer asks what the show's songs are made of, and hears of
/// the move that's queued as soon as it is.
#[test]
fn the_sets_files_are_asked_and_said_and_a_queued_move_is_sent_at_once() {
    let network = FakeNetwork::new();
    let (mut host, mut link) = pair(&network);
    host.poll(0.0);
    link.poll(0.0);
    assert!(!host.files_asked());
    assert!(link.ask_files());
    host.poll(10.0);
    assert!(host.files_asked() && !host.files_asked(), "once");
    let files = SetFiles {
        setlist: "recital".into(),
        songs: vec![(1, Some("a".into())), (2, None)],
    };
    host.say_files(files.clone());
    host.publish(cue(2, 10.0, true, 10.0), 10.0);
    link.poll(20.0);
    assert_eq!((link.take_files(), link.take_files()), (Some(files), None));
    let queued = setlist::QueuedMove {
        to: setlist::MoveTo::Stop { fade_ms: 500 },
        lands_at: 12.0,
        late: false,
        count_in: 0,
    };
    let next = Cue {
        queued: Some(queued),
        ..cue(2, 10.03, true, 40.0)
    };
    host.publish(next.clone(), 40.0);
    link.poll(50.0);
    assert_eq!(link.cue(), Some(&next), "sooner than the next heartbeat");
    assert_eq!(link.quiet(350.0), Some(300.0));
}
