extern crate std;
use std::{vec, vec::Vec};

use track::{Track, TrackAction};

use super::{RoutingAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

fn s(n: u64) -> SendId {
    SendId(n)
}

/// Drums (1) is a folder holding kick (2) and snare (3); a reverb return
/// (4) and a mix bus (5) on their own.
fn tracks() -> Tracks {
    let in_drums = |n, name| Track {
        parent: Some(t(1)),
        ..Track::new(t(n), name)
    };
    Tracks::from_tracks([
        Track::new(t(1), "Drums"),
        in_drums(2, "Kick"),
        in_drums(3, "Snare"),
        Track::new(t(4), "Verb"),
        Track::new(t(5), "Mix bus"),
    ])
}

/// The snare sends to the verb (10), the verb to the mix bus (11), the
/// kick to hardware outs 3/4 (12); the mix bus's parent send is off.
fn routing() -> Routing {
    Routing::from_parts(
        [
            Send::to_track(s(10), t(3), t(4)),
            Send::to_track(s(11), t(4), t(5)),
            Send::to_hardware(s(12), t(2)),
        ],
        [t(5)],
        &tracks(),
    )
}

fn apply(action: RoutingAction) -> Result<Routing, RoutingError> {
    routing().apply(&tracks(), &action)
}

fn ids(routing: &Routing) -> Vec<u64> {
    routing.sends().iter().map(|send| send.id.0).collect()
}

/// Of a track's sends one is its output: the one made as it, and only
/// without one, one that could be.
#[test]
fn one_send_is_the_way_out() {
    let marked = Send {
        output: Some(true),
        gain: 0.5,
        ..Send::to_track(s(3), t(3), t(5))
    };
    let unsaid = Send::to_track(s(1), t(3), t(4));
    let quiet = Send {
        gain: 0.3,
        ..unsaid.clone()
    };
    let loud = Send {
        id: s(2),
        ..unsaid.clone()
    };
    let way = |sends: &[Send]| way_out(sends).map(|send| send.id.0);
    assert_eq!(way(&[unsaid.clone(), marked]), Some(3));
    assert_eq!(way(&[quiet.clone(), loud]), Some(2), "as loud as the track is");
    assert_eq!(way(&[quiet]), Some(1));
    let muted = Send {
        muted: true,
        ..unsaid.clone()
    };
    let early = Send {
        tap: Tap::PreFader,
        ..unsaid.clone()
    };
    let key = Destination::Track {
        track: t(4),
        channels: Channels { start: 2, count: 2 },
    };
    let key = Send { to: key, ..unsaid.clone() };
    assert_eq!(way(&[muted, early, key, unsaid.beside()]), None);
}

#[test]
fn receives_and_feeds_follow_the_graph() {
    let routing = routing();
    let into_verb: Vec<u64> = routing.receives(t(4)).map(|send| send.id.0).collect();
    assert_eq!(into_verb, [10]);
    assert!(routing.feeds(&tracks(), t(3), t(5)), "snare → verb → mix bus");
    assert!(routing.feeds(&tracks(), t(2), t(1)), "kick → its folder");
    assert!(!routing.feeds(&tracks(), t(5), t(3)));
    assert!(!routing.parent_send(t(5)) && routing.parent_send(t(4)));
}

#[test]
fn add_send_to_a_track_or_to_hardware() {
    let added = apply(AddSend {
        send: Send::to_track(s(13), t(1), t(4)),
    })
    .unwrap();
    assert_eq!(ids(&added), [10, 11, 12, 13]);
    let out = apply(AddSend {
        send: Send::to_hardware(s(13), t(5)),
    })
    .unwrap();
    assert_eq!(out.send(s(13)).unwrap().to, Destination::Hardware { outputs: Channels::STEREO });
}

#[test]
fn add_send_is_refused_when_it_would_feed_back() {
    // The mix bus reaches back to the snare's verb.
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(13), t(5), t(3)),
        }),
        Err(RoutingError::Feedback { from: t(5), to: t(3) })
    );
    // A folder into a track inside it: the child already feeds the folder.
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(13), t(1), t(2)),
        }),
        Err(RoutingError::Feedback { from: t(1), to: t(2) })
    );
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(13), t(4), t(4)),
        }),
        Err(RoutingError::Feedback { from: t(4), to: t(4) })
    );
    // Muted sends still count: unmuting must never close a loop.
    let muted = apply(SetSendMute { id: s(11), muted: true }).unwrap();
    assert_eq!(
        muted.apply(
            &tracks(),
            &AddSend {
                send: Send::to_track(s(13), t(5), t(4))
            }
        ),
        Err(RoutingError::Feedback { from: t(5), to: t(4) })
    );
}

