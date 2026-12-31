//! The follower over the fake carrier, and its rules as plain values.

use std::sync::Arc;

use carrier::{CarrierRef, PeerId};
use carrier_fake::FakeNetwork;
use show_follow::Cue;
use show_link::{HOST, ShowHost};
use show_position::ShowPosition;

use super::*;

fn pair(network: &FakeNetwork) -> (ShowHost, Follower) {
    let host: CarrierRef = Arc::new(network.join(HOST));
    let follower: CarrierRef = Arc::new(network.join(PeerId(9)));
    (ShowHost::new(host), Follower::studio("voyager:47711", follower))
}

fn cue(entry: u64, seconds: f64, stamp: f64, section: Option<&str>) -> Cue {
    Cue {
        entry: Some(entry),
        position: ShowPosition {
            seconds,
            stamp,
            playing: true,
            ..ShowPosition::default()
        },
        section: section.map(str::to_owned),
        looping: None,
        nth: None,
        queued: None,
    }
}

#[test]
fn a_source_reads_as_a_person_says_it() {
    assert_eq!(
        Source::Studio {
            address: "voyager:47711".into()
        }
        .label(),
        "Studio @ voyager:47711"
    );
    assert_eq!(Source::Ableton { host: "10.77.0.2".into() }.label(), "Ableton @ 10.77.0.2");
}

#[test]
fn the_follower_waits_then_follows_the_song_place_and_section_then_reads_lost() {
    let network = FakeNetwork::new();
    let (mut host, mut follower) = pair(&network);
    assert_eq!(
        follower.sync(0.0, Some("the pass".into())),
        SyncStatus::Waiting {
            why: Some("the pass".into())
        }
    );
    assert_eq!(follower.followed(0.0), None, "nothing heard: nowhere");
    follower.poll(0.0);
    host.poll(0.0);
    host.publish(cue(4, 30.0, 0.0, Some("Chorus 1")), 0.0);
    assert!(follower.poll(0.0));
    assert_eq!(follower.sync(0.0, None).kind(), "up");
    let followed = follower.followed(1_000.0).expect("heard");
    assert_eq!(
        (followed.entry, followed.playing, followed.section.as_deref()),
        (Some(4), true, Some("Chorus 1"))
    );
    assert!((followed.seconds - 31.0).abs() < 1e-9, "a second on: {followed:?}");
    // Nothing for long enough: lost, and still where it ran on to.
    assert!(matches!(follower.sync(5_000.0, None), SyncStatus::Lost { .. }));
    assert!((follower.followed(5_000.0).expect("kept").seconds - 35.0).abs() < 1e-9);
}

#[test]
fn steering_asks_for_a_song_once_while_it_opens_and_seeks_no_closer_than_it_lands() {
    let mut steering = Steering::default();
    let here = Here {
        entry: Some(1),
        seconds: 0.0,
        playing: false,
    };
    let wanted = Wanted {
        entry: Some(2),
        seconds: 10.0,
        playing: true,
    };
    assert_eq!(steering.steps(here, wanted, 0.0), vec![Step::GoToSong { entry: 2 }]);
    assert_eq!(steering.steps(here, wanted, 500.0), vec![], "still opening");
    assert_eq!(
        steering.steps(here, wanted, SONG_AGAIN_MS),
        vec![Step::GoToSong { entry: 2 }],
        "asked again"
    );
    // On the song, out of place: one seek, not another before it lands.
    let on = Here {
        entry: Some(2),
        seconds: 0.0,
        playing: true,
    };
    assert!(steering.steps(on, wanted, 5_000.0).contains(&Step::Seek { seconds: 10.0 }));
    assert!(
        !steering
            .steps(on, wanted, 5_100.0)
            .iter()
            .any(|step| matches!(step, Step::Seek { .. }))
    );
    assert!(
        steering
            .steps(on, wanted, 5_000.0 + SEEK_AGAIN_MS)
            .iter()
            .any(|step| matches!(step, Step::Seek { .. }))
    );
}

#[test]
fn a_section_is_the_span_a_time_falls_in() {
    let spans = [
        Span {
            start: 0.0,
            end: 10.0,
            name: "Intro".into(),
        },
        Span {
            start: 12.0,
            end: 30.0,
            name: "Verse 1".into(),
        },
    ];
    assert_eq!(section_at(&spans, 0.0), Some("Intro"));
    assert_eq!(section_at(&spans, 10.0), None, "the end is out; a gap is no section");
    assert_eq!(section_at(&spans, 29.9), Some("Verse 1"));
    assert_eq!(section_at(&spans, 30.0), None, "after the last");
    assert_eq!(section_at(&[], 5.0), None);
}

#[test]
fn a_hosts_sections_are_read_again_on_another_song_and_after_a_while() {
    let mut sections = Sections::default();
    let mut reads = 0;
    let mut read = |name: &str| {
        reads += 1;
        vec![Span {
            start: 0.0,
            end: 1.0,
            name: name.into(),
        }]
    };
    assert_eq!(sections.of(Some(1), 0.0, || read("A"))[0].name, "A");
    assert_eq!(sections.of(Some(1), 1_000.0, || read("B"))[0].name, "A", "kept");
    assert_eq!(sections.of(Some(2), 1_000.0, || read("C"))[0].name, "C", "another song");
    assert_eq!(
        sections.of(Some(2), 1_000.0 + SECTIONS_AGAIN_MS, || read("D"))[0].name,
        "D",
        "a while on"
    );
    assert_eq!(reads, 3);
}

fn show(entry: u64, seconds: f64, playing: bool, rate: f64) -> Followed {
    Followed {
        entry: Some(entry),
        setlist: None,
        seconds,
        playing,
        section: None,
        nth: 1,
        rate,
        looping: None,
    }
}

fn here(entry: u64, seconds: f64, playing: bool) -> Here {
    Here {
        entry: Some(entry),
        seconds,
        playing,
    }
}

#[test]
fn the_reference_bends_toward_a_small_gap_and_jumps_a_big_one() {
    let mut clock = FollowClock::new(ChaseRules::AUDIO);
    // On the show: plays at its rate.
    assert_eq!(
        clock.chase(&show(1, 10.0, true, 1.0), here(1, 10.0, true)),
        Chase::Play { rate: 1.0 }
    );
    // 2 ms behind: a little faster (2 ms over the half-second catch-up: 0.4 %).
    let Chase::Play { rate } = clock.chase(&show(1, 10.002, true, 1.0), here(1, 10.0, true)) else {
        panic!("a bend")
    };
    assert!((rate - 1.004).abs() < 1e-9, "{rate}");
    // 100 ms ahead: slower, but never more than 1 %.
    assert_eq!(
        clock.chase(&show(1, 10.0, true, 1.0), here(1, 10.1, true)),
        Chase::Play { rate: 0.99 }
    );
    // 200 ms out: a jump.
    assert_eq!(
        clock.chase(&show(1, 10.0, true, 1.0), here(1, 10.2, true)),
        Chase::Jump {
            entry: Some(1),
            seconds: 10.0,
            playing: true,
            rate: 1.0
        }
    );
}

#[test]
fn another_song_play_or_stop_and_a_tempo_change_resync_at_once() {
    let mut clock = FollowClock::new(ChaseRules::AUDIO);
    let jump = |entry, seconds, playing, rate| Chase::Jump {
        entry: Some(entry),
        seconds,
        playing,
        rate,
    };
    assert_eq!(
        clock.chase(&show(2, 0.0, true, 1.0), here(1, 50.0, true)),
        jump(2, 0.0, true, 1.0),
        "another song"
    );
    assert_eq!(
        clock.chase(&show(2, 5.0, true, 1.0), here(2, 5.0, false)),
        jump(2, 5.0, true, 1.0),
        "the show started"
    );
    assert_eq!(clock.chase(&show(2, 6.0, true, 1.0), here(2, 6.0, true)), Chase::Play { rate: 1.0 });
    assert_eq!(
        clock.chase(&show(2, 7.0, true, 1.05), here(2, 7.0, true)),
        jump(2, 7.0, true, 1.05),
        "a tempo change"
    );
    assert_eq!(
        clock.chase(&show(2, 8.0, true, 1.05), here(2, 8.0, true)),
        Chase::Play { rate: 1.05 },
        "then on at the new rate"
    );
}

#[test]
fn stopped_it_holds_on_the_shows_place_and_is_put_there_when_off() {
    let mut clock = FollowClock::new(ChaseRules::AUDIO);
    assert_eq!(clock.chase(&show(1, 30.0, false, 1.0), here(1, 30.002, false)), Chase::Hold);
    assert_eq!(
        clock.chase(&show(1, 30.0, false, 1.0), here(1, 12.0, false)),
        Chase::Jump {
            entry: Some(1),
            seconds: 30.0,
            playing: false,
            rate: 1.0
        },
        "a seek while stopped"
    );
}

#[test]
fn the_lights_never_bend_and_jump_past_the_seek_threshold() {
    let mut clock = FollowClock::new(ChaseRules::LIGHTS);
    assert_eq!(
        clock.chase(&show(1, 10.03, true, 1.0), here(1, 10.0, true)),
        Chase::Play { rate: 1.0 }
    );
    assert!(matches!(
        clock.chase(&show(1, 10.05, true, 1.0), here(1, 10.0, true)),
        Chase::Jump { .. }
    ));
}

#[test]
fn a_chaser_opens_the_song_then_seeks_plays_and_bends_its_rate_no_oftener_than_it_lands() {
    let mut chaser = Chaser::new(ChaseRules::AUDIO);
    let at = |seconds| show(2, seconds, true, 1.0);
    // Another song: asked for, once while it opens.
    assert_eq!(chaser.moves(&at(10.0), here(1, 0.0, false), 0.0), vec![Move::GoToSong { entry: 2 }]);
    assert_eq!(chaser.moves(&at(10.0), here(1, 0.0, false), 100.0), vec![]);
    // On it, stopped and far out: seek, play.
    assert_eq!(
        chaser.moves(&at(10.0), here(2, 0.0, false), 3_000.0),
        vec![Move::Seek { seconds: 10.0 }, Move::Play]
    );
    // Playing, 20 ms behind: a bend (4 %, held to 1 %), then none sooner than 50 ms.
    assert_eq!(
        chaser.moves(&at(20.02), here(2, 20.0, true), 3_100.0),
        vec![Move::Rate { rate: 1.01 }]
    );
    assert_eq!(chaser.moves(&at(20.03), here(2, 20.0, true), 3_120.0), vec![], "1 % already");
    // Caught up: back to the show's rate, once the gap is past.
    assert_eq!(
        chaser.moves(&at(21.0), here(2, 21.0, true), 3_200.0),
        vec![Move::Rate { rate: 1.0 }]
    );
    assert_eq!(chaser.moves(&at(21.5), here(2, 21.5, true), 3_300.0), vec![], "on it: nothing");
}