#[test]
fn add_send_is_refused_for_a_taken_id_a_missing_track_or_bad_values() {
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(10), t(1), t(4)),
        }),
        Err(RoutingError::SendExists { id: s(10) })
    );
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(13), t(9), t(4)),
        }),
        Err(RoutingError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(
        apply(AddSend {
            send: Send::to_track(s(13), t(1), t(9)),
        }),
        Err(RoutingError::NoSuchTrack { id: t(9) })
    );
    let loud = Send {
        gain: 5.0,
        ..Send::to_track(s(13), t(1), t(4))
    };
    assert_eq!(apply(AddSend { send: loud }), Err(RoutingError::GainOutOfRange { gain: 5.0 }));
    let past_the_end = Send {
        audio: Some(Channels { start: 127, count: 2 }),
        ..Send::to_track(s(13), t(1), t(4))
    };
    assert_eq!(
        apply(AddSend { send: past_the_end }),
        Err(RoutingError::BadChannels {
            channels: Channels { start: 127, count: 2 }
        })
    );
}

#[test]
fn a_send_is_rerouted_with_its_settings_or_refused_where_it_would_feed_back() {
    let louder = apply(SetSendLevel { id: s(10), gain: 0.5 }).unwrap();
    let rerouted = louder
        .apply(
            &tracks(),
            &SetSendRoute {
                id: s(10),
                from: t(2),
                to: Destination::Track {
                    track: t(5),
                    channels: Channels::STEREO,
                },
            },
        )
        .unwrap();
    let send = rerouted.send(s(10)).unwrap();
    assert_eq!(
        (send.from, send.to_track_id(), send.gain),
        (t(2), Some(t(5)), 0.5),
        "the level kept"
    );
    assert_eq!(ids(&rerouted), [10, 11, 12]);
    let to_hardware = apply(SetSendRoute {
        id: s(11),
        from: t(4),
        to: Destination::Hardware { outputs: Channels::STEREO },
    })
    .unwrap();
    assert_eq!(to_hardware.send(s(11)).unwrap().to_track_id(), None);
    // The mix bus back into the snare's verb chain: a loop.
    assert_eq!(
        apply(SetSendRoute {
            id: s(12),
            from: t(5),
            to: Destination::Track {
                track: t(3),
                channels: Channels::STEREO
            }
        }),
        Err(RoutingError::Feedback { from: t(5), to: t(3) })
    );
    // Rerouting a send never trips over itself.
    assert!(
        apply(SetSendRoute {
            id: s(11),
            from: t(4),
            to: Destination::Track {
                track: t(5),
                channels: Channels::STEREO
            }
        })
        .is_ok()
    );
    assert_eq!(
        apply(SetSendRoute {
            id: s(99),
            from: t(1),
            to: Destination::Hardware { outputs: Channels::STEREO }
        }),
        Err(RoutingError::NoSuchSend { id: s(99) })
    );
    assert_eq!(
        apply(SetSendRoute {
            id: s(10),
            from: t(9),
            to: Destination::Hardware { outputs: Channels::STEREO }
        }),
        Err(RoutingError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn remove_send() {
    assert_eq!(ids(&apply(RemoveSend { id: s(11) }).unwrap()), [10, 12]);
    assert_eq!(apply(RemoveSend { id: s(99) }), Err(RoutingError::NoSuchSend { id: s(99) }));
}

#[test]
fn set_level_and_pan() {
    assert_eq!(apply(SetSendLevel { id: s(10), gain: 0.5 }).unwrap().send(s(10)).unwrap().gain, 0.5);
    assert_eq!(
        apply(SetSendLevel { id: s(10), gain: -1.0 }),
        Err(RoutingError::GainOutOfRange { gain: -1.0 })
    );
    assert_eq!(
        apply(SetSendLevel { id: s(99), gain: 1.0 }),
        Err(RoutingError::NoSuchSend { id: s(99) })
    );
    assert_eq!(apply(SetSendPan { id: s(10), pan: -0.5 }).unwrap().send(s(10)).unwrap().pan, -0.5);
    assert_eq!(
        apply(SetSendPan { id: s(10), pan: 1.5 }),
        Err(RoutingError::PanOutOfRange { pan: 1.5 })
    );
    assert_eq!(
        apply(SetSendPan { id: s(99), pan: 0.0 }),
        Err(RoutingError::NoSuchSend { id: s(99) })
    );
}

#[test]
fn set_mute_mono_polarity_and_tap() {
    let send = |action| apply(action).unwrap().send(s(10)).unwrap().clone();
    assert!(send(SetSendMute { id: s(10), muted: true }).muted);
    assert!(send(SetSendMono { id: s(10), mono: true }).mono);
    assert!(send(SetSendPolarity { id: s(10), inverted: true }).inverted);
    assert_eq!(send(SetSendOutput { id: s(10), output: true }).output, Some(true));
    let said: Vec<_> = [
        (None, None),
        (Some(true), None),
        (Some(false), None),
        (None, Some(false)),
        (Some(true), Some(true)),
    ]
    .into_iter()
    .map(|(now, wanted)| said_output(now, wanted))
    .collect();
    assert_eq!(said, [None, Some(false), None, Some(false), None]);
    assert_eq!(
        send(SetSendTap {
            id: s(10),
            tap: Tap::PreFx
        })
        .tap,
        Tap::PreFx
    );
    for action in [
        SetSendMute { id: s(99), muted: true },
        SetSendMono { id: s(99), mono: true },
        SetSendPolarity { id: s(99), inverted: true },
        SetSendTap {
            id: s(99),
            tap: Tap::PreFader,
        },
        SetSendOutput { id: s(99), output: true },
    ] {
        assert_eq!(apply(action.clone()), Err(RoutingError::NoSuchSend { id: s(99) }), "{action:?}");
    }
}

#[test]
fn set_channels_takes_and_lands_on_others() {
    // The plan's check: a send from channels 3/4 lands on 1/2.
    let three_four = Channels { start: 2, count: 2 };
    let mapped = apply(SetSendChannels {
        id: s(10),
        audio: Some(three_four),
        to: Some(Channels::STEREO),
    })
    .unwrap();
    let send = mapped.send(s(10)).unwrap();
    assert_eq!(send.audio, Some(three_four));
    assert_eq!(
        send.to,
        Destination::Track {
            track: t(4),
            channels: Channels::STEREO
        }
    );
    let midi_only = apply(SetSendChannels {
        id: s(10),
        audio: None,
        to: None,
    })
    .unwrap();
    assert_eq!(midi_only.send(s(10)).unwrap().audio, None);
    assert_eq!(
        apply(SetSendChannels {
            id: s(12),
            audio: Some(Channels::STEREO),
            to: Some(Channels { start: 0, count: 0 }),
        }),
        Err(RoutingError::BadChannels {
            channels: Channels { start: 0, count: 0 }
        })
    );
    assert_eq!(
        apply(SetSendChannels {
            id: s(99),
            audio: None,
            to: None
        }),
        Err(RoutingError::NoSuchSend { id: s(99) })
    );
}

#[test]
fn set_midi_carries_and_remaps_a_channel() {
    let midi = Some(MidiRoute {
        from_channel: Some(10),
        to_channel: Some(1),
    });
    assert_eq!(apply(SetSendMidi { id: s(10), midi }).unwrap().send(s(10)).unwrap().midi, midi);
    let bad = MidiRoute {
        from_channel: Some(17),
        to_channel: None,
    };
    assert_eq!(
        apply(SetSendMidi {
            id: s(10),
            midi: Some(bad)
        }),
        Err(RoutingError::BadMidiChannel { midi: bad })
    );
    assert_eq!(
        apply(SetSendMidi { id: s(99), midi: None }),
        Err(RoutingError::NoSuchSend { id: s(99) })
    );
}

#[test]
fn a_folder_may_send_to_a_child_whose_parent_send_is_off_and_that_child_stays_off() {
    let off = apply(SetParentSend { track: t(2), on: false }).unwrap();
    let into_kick = off
        .apply(
            &tracks(),
            &AddSend {
                send: Send::to_track(s(13), t(1), t(2)),
            },
        )
        .expect("the kick doesn't feed its folder: no loop");
    assert_eq!(
        into_kick.apply(&tracks(), &SetParentSend { track: t(2), on: true }),
        Err(RoutingError::Feedback { from: t(1), to: t(2) })
    );
}

#[test]
fn set_parent_send_on_and_off() {
    assert!(apply(SetParentSend { track: t(5), on: true }).unwrap().parent_send(t(5)));
    let off = apply(SetParentSend { track: t(2), on: false }).unwrap();
    assert_eq!(off.parent_send_off(), [t(2), t(5)], "by id");
    assert_eq!(
        apply(SetParentSend { track: t(9), on: false }),
        Err(RoutingError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn check_refuses_a_folder_move_that_closes_a_loop() {
    // The verb sends to the mix bus. The verb inside the bus is fine; the
    // bus inside the verb would make the verb feed itself.
    let moved = tracks()
        .apply(&TrackAction::MoveTrack {
            id: t(4),
            to: 4,
            parent: Some(t(5)),
        })
        .unwrap();
    assert_eq!(routing().check(&moved), Ok(()), "the verb inside the bus it feeds is no loop");
    let looped = tracks()
        .apply(&TrackAction::MoveTrack {
            id: t(5),
            to: 4,
            parent: Some(t(4)),
        })
        .unwrap();
    assert_eq!(
        routing().check(&looped),
        Ok(()),
        "the bus's parent send is off: it doesn't feed the verb"
    );
    let on = apply(SetParentSend { track: t(5), on: true }).unwrap();
    assert_eq!(on.check(&looped), Err(RoutingError::Feedback { from: t(4), to: t(5) }));
}

#[test]
fn without_a_track_its_sends_and_receives_go() {
    let without = routing().without_track(t(4));
    assert_eq!((ids(&without), without.parent_send_off()), (vec![12], &[t(5)][..]));
}

#[test]
fn from_parts_drops_what_cant_be_played() {
    let routing = Routing::from_parts(
        [
            Send::to_track(s(1), t(3), t(4)),
            Send::to_track(s(1), t(3), t(5)),
            Send::to_track(s(2), t(4), t(3)),
            Send::to_track(s(3), t(9), t(3)),
        ],
        [t(9), t(2), t(2)],
        &tracks(),
    );
    assert_eq!((ids(&routing), routing.parent_send_off()), (vec![1], &[t(2)][..]));
}

/// The plan's invariant: whatever sends anyone asks for, in any order,
/// the graph of what's kept never loops.
#[test]
fn the_graph_stays_acyclic_whatever_is_added() {
    let tracks = tracks();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..200 {
        let mut routing = Routing::default();
        for n in 0..12 {
            let (from, to) = (t(next() % 5 + 1), t(next() % 5 + 1));
            let _refused_or_not = routing
                .apply(
                    &tracks,
                    &AddSend {
                        send: Send::to_track(s(n), from, to),
                    },
                )
                .map(|kept| routing = kept);
        }
        // No track reaches itself through one step out and back.
        for track in tracks.all() {
            let onward: Vec<TrackId> = routing
                .sends_from(track.id)
                .filter_map(Send::to_track_id)
                .chain(track.parent)
                .collect();
            for step in onward {
                assert!(!routing.feeds(&tracks, step, track.id), "{:?} loops back to {:?}", step, track.id);
            }
        }
        assert_eq!(routing.check(&tracks), Ok(()));
    }
}

#[test]
fn json_round_trips_and_reads_defaults() {
    let json = serde_json::to_string(&routing()).unwrap();
    assert_eq!(serde_json::from_str::<Routing>(&json).unwrap(), routing());
    let send: Send =
        serde_json::from_str(r#"{"id": 1, "from": 2, "to": {"track": {"track": 4, "channels": {"start": 0, "count": 2}}}}"#).unwrap();
    assert_eq!(send, Send::to_track(s(1), t(2), t(4)));
    let action: RoutingAction = serde_json::from_str(r#"{"action": "set_send_level", "id": 3, "gain": 0.5}"#).unwrap();
    assert_eq!(action, SetSendLevel { id: s(3), gain: 0.5 });
    assert_eq!(
        [Tap::PostFader, Tap::PreFx, Tap::PreFader]
            .iter()
            .map(|tap| Tap::from_reaper(tap.to_reaper()))
            .collect::<Vec<_>>(),
        [Tap::PostFader, Tap::PreFx, Tap::PreFader]
    );
}

/// Outputs 3 and 4 are the players', and the verb (4) is theirs alone.
fn ears() -> Routing {
    let theirs = Channels { start: 2, count: 2 };
    let actions = [
        SetOutputAudience {
            outputs: theirs,
            audience: Audience::Ears,
        },
        SetSendRoute {
            id: s(11),
            from: t(4),
            to: Destination::Hardware { outputs: theirs },
        },
        SetParentSend { track: t(4), on: false },
        SetEarsOnly { track: t(4), on: true },
    ];
    actions
        .iter()
        .fold(routing(), |routing, action| routing.apply(&tracks(), action).unwrap())
}

fn leaks(outputs: Option<Channels>) -> Result<Routing, RoutingError> {
    Err(RoutingError::WouldReachHouse { track: t(4), outputs })
}

#[test]
fn a_track_that_reaches_the_house_cannot_be_for_the_players_alone() {
    assert_eq!(apply(SetEarsOnly { track: t(4), on: true }), leaks(None));
    let cut = apply(SetParentSend { track: t(4), on: false }).unwrap();
    // Its send's bus goes nowhere: it may.
    assert!(cut.apply(&tracks(), &SetEarsOnly { track: t(4), on: true }).is_ok());
    assert_eq!(
        apply(SetEarsOnly { track: t(99), on: true }),
        Err(RoutingError::NoSuchTrack { id: t(99) })
    );
}

#[test]
fn whatever_would_bring_the_players_track_to_the_house_is_refused() {
    let try_it = |action: RoutingAction| ears().apply(&tracks(), &action);
    assert_eq!(try_it(SetParentSend { track: t(4), on: true }), leaks(None));
    let house = Channels { start: 0, count: 2 };
    assert_eq!(
        try_it(AddSend {
            send: Send::to_hardware(s(20), t(4))
        }),
        leaks(Some(house))
    );
    // Muted it could be unmuted; through another track is a way too.
    let muted = Send {
        muted: true,
        ..Send::to_track(s(20), t(4), t(2))
    };
    assert_eq!(try_it(AddSend { send: muted }), leaks(Some(house)));
    assert_eq!(
        try_it(SetSendRoute {
            id: s(11),
            from: t(4),
            to: Destination::Hardware { outputs: house }
        }),
        leaks(Some(house))
    );
    let half = Channels { start: 3, count: 2 };
    assert_eq!(
        try_it(SetSendChannels {
            id: s(11),
            audio: Some(Channels::STEREO),
            to: Some(half)
        }),
        leaks(Some(half)),
        "one of the two is the house's"
    );
    assert_eq!(
        try_it(SetOutputAudience {
            outputs: Channels { start: 2, count: 1 },
            audience: Audience::House
        }),
        leaks(Some(Channels { start: 2, count: 2 }))
    );
    // Not theirs alone any more, all of it may.
    let open = try_it(SetEarsOnly { track: t(4), on: false }).unwrap();
    assert!(open.apply(&tracks(), &SetParentSend { track: t(4), on: true }).is_ok());
}

#[test]
fn moving_the_players_track_into_a_folder_the_house_hears_is_refused() {
    let into = |parent| {
        Tracks::from_tracks(tracks().all().iter().map(|track| Track {
            parent: if track.id == t(4) { parent } else { track.parent },
            ..track.clone()
        }))
    };
    let open = ears().apply(&tracks(), &RemoveSend { id: s(11) }).unwrap();
    assert_eq!(open.check(&into(Some(t(1)))), Ok(()), "its parent send is off");
    let folder = Routing::default().with_ears(
        Ears {
            tracks: vec![t(4)],
            outputs: vec![],
        },
        &Tracks::from_tracks([Track::new(t(4), "Click")]),
    );
    assert_eq!(folder.reaches_house(&into(None)), None);
    assert!(!folder.parent_send(t(4)), "read with a way to the house, it's cut");
}

#[test]
fn outputs_are_given_and_taken_back_a_part_at_a_time() {
    let give = |routing: Routing, start, count, audience| {
        routing
            .apply(
                &tracks(),
                &SetOutputAudience {
                    outputs: Channels { start, count },
                    audience,
                },
            )
            .unwrap()
    };
    let runs = |routing: &Routing| -> Vec<(u32, u32)> { routing.ears().outputs.iter().map(|run| (run.start, run.count)).collect() };
    let theirs = give(Routing::default(), 2, 4, Audience::Ears);
    assert_eq!(theirs.ears().audience(Channels { start: 3, count: 2 }), Audience::Ears);
    assert_eq!(theirs.ears().audience(Channels { start: 0, count: 2 }), Audience::House);
    let split = give(theirs, 3, 1, Audience::House);
    assert_eq!(runs(&split), [(2, 1), (4, 2)]);
    let whole = give(split, 3, 1, Audience::Ears);
    assert_eq!(whole.ears().audience(Channels { start: 2, count: 4 }), Audience::Ears);
    assert!(give(whole, 0, 8, Audience::House).is_empty());
}

/// Random edits: after every one that's allowed, the players' track has no
/// way to the house.
#[test]
fn no_run_of_edits_reaches_the_house() {
    for seed in 1..=40_u64 {
        let mut dice = seed;
        let mut roll = |sides: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) % sides
        };
        let mut now = ears();
        for n in 0..60 {
            let track = t(1 + roll(5));
            let outputs = Channels {
                start: roll(6) as u32,
                count: 1 + roll(3) as u32,
            };
            let to = if roll(2) == 0 {
                Destination::Hardware { outputs }
            } else {
                Destination::Track {
                    track: t(1 + roll(5)),
                    channels: Channels::STEREO,
                }
            };
            let action = match roll(6) {
                0 => AddSend {
                    send: Send::new(s(100 + n), track, to),
                },
                1 => SetSendRoute {
                    id: s(10 + roll(3)),
                    from: track,
                    to,
                },
                2 => SetParentSend { track, on: roll(2) == 0 },
                3 => SetOutputAudience {
                    outputs,
                    audience: if roll(2) == 0 { Audience::House } else { Audience::Ears },
                },
                4 => SetEarsOnly { track, on: roll(3) > 0 },
                _ => RemoveSend { id: s(100 + roll(60)) },
            };
            if let Ok(next) = now.apply(&tracks(), &action) {
                assert_eq!(next.reaches_house(&tracks()), None, "seed {seed}, after {action:?}");
                now = next;
            }
        }
    }
}