/// A rate set by hand, or by a song's opening, would leave it drifting out
/// and jumping back for good.
#[test]
fn a_rate_set_on_the_engine_by_hand_is_put_back() {
    let mut chaser = Chaser::new(ChaseRules::AUDIO);
    let show = show(2, 20.0, true, 1.0);
    chaser.plays_at(1.0);
    assert_eq!(chaser.moves(&show, here(2, 20.0, true), 0.0), vec![]);
    chaser.plays_at(0.5);
    assert_eq!(chaser.moves(&show, here(2, 20.0, true), 100.0), vec![Move::Rate { rate: 1.0 }]);
}

/// Its set here lacks the song Session went to: what played stops, it
/// never goes on under another song.
#[test]
fn a_song_that_is_not_here_leaves_silence_not_the_song_before() {
    let mut chaser = Chaser::new(ChaseRules::LIGHTS);
    let gone_to = show(2, 10.0, true, 1.0);
    assert_eq!(chaser.moves(&gone_to, here(1, 60.0, true), 0.0), vec![Move::GoToSong { entry: 2 }]);
    assert_eq!(chaser.moves(&gone_to, here(1, 60.1, true), 100.0), vec![], "it may still open");
    assert_eq!(chaser.moves(&gone_to, here(1, 60.5, true), SONG_REFUSED_MS), vec![Move::Stop]);
    assert_eq!(chaser.moves(&gone_to, here(1, 60.5, false), 600.0), vec![]);
    // Asked for again: its files may have come.
    assert_eq!(
        chaser.moves(&gone_to, here(1, 60.5, false), SONG_AGAIN_MS),
        vec![Move::GoToSong { entry: 2 }]
    );
    // Opened, left, and gone back to much later: asked for as if new.
    chaser.moves(&gone_to, here(2, 10.0, true), 5_000.0);
    assert_eq!(
        chaser.moves(&gone_to, here(3, 1.0, true), 60_000.0),
        vec![Move::GoToSong { entry: 2 }]
    );
}

#[test]
fn a_song_just_opened_is_put_in_time_at_once() {
    let mut chaser = Chaser::new(ChaseRules::AUDIO);
    chaser.moves(&show(2, 0.0, true, 1.0), here(1, 60.0, true), 0.0);
    // Playing 100 ms late: too near to jump on a song it was in already.
    assert_eq!(
        chaser.moves(&show(2, 0.2, true, 1.0), here(2, 0.1, true), 200.0),
        vec![Move::Seek { seconds: 0.2 }]
    );
    assert_eq!(
        chaser.moves(&show(2, 0.5, true, 1.0), here(2, 0.4, true), 500.0),
        vec![Move::Rate { rate: 1.01 }]
    );
}

/// The one a moment ahead turns back first: they're a moment apart still.
#[test]
fn going_round_a_section_neither_jumps_as_the_other_turns_back() {
    let mut clock = FollowClock::new(ChaseRules::LIGHTS);
    let round = |seconds| Followed {
        looping: Some((10.0, 20.0)),
        ..show(2, seconds, true, 1.0)
    };
    assert_eq!(clock.chase(&round(19.99), here(2, 10.01, true)), Chase::Play { rate: 1.0 });
    assert_eq!(clock.chase(&round(10.01), here(2, 19.99, true)), Chase::Play { rate: 1.0 });
    assert!(matches!(clock.chase(&round(12.0), here(2, 19.0, true)), Chase::Jump { .. }));
}

/// Session stopped in a song that isn't here: the one before stops too.
#[test]
fn a_show_stopped_in_another_song_stops_what_plays_here() {
    let mut chaser = Chaser::new(ChaseRules::LIGHTS);
    assert_eq!(
        chaser.moves(&show(2, 10.0, false, 1.0), here(1, 60.0, true), 0.0),
        vec![Move::GoToSong { entry: 2 }, Move::Stop]
    );
}

#[test]
fn the_second_chorus_is_the_second() {
    let span = |name: &str, start: f64| Span {
        start,
        end: start + 10.0,
        name: name.into(),
    };
    let spans = [span("Chorus", 0.0), span("Verse", 10.0), span("chorus ", 20.0)];
    let nth = |seconds| crate::nth_at(&spans, seconds);
    assert_eq!((nth(1.0), nth(11.0), nth(21.0), nth(31.0)), (Some(1), Some(1), Some(2), None));
}
