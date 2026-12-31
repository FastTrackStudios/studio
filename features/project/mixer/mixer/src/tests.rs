extern crate std;
use std::string::String;
use std::vec::Vec;

use routing::{RoutingAction, Send, SendId};
use track::Track;

use super::{MixerAction::*, *};

fn t(n: u64) -> TrackId {
    TrackId(n)
}

/// Drums (1) holds kick (2) and snare (3); bass (4) on its own; a mix
/// bus (5) the bass sends to, with the bass's parent send off.
fn tracks() -> Tracks {
    let in_drums = |n| Track {
        parent: Some(t(1)),
        ..Track::new(t(n), "t")
    };
    Tracks::from_tracks([
        Track::new(t(1), "Drums"),
        in_drums(2),
        in_drums(3),
        Track::new(t(4), "Bass"),
        Track::new(t(5), "Bus"),
    ])
}

fn routing() -> Routing {
    let routing = Routing::from_parts([Send::to_track(SendId(1), t(4), t(5))], [t(4)], &tracks());
    assert_eq!(routing.sends().len(), 1);
    routing
}

fn apply(mixer: &Mixer, action: MixerAction) -> Result<Mixer, MixerError> {
    mixer.apply(&tracks(), &action)
}

fn after(action: MixerAction) -> Mixer {
    apply(&Mixer::default(), action).expect("allowed")
}

#[test]
fn a_track_with_no_strip_has_the_default() {
    assert_eq!(Mixer::default().strip(t(2)), Strip::default());
    assert_eq!(Mixer::default().mix(&tracks(), &routing(), t(2)), Mix::UNITY);
    assert_eq!(Mixer::default().mix(&tracks(), &routing(), t(9)), Mix::SILENT, "no such track");
}

/// The plan's pan-law check: a mono source hard left, centred and hard
/// right gives the gains of the law (stereo balance, 0 dB at the centre).
#[test]
fn the_pan_law_is_a_zero_db_balance() {
    assert_eq!(balance(-1.0), (1.0, 0.0));
    assert_eq!(balance(0.0), (1.0, 1.0));
    assert_eq!(balance(1.0), (0.0, 1.0));
    assert_eq!(balance(0.5), (0.5, 1.0));
    assert_eq!(balance(f64::NAN), (1.0, 1.0));
    assert_eq!(Mix::of(0.5, -0.5), Mix { left: 0.5, right: 0.25 });
}

#[test]
fn set_volume_and_pan_on_a_track_or_the_master() {
    let louder = after(SetVolume {
        id: t(2).into(),
        gain: 2.0,
    });
    assert_eq!(louder.strip(t(2)).gain, 2.0);
    assert_eq!(louder.mix(&tracks(), &routing(), t(2)), Mix { left: 2.0, right: 2.0 });
    let master = after(SetVolume {
        id: StripId::MASTER,
        gain: 0.5,
    });
    assert_eq!(master.master_mix(), Mix { left: 0.5, right: 0.5 });
    let panned = after(SetPan { id: t(3).into(), pan: 1.0 });
    assert_eq!(panned.mix(&tracks(), &routing(), t(3)), Mix { left: 0.0, right: 1.0 });
    let master_pan = after(SetPan {
        id: StripId::MASTER,
        pan: -1.0,
    });
    assert_eq!(master_pan.master_mix(), Mix { left: 1.0, right: 0.0 });
}

#[test]
fn volume_and_pan_are_refused_out_of_range_or_for_a_missing_track() {
    let mixer = Mixer::default();
    assert_eq!(
        apply(
            &mixer,
            SetVolume {
                id: t(2).into(),
                gain: 4.5
            }
        ),
        Err(MixerError::GainOutOfRange { gain: 4.5 })
    );
    assert_eq!(
        apply(
            &mixer,
            SetVolume {
                id: t(9).into(),
                gain: 1.0
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(
        apply(
            &mixer,
            SetPan {
                id: t(2).into(),
                pan: -1.5
            }
        ),
        Err(MixerError::PanOutOfRange { pan: -1.5 })
    );
    assert_eq!(
        apply(&mixer, SetPan { id: t(9).into(), pan: 0.0 }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn mute_silences_a_strip() {
    let muted = after(SetMute {
        id: t(2).into(),
        muted: true,
    });
    assert_eq!(muted.mix(&tracks(), &routing(), t(2)), Mix::SILENT);
    assert_eq!(muted.mix(&tracks(), &routing(), t(3)), Mix::UNITY);
    assert_eq!(
        after(SetMute {
            id: StripId::MASTER,
            muted: true
        })
        .master_mix(),
        Mix::SILENT
    );
    assert_eq!(
        apply(
            &Mixer::default(),
            SetMute {
                id: t(9).into(),
                muted: true
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

/// REAPER 7.86, measured: a muted folder silences what's inside at any
/// depth, its sends to tracks outside too (they pass `Off`, not just
/// nothing through the folder).
#[test]
fn a_muted_folder_silences_everything_inside() {
    let mut inside = Track::new(t(3), "Inside");
    inside.parent = Some(t(2));
    let mut folder = Track::new(t(2), "Sub");
    folder.parent = Some(t(1));
    let tracks = Tracks::from_tracks([Track::new(t(1), "Folder"), folder, inside, Track::new(t(4), "Outside")]);
    let muted = Mixer::default()
        .apply(
            &tracks,
            &MixerAction::SetMute {
                id: StripId::Track(t(1)),
                muted: true,
            },
        )
        .unwrap();
    let passes = |mixer: &Mixer| [2, 3, 4].map(|n| mixer.pass(&tracks, &Routing::default(), t(n)));
    assert_eq!(passes(&muted), [Pass::Off, Pass::Off, Pass::On]);
    assert_eq!(
        muted.passes(&tracks, &Routing::default()),
        Some(vec![Pass::On, Pass::Off, Pass::Off, Pass::On]),
        "the folder's own mute is its strip's"
    );
    assert!(!muted.strip(t(3)).muted, "the track's own switch stays as it was");
    let soloed = muted.apply(&tracks, &MixerAction::SetSolo { id: t(3), soloed: true }).unwrap();
    assert_eq!(soloed.pass(&tracks, &Routing::default(), t(3)), Pass::Off);
    let open = muted
        .apply(
            &tracks,
            &MixerAction::SetMute {
                id: StripId::Track(t(1)),
                muted: false,
            },
        )
        .unwrap();
    assert_eq!(open.passes(&tracks, &Routing::default()), None);
}

#[test]
fn polarity_turns_the_mix_over() {
    let flipped = after(SetPolarity {
        id: t(2).into(),
        inverted: true,
    });
    assert!(flipped.strip(t(2)).inverted);
    assert_eq!(flipped.mix(&tracks(), &routing(), t(2)), Mix { left: -1.0, right: -1.0 });
    assert_eq!(
        apply(
            &Mixer::default(),
            SetPolarity {
                id: t(9).into(),
                inverted: true
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn solo_plays_whats_soloed_and_its_way_to_the_master() {
    let soloed = after(SetSolo { id: t(2), soloed: true });
    let (tracks, routing) = (tracks(), routing());
    let pass = |n| soloed.pass(&tracks, &routing, t(n));
    assert_eq!(
        [pass(1), pass(2), pass(3), pass(4), pass(5)],
        [Pass::On, Pass::On, Pass::Off, Pass::Off, Pass::Off]
    );
    assert_eq!(soloed.mix(&tracks, &routing, t(3)), Mix::SILENT);
    assert_eq!(soloed.mix(&tracks, &routing, t(1)), Mix::UNITY, "the folder carries it");
    assert_eq!(
        apply(&Mixer::default(), SetSolo { id: t(9), soloed: true }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn a_soloed_bus_hears_what_sends_to_it() {
    let soloed = after(SetSolo { id: t(5), soloed: true });
    let (tracks, routing) = (tracks(), routing());
    assert_eq!(soloed.pass(&tracks, &routing, t(4)), Pass::Feed);
    assert_eq!(soloed.mix(&tracks, &routing, t(4)), Mix::UNITY, "its fader feeds the send");
    let muted_send = routing
        .apply(
            &tracks,
            &RoutingAction::SetSendMute {
                id: SendId(1),
                muted: true,
            },
        )
        .unwrap();
    assert_eq!(soloed.pass(&tracks, &muted_send, t(4)), Pass::Off, "a muted send is no route");
}

#[test]
fn a_soloed_track_with_no_way_out_is_listened_to() {
    let lonely = after(SetSolo { id: t(4), soloed: true });
    let tracks = tracks();
    let nowhere = Routing::from_parts([], [t(4)], &tracks);
    assert_eq!(lonely.pass(&tracks, &nowhere, t(4)), Pass::Monitor);
    assert_eq!(lonely.pass(&tracks, &routing(), t(4)), Pass::On, "its send is its way out");
}

#[test]
fn solo_only_and_clear_solo() {
    let two = apply(&after(SetSolo { id: t(2), soloed: true }), SetSolo { id: t(3), soloed: true }).unwrap();
    let only = apply(&two, SoloOnly { id: t(4) }).unwrap();
    let soloed: Vec<TrackId> = only.strips().filter(|(_, strip)| strip.soloed).map(|(track, _)| track).collect();
    assert_eq!(soloed, [t(4)]);
    assert_eq!(apply(&two, SoloOnly { id: t(9) }), Err(MixerError::NoSuchTrack { id: t(9) }));
    let cleared = apply(&two, ClearSolo).unwrap();
    assert!(!cleared.soloing());
    assert_eq!(cleared, Mixer::default(), "a strip back to the default isn't stored");
}

#[test]
fn mute_all_and_unmute_all() {
    let all = after(MuteAll { muted: true });
    assert!(tracks().all().iter().all(|track| all.strip(track.id).muted));
    assert!(!all.master.muted, "not the master");
    assert_eq!(apply(&all, MuteAll { muted: false }).unwrap(), Mixer::default());
}

/// A folder of a kick and a snare, the singer on an input, a guide and a
/// click: the three that play are armed, one with no input on the first.
#[test]
fn arming_all_leaves_out_folders_and_what_the_band_plays_to() {
    let named = |id, name: &str, parent| track::Track {
        parent,
        ..track::Track::new(t(id), name)
    };
    let tracks = Tracks::from_tracks([
        named(1, "Drums", None),
        named(2, "Kick", Some(t(1))),
        named(3, "Snare", Some(t(1))),
        named(4, "Vocal", None),
        named(5, "Vocal Guide", None),
        named(6, "Click", None),
        track::Track {
            kind: Some(track::TrackKind::Midi),
            ..track::Track::new(t(7), "Keys")
        },
    ]);
    let sung = Input::Audio { channel: 4 };
    let mixer = Mixer::default()
        .apply(
            &tracks,
            &SetInput {
                id: t(4),
                input: Some(sung),
                port: None,
            },
        )
        .unwrap();
    let all = mixer.apply(&tracks, &ArmAll { armed: true }).unwrap();
    let armed: Vec<u64> = tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| all.strip(*id).armed)
        .map(|id| id.0)
        .collect();
    assert_eq!(armed, [2, 3, 4, 7]);
    let input = |id| all.strip(t(id)).input;
    assert_eq!(
        (input(2), input(4), input(7)),
        (Some(Input::Audio { channel: 0 }), Some(sung), None)
    );
    let none = all.apply(&tracks, &ArmAll { armed: false }).unwrap();
    assert!(tracks.all().iter().all(|track| !none.strip(track.id).armed));
    assert_eq!(none.strip(t(4)).input, Some(sung), "inputs stay for the next time");
}

#[test]
fn record_arm_monitoring_and_input() {
    assert!(after(SetRecordArm { id: t(2), armed: true }).strip(t(2)).armed);
    let auto = after(SetMonitoring {
        id: t(2),
        monitoring: Monitoring::Auto,
    });
    assert_eq!(auto.strip(t(2)).monitoring, Monitoring::Auto);
    let input = Some(Input::Audio { channel: 3 });
    assert_eq!(
        after(SetInput {
            id: t(2),
            input,
            port: None
        })
        .strip(t(2))
        .input,
        input
    );
    let mixer = Mixer::default();
    assert_eq!(
        apply(&mixer, SetRecordArm { id: t(9), armed: true }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(
        apply(
            &mixer,
            SetMonitoring {
                id: t(9),
                monitoring: Monitoring::On
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(
        apply(
            &mixer,
            SetInput {
                id: t(9),
                input: None,
                port: None
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    let bad = Input::Midi {
        device: None,
        channel: Some(0),
    };
    assert_eq!(
        apply(
            &mixer,
            SetInput {
                id: t(2),
                input: Some(bad),
                port: None
            }
        ),
        Err(MixerError::BadInput { input: bad })
    );
    // A stereo pair: its left input, the right the next; the last pair
    // REAPER encodes is 1022 and 1023.
    let pair = Some(Input::Stereo { channel: 2 });
    assert_eq!(
        after(SetInput {
            id: t(2),
            input: pair,
            port: None
        })
        .strip(t(2))
        .input,
        pair
    );
    let last = Some(Input::Stereo { channel: 1022 });
    assert_eq!(
        after(SetInput {
            id: t(2),
            input: last,
            port: None
        })
        .strip(t(2))
        .input,
        last
    );
    let past = Input::Stereo { channel: 1023 };
    assert_eq!(
        apply(
            &mixer,
            SetInput {
                id: t(2),
                input: Some(past),
                port: None
            }
        ),
        Err(MixerError::BadInput { input: past })
    );
}

#[test]
fn a_tracks_midi_output() {
    let output = Some(MidiOutput {
        device: 2,
        channel: Some(10),
    });
    assert_eq!(
        after(SetMidiOutput {
            id: t(2),
            output,
            port: None
        })
        .strip(t(2))
        .midi_output,
        output
    );
    let own = Some(MidiOutput { device: 31, channel: None });
    assert_eq!(
        after(SetMidiOutput {
            id: t(2),
            output: own,
            port: None
        })
        .strip(t(2))
        .midi_output,
        own
    );
    let mixer = after(SetMidiOutput {
        id: t(2),
        output,
        port: None,
    });
    assert_eq!(
        apply(
            &mixer,
            SetMidiOutput {
                id: t(2),
                output: None,
                port: None
            }
        )
        .unwrap()
        .strip(t(2))
        .midi_output,
        None
    );
    assert_eq!(
        apply(
            &mixer,
            SetMidiOutput {
                id: t(9),
                output: None,
                port: None
            }
        ),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    for bad in [
        MidiOutput {
            device: 0,
            channel: Some(0),
        },
        MidiOutput {
            device: 0,
            channel: Some(17),
        },
        MidiOutput { device: 32, channel: None },
    ] {
        assert_eq!(
            apply(
                &mixer,
                SetMidiOutput {
                    id: t(2),
                    output: Some(bad),
                    port: None
                }
            ),
            Err(MixerError::BadMidiOutput { output: bad })
        );
    }
}

fn keys() -> MidiPort {
    MidiPort::new("in:Keystation 61", "Keystation 61")
}

fn pads() -> MidiPort {
    MidiPort::new("in:Launchpad", "Launchpad")
}

fn midi(device: u8) -> Option<Input> {
    Some(Input::Midi {
        device: Some(device),
        channel: Some(3),
    })
}

#[test]
fn a_track_keeps_the_midi_port_beside_its_number_until_its_input_is_another() {
    let mixer = after(SetInput {
        id: t(2),
        input: midi(0),
        port: Some(keys()),
    });
    assert_eq!(mixer.strip(t(2)).input, midi(0), "the number stays");
    assert_eq!(mixer.ports(t(2)).input, Some(keys()));
    let muted = apply(
        &mixer,
        SetMute {
            id: t(2).into(),
            muted: true,
        },
    )
    .unwrap();
    assert_eq!(muted.ports(t(2)).input, Some(keys()), "another edit leaves it");
    let output = Some(MidiOutput { device: 1, channel: None });
    let both = apply(
        &mixer,
        SetMidiOutput {
            id: t(2),
            output,
            port: Some(pads()),
        },
    )
    .unwrap();
    assert_eq!(
        both.ports(t(2)),
        &TrackPorts {
            input: Some(keys()),
            output: Some(pads())
        }
    );
    let numbered = apply(
        &both,
        SetInput {
            id: t(2),
            input: midi(1),
            port: None,
        },
    )
    .unwrap();
    assert_eq!(
        numbered.ports(t(2)),
        &TrackPorts {
            input: None,
            output: Some(pads())
        },
        "a number alone is no port's"
    );
    let nowhere = apply(
        &both,
        SetMidiOutput {
            id: t(2),
            output: None,
            port: None,
        },
    )
    .unwrap();
    assert_eq!(nowhere.ports(t(2)).output, None);
    assert_eq!(both.without_track(t(2)).ports(t(2)), &TrackPorts::default(), "gone with its track");
}

/// A port is kept only beside a device's number.
#[test]
fn an_input_that_is_no_device_keeps_no_port() {
    let keyboard = Some(Input::Midi {
        device: Some(VIRTUAL_KEYBOARD),
        channel: None,
    });
    let every = Some(Input::Midi {
        device: None,
        channel: None,
    });
    for input in [keyboard, every, Some(Input::Audio { channel: 0 }), None] {
        assert_eq!(
            after(SetInput {
                id: t(2),
                input,
                port: Some(keys())
            })
            .ports(t(2)),
            &TrackPorts::default(),
            "{input:?}"
        );
    }
    let blank = after(SetInput {
        id: t(2),
        input: midi(0),
        port: Some(MidiPort::default()),
    });
    assert_eq!(blank.ports(t(2)).input, None, "nor one that names nothing");
    let strip = Strip {
        input: midi(0),
        ..Strip::default()
    };
    let ports = TrackPorts {
        input: Some(keys()),
        output: Some(pads()),
    };
    let read =
        Mixer::from_parts(Strip::default(), [(t(2), strip)], &tracks()).with_ports([(t(2), ports.clone()), (t(9), ports)], &tracks());
    assert_eq!(
        read.ports(t(2)),
        &TrackPorts {
            input: Some(keys()),
            output: None
        },
        "a document's too"
    );
    assert_eq!(read.ports(t(9)), &TrackPorts::default(), "for tracks there are");
}

#[test]
fn a_port_is_found_by_its_id_then_its_name_wherever_it_is_listed() {
    let one_order = ListedPorts {
        inputs: vec![keys(), pads()],
        outputs: vec![],
    };
    let other = ListedPorts {
        inputs: vec![pads(), keys()],
        outputs: vec![],
    };
    for listed in [&one_order, &other] {
        assert_eq!(listed.input(0, Some(&keys())), Some(&keys()));
        assert_eq!(listed.input(0, Some(&pads())), Some(&pads()));
        assert!(!listed.misses_input(midi(0), Some(&pads())));
    }
    assert_eq!(other.input(0, None), Some(&pads()), "a number alone is the n-th");
    assert!(other.misses_input(midi(2), None), "past the end, nothing");
    let alone = ListedPorts {
        inputs: vec![keys()],
        outputs: vec![],
    };
    assert_eq!(alone.input(0, Some(&pads())), None, "one that isn't there is never another");
    assert!(alone.misses_input(midi(0), Some(&pads())));
    assert!(
        !alone.misses_input(Some(Input::Audio { channel: 9 }), None),
        "sound isn't MIDI's to miss"
    );
    assert!(alone.misses_output(Some(MidiOutput { device: 0, channel: None }), Some(&pads())));

    // Another system's id for it: its name finds it. Two of the name: the
    // same one, however they're listed.
    let elsewhere = |id: &str| MidiPort::new(id, "Launchpad");
    let (first, second) = (elsewhere("in:Launchpad:MIDI 1"), elsewhere("in:Launchpad:MIDI 1 (2)"));
    assert_eq!(pads().find(&[keys(), first.clone()]), Some(1));
    assert_eq!(pads().find(&[second.clone(), first.clone()]), Some(1));
    assert_eq!(pads().find(&[first.clone(), second.clone()]), Some(0));
    assert_eq!(second.find(&[first, second.clone()]), Some(1), "its id before its name");
    assert_eq!(MidiPort::default().find(&[MidiPort::default()]), None, "no name finds nothing");
}

#[test]
fn a_number_alone_is_given_the_port_listed_there() {
    let listed = ListedPorts {
        inputs: vec![keys(), pads()],
        outputs: vec![pads()],
    };
    let asked = |port| SetInput {
        id: t(2),
        input: midi(1),
        port,
    };
    assert_eq!(listed.named(asked(None)), asked(Some(pads())));
    assert_eq!(
        listed.named(asked(Some(keys()))),
        asked(Some(keys())),
        "one named is what was meant"
    );
    let past = SetInput {
        id: t(2),
        input: midi(7),
        port: None,
    };
    assert_eq!(listed.named(past.clone()), past, "nothing there to name");
    let output = Some(MidiOutput { device: 0, channel: None });
    assert_eq!(
        listed.named(SetMidiOutput {
            id: t(2),
            output,
            port: None
        }),
        SetMidiOutput {
            id: t(2),
            output,
            port: Some(pads())
        }
    );
}

/// An action written before ports were reads as it did.
#[test]
fn an_action_with_no_port_reads_as_a_number_alone() {
    let read: MixerAction =
        serde_json::from_str(r#"{"action": "set_input", "id": 2, "input": {"midi": {"device": 0, "channel": 3}}}"#).unwrap();
    assert_eq!(
        read,
        SetInput {
            id: t(2),
            input: midi(0),
            port: None
        }
    );
    assert_eq!(
        serde_json::to_string(&read).unwrap(),
        r#"{"action":"set_input","id":2,"input":{"midi":{"device":0,"channel":3}}}"#
    );
}

#[test]
fn from_parts_drops_and_tidies() {
    let wild = Strip {
        gain: 9.0,
        pan: f64::NAN,
        armed: true,
        ..Strip::default()
    };
    let mixer = Mixer::from_parts(wild, [(t(2), wild), (t(9), wild)], &tracks());
    assert_eq!((mixer.master.gain, mixer.master.pan, mixer.master.armed), (MAX_GAIN, 0.0, false));
    assert_eq!(mixer.strips().count(), 1);
    assert!(mixer.strip(t(2)).armed);
    assert_eq!(mixer.without_track(t(2)).strips().count(), 0);
}

#[test]
fn a_meter_holds_and_falls() {
    let hit = Levels::default().after_block(0.8, 0.5);
    assert_eq!((hit.peak_left, hit.hold_left, hit.hold_right), (0.8, 0.8, 0.5));
    let quiet = hit.after_block(0.1, 0.0);
    assert_eq!((quiet.peak_left, quiet.hold_left), (0.1, 0.8 * HOLD_DECAY));
    assert!(!quiet.clipped() && Levels::default().after_block(1.2, 0.0).clipped());
}

#[test]
fn json_keeps_step_twos_words() {
    let action: MixerAction = serde_json::from_str(r#"{"action": "set_volume", "id": 3, "gain": 0.5}"#).unwrap();
    assert_eq!(
        action,
        SetVolume {
            id: t(3).into(),
            gain: 0.5
        }
    );
    let master: MixerAction = serde_json::from_str(r#"{"action": "set_mute", "id": "master", "muted": true}"#).unwrap();
    assert_eq!(
        master,
        SetMute {
            id: StripId::MASTER,
            muted: true
        }
    );
    let mixer = after(SetPan {
        id: t(2).into(),
        pan: 0.25,
    });
    assert_eq!(
        serde_json::from_str::<Mixer>(&serde_json::to_string(&mixer).unwrap()).unwrap(),
        mixer
    );
}

// ── The gaps filled: width, pan modes and laws, solo modes, looks, the
// master's outputs, the parent send's channel. ─────────────────────────

fn close(a: Matrix, b: Matrix) -> bool {
    [(a.ll, b.ll), (a.lr, b.lr), (a.rl, b.rl), (a.rr, b.rr)]
        .iter()
        .all(|(x, y)| (x - y).abs() < 1e-12)
}

/// At the default settings the matrix is the old engine's balance, so no
/// reference render moves.
#[test]
fn the_default_matrix_is_the_old_balance() {
    for pan in [-1.0, -0.5, 0.0, 0.25, 1.0] {
        let mixer = after(SetPan { id: t(4).into(), pan });
        let mix = mixer.mix(&tracks(), &routing(), t(4));
        let matrix = mixer.matrix(&tracks(), &routing(), t(4));
        assert_eq!(
            (matrix.ll as f32, matrix.rr as f32, matrix.lr, matrix.rl),
            (mix.left, mix.right, 0.0, 0.0)
        );
    }
}

/// Every mode is exact at hard left, the centre and hard right, at any law.
#[test]
fn every_mode_is_exact_at_the_ends_and_the_centre() {
    let law = 0.5;
    let panning = |mode, pan| Panning {
        mode,
        law,
        pan,
        width: 1.0,
        dual: DualPan::default(),
    };
    // Balance: the centre turned down by the law, a hard pan not.
    assert!(close(
        panning(PanMode::Balance, 0.0).matrix(),
        Matrix {
            ll: 0.5,
            lr: 0.0,
            rl: 0.0,
            rr: 0.5
        }
    ));
    assert!(close(
        panning(PanMode::Balance, -1.0).matrix(),
        Matrix {
            ll: 1.0,
            lr: 0.0,
            rl: 0.0,
            rr: 0.0
        }
    ));
    // Classic: each side follows the mono taper.
    assert!(close(
        panning(PanMode::Classic, 1.0).matrix(),
        Matrix {
            ll: 0.0,
            lr: 0.0,
            rl: 0.0,
            rr: 1.0
        }
    ));
    assert!(close(
        panning(PanMode::Classic, 0.0).matrix(),
        Matrix {
            ll: 0.5,
            lr: 0.0,
            rl: 0.0,
            rr: 0.5
        }
    ));
    // Stereo pan at full width and the centre leaves a stereo signal as it
    // is but for the law (REAPER 7 at -6 dB: 0.5 each side).
    assert!(close(
        panning(PanMode::StereoPan, 0.0).matrix(),
        Matrix {
            ll: 0.5,
            lr: 0.0,
            rl: 0.0,
            rr: 0.5
        }
    ));
    // Dual pan at its default is the same.
    assert!(close(panning(PanMode::DualPan, 0.0).matrix(), Matrix::UNITY));
    assert_eq!(mono(-1.0, law), (1.0, 0.0));
    assert_eq!(mono(0.0, law), (0.5, 0.5));
    assert_eq!(mono(1.0, law), (0.0, 1.0));
}

#[test]
fn width_narrows_a_stereo_pan_to_mono_and_swaps_it() {
    let stereo = |width| {
        Panning {
            mode: PanMode::StereoPan,
            law: 1.0,
            pan: 0.0,
            width,
            dual: DualPan::default(),
        }
        .matrix()
    };
    // Mono: each input to both sides equally.
    let (left, right) = stereo(0.0).apply(1.0, 0.0);
    assert_eq!(left, right);
    // Swapped.
    assert!(close(
        stereo(-1.0),
        Matrix {
            ll: 0.0,
            lr: 1.0,
            rl: 1.0,
            rr: 0.0
        }
    ));
    let mixer = after(SetWidth {
        id: t(2).into(),
        width: 0.0,
    });
    assert_eq!(mixer.strip(t(2)).width, 0.0);
    assert_eq!(
        apply(
            &Mixer::default(),
            SetWidth {
                id: t(2).into(),
                width: 1.5
            }
        ),
        Err(MixerError::WidthOutOfRange { width: 1.5 })
    );
}

#[test]
fn a_strip_uses_its_own_pan_mode_and_law_else_the_projects() {
    let mixer = after(SetDefaultPanning {
        mode: PanMode::Classic,
        law: 0.5,
    });
    assert_eq!(mixer.panning(&mixer.strip(t(2))).mode, PanMode::Classic);
    assert_eq!(mixer.panning(&mixer.strip(t(2))).law, 0.5);
    let own = apply(
        &mixer,
        SetPanMode {
            id: t(2).into(),
            mode: Some(PanMode::StereoPan),
        },
    )
    .expect("allowed");
    let own = apply(
        &own,
        SetPanLaw {
            id: t(2).into(),
            law: Some(1.0),
        },
    )
    .expect("allowed");
    assert_eq!(own.panning(&own.strip(t(2))).mode, PanMode::StereoPan);
    assert_eq!(own.panning(&own.strip(t(2))).law, 1.0);
    let back = apply(
        &own,
        SetPanMode {
            id: t(2).into(),
            mode: None,
        },
    )
    .expect("allowed");
    assert_eq!(back.panning(&back.strip(t(2))).mode, PanMode::Classic);
    assert_eq!(
        apply(
            &mixer,
            SetPanLaw {
                id: StripId::MASTER,
                law: Some(3.0)
            }
        ),
        Err(MixerError::PanLawOutOfRange { law: 3.0 })
    );
    assert_eq!(
        apply(
            &mixer,
            SetDefaultPanning {
                mode: PanMode::Balance,
                law: 0.1
            }
        ),
        Err(MixerError::PanLawOutOfRange { law: 0.1 })
    );
    assert_eq!(PanMode::from_reaper(PanMode::DualPan.to_reaper()), Some(PanMode::DualPan));
    assert_eq!(PanMode::from_reaper(-1), None, "the project's");
}

#[test]
fn dual_pan_places_each_input_on_its_own() {
    let mixer = after(SetPanMode {
        id: t(4).into(),
        mode: Some(PanMode::DualPan),
    });
    let mixer = apply(
        &mixer,
        SetDualPan {
            id: t(4).into(),
            left: 1.0,
            right: -1.0,
        },
    )
    .expect("allowed");
    let matrix = mixer.matrix(&tracks(), &routing(), t(4));
    assert!(close(
        matrix,
        Matrix {
            ll: 0.0,
            lr: 1.0,
            rl: 1.0,
            rr: 0.0
        }
    ));
    assert_eq!(
        apply(
            &mixer,
            SetDualPan {
                id: t(4).into(),
                left: -2.0,
                right: 0.0
            }
        ),
        Err(MixerError::PanOutOfRange { pan: -2.0 })
    );
}

#[test]
fn the_matrix_is_silent_when_muted_and_turned_over_when_inverted() {
    let muted = after(SetMute {
        id: t(2).into(),
        muted: true,
    });
    assert_eq!(muted.matrix(&tracks(), &routing(), t(2)), Matrix::SILENT);
    let inverted = after(SetPolarity {
        id: StripId::MASTER,
        inverted: true,
    });
    assert!(close(inverted.master_matrix(), Matrix::UNITY.scaled(-1.0)));
}

#[test]
fn a_solo_safe_track_is_heard_through_anothers_solo() {
    let soloed = after(SetSolo { id: t(2), soloed: true });
    assert_eq!(soloed.pass(&tracks(), &routing(), t(4)), Pass::Off);
    let safe = apply(&soloed, SetSoloSafe { id: t(4), safe: true }).expect("allowed");
    assert_eq!(safe.pass(&tracks(), &routing(), t(4)), Pass::On);
    assert_eq!(safe.pass(&tracks(), &routing(), t(3)), Pass::Off);
    // In a folder nobody soloed, it's still heard: the folder plays it.
    let bass = after(SetSolo { id: t(4), soloed: true });
    let kick = apply(&bass, SetSoloSafe { id: t(2), safe: true }).expect("allowed");
    let passes = kick.passes(&tracks(), &routing()).expect("soloing");
    assert_eq!(passes[..3], [Pass::On, Pass::On, Pass::Off]);
    assert_eq!(
        apply(&soloed, SetSoloSafe { id: t(9), safe: true }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn soloing_ignoring_routing_listens_to_only_whats_soloed() {
    let mixer = after(SetSoloMode {
        mode: SoloMode::IgnoreRouting,
    });
    assert_eq!(mixer.passes(&tracks(), &routing()), None, "nothing soloed");
    let soloed = apply(&mixer, SetSolo { id: t(2), soloed: true }).expect("allowed");
    let passes = soloed.passes(&tracks(), &routing()).expect("soloing");
    assert_eq!(passes, [Pass::Off, Pass::Monitor, Pass::Off, Pass::Off, Pass::Off]);
    let safe = apply(&soloed, SetSoloSafe { id: t(3), safe: true }).expect("allowed");
    assert_eq!(safe.pass(&tracks(), &routing(), t(3)), Pass::Monitor, "a safe one too");
}

#[test]
fn exclusive_solo_unsolos_the_others() {
    let mixer = after(SetSolo { id: t(2), soloed: true });
    let exclusive = apply(&mixer, SetExclusiveSolo { on: true }).expect("allowed");
    let next = apply(&exclusive, SetSolo { id: t(4), soloed: true }).expect("allowed");
    assert!(!next.strip(t(2)).soloed);
    assert!(next.strip(t(4)).soloed);
    // Not exclusive: both stay.
    let both = apply(&mixer, SetSolo { id: t(4), soloed: true }).expect("allowed");
    assert!(both.strip(t(2)).soloed && both.strip(t(4)).soloed);
}

#[test]
fn a_track_has_a_colour_and_an_icon() {
    let coloured = after(SetColor {
        id: t(2),
        color: Some(0xFF_00_00),
    });
    let iconned = apply(
        &coloured,
        SetIcon {
            id: t(2),
            icon: Some("kick.png".into()),
        },
    )
    .expect("allowed");
    assert_eq!(
        iconned.look(t(2)),
        Look {
            color: Some(0xFF_00_00),
            icon: Some("kick.png".into()),
            notes: None,
            hidden_in_arrangement: false,
            hidden_in_mixer: false,
        }
    );
    let cleared = apply(&iconned, SetColor { id: t(2), color: None }).expect("allowed");
    let cleared = apply(&cleared, SetIcon { id: t(2), icon: None }).expect("allowed");
    assert_eq!(cleared.looks().count(), 0, "a default look isn't kept");
    assert_eq!(iconned.without_track(t(2)).looks().count(), 0);
    assert_eq!(
        apply(
            &coloured,
            SetColor {
                id: t(2),
                color: Some(0x1_00_00_00)
            }
        ),
        Err(MixerError::BadColor { color: 0x1_00_00_00 })
    );
    assert_eq!(
        apply(
            &coloured,
            SetIcon {
                id: t(2),
                icon: Some(" ".into())
            }
        ),
        Err(MixerError::EmptyIcon)
    );
    assert_eq!(
        apply(&coloured, SetColor { id: t(9), color: None }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn the_master_goes_to_its_hardware_outputs() {
    assert_eq!(Mixer::default().master_outputs, [MasterOutput::default()]);
    let outputs = [
        MasterOutput::default(),
        MasterOutput {
            outputs: Channels { start: 2, count: 2 },
            gain: 0.5,
            muted: false,
        },
    ];
    let mixer = after(SetMasterOutputs { outputs: outputs.to_vec() });
    assert_eq!(mixer.master_outputs, outputs);
    assert_eq!(after(SetMasterOutputs { outputs: Vec::new() }).master_outputs, []);
    let bad = MasterOutput {
        outputs: Channels { start: 127, count: 2 },
        ..MasterOutput::default()
    };
    assert_eq!(
        apply(&mixer, SetMasterOutputs { outputs: [bad].to_vec() }),
        Err(MixerError::BadOutput { output: bad })
    );
}

#[test]
fn a_parent_send_lands_on_a_channel_of_its_parent() {
    let mixer = after(SetParentOffset { id: t(2), offset: 2 });
    assert_eq!(mixer.strip(t(2)).parent_offset, 2);
    assert_eq!(
        apply(&mixer, SetParentOffset { id: t(2), offset: 127 }),
        Err(MixerError::OffsetOutOfRange { offset: 127 })
    );
}

/// Old JSON (step 2's strips, no settings) still reads, with the defaults.
#[test]
fn json_without_the_new_fields_reads_as_the_defaults() {
    let mixer: Mixer = serde_json::from_str(r#"{"master":{"gain":0.5},"tracks":{"2":{"pan":0.5}}}"#).expect("reads");
    assert_eq!(mixer.strip(t(2)).width, 1.0);
    assert_eq!(mixer.pan_law, 1.0);
    assert_eq!(mixer.master_outputs, [MasterOutput::default()]);
    let action: MixerAction = serde_json::from_str(r#"{"action":"set_width","id":"master","width":0.5}"#).expect("reads");
    assert_eq!(
        action,
        SetWidth {
            id: StripId::MASTER,
            width: 0.5
        }
    );
}

#[test]
fn settings_go_out_and_come_back() {
    let mixer = after(SetDefaultPanning {
        mode: PanMode::StereoPan,
        law: 0.5,
    });
    let mixer = apply(
        &mixer,
        SetSoloMode {
            mode: SoloMode::IgnoreRouting,
        },
    )
    .expect("allowed");
    let mixer = apply(&mixer, SetReference { track: Some(t(3)) }).expect("allowed");
    let settings = mixer.settings();
    assert_eq!(settings.reference, Some(t(3)));
    assert_eq!(Mixer::default().with_settings(settings.clone(), &tracks()).settings(), settings);
    let rebuilt = Mixer::default()
        .settings_actions(&settings)
        .into_iter()
        .fold(Mixer::default(), |mixer, action| apply(&mixer, action).expect("allowed"));
    assert_eq!(rebuilt.settings(), settings);
    let wild = Settings {
        pan_law: 9.0,
        ..Settings::default()
    };
    assert_eq!(Mixer::default().with_settings(wild, &tracks()).pan_law, 1.0);
}

#[test]
fn the_reference_is_a_track_of_the_song_and_goes_with_it() {
    let mixer = after(SetReference { track: Some(t(2)) });
    assert_eq!(mixer.reference, Some(t(2)));
    assert_eq!(mixer.without_track(t(3)).reference, Some(t(2)));
    assert_eq!(mixer.without_track(t(2)).reference, None);
    assert_eq!(apply(&mixer, SetReference { track: None }).map(|mixer| mixer.reference), Ok(None));
    assert_eq!(
        apply(&mixer, SetReference { track: Some(t(99)) }),
        Err(MixerError::NoSuchTrack { id: t(99) })
    );
    let elsewhere = Settings {
        reference: Some(t(99)),
        ..Settings::default()
    };
    assert_eq!(Mixer::default().with_settings(elsewhere, &tracks()).reference, None);
}

/// Monitoring is an armed track's only (the owner, 2026-12-02): unarmed,
/// a track never hears its input, whatever its monitoring says; armed, as
/// its monitoring says (auto: while stopped or recording).
#[test]
fn a_track_hears_its_input_only_armed() {
    let input = Some(Input::Audio { channel: 0 });
    let strip = |armed, monitoring| Strip {
        armed,
        monitoring,
        input,
        ..Strip::default()
    };
    for monitoring in [Monitoring::Off, Monitoring::On, Monitoring::Auto] {
        for (playing, recording) in [(false, false), (true, false), (true, true)] {
            assert!(
                !strip(false, monitoring).hears_input(playing, recording),
                "unarmed, {monitoring:?}: never"
            );
        }
    }
    assert!(strip(true, Monitoring::On).hears_input(true, false));
    assert!(!strip(true, Monitoring::Off).hears_input(false, false));
    assert!(strip(true, Monitoring::Auto).hears_input(false, false), "auto, stopped");
    assert!(!strip(true, Monitoring::Auto).hears_input(true, false), "auto, playing: tape style");
    assert!(strip(true, Monitoring::Auto).hears_input(true, true), "auto, recording");
    assert!(
        !Strip {
            input: None,
            ..strip(true, Monitoring::On)
        }
        .hears_input(true, false),
        "no input: nothing"
    );
}

/// Monitoring set on a track not armed is kept (a session saved so opens
/// as it was), and takes effect when it is armed.
#[test]
fn monitoring_set_unarmed_is_kept_for_when_it_is_armed() {
    let monitored = after(SetMonitoring {
        id: t(1),
        monitoring: Monitoring::On,
    });
    assert_eq!(monitored.strip(t(1)).monitoring, Monitoring::On);
    let with_input = apply(
        &monitored,
        SetInput {
            id: t(1),
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        },
    )
    .unwrap();
    assert!(!with_input.strip(t(1)).hears_input(true, false), "not armed: not heard");
    let armed = apply(&with_input, SetRecordArm { id: t(1), armed: true }).unwrap();
    assert!(armed.strip(t(1)).hears_input(true, false), "armed: heard");
}

/// Armed to play through only: monitor-only writes nothing when the
/// project records, and is heard as its monitoring says.
#[test]
fn a_track_armed_monitor_only_is_heard_and_records_nothing() {
    let mut mixer = after(SetInput {
        id: t(1),
        input: Some(Input::Midi {
            device: None,
            channel: None,
        }),
        port: None,
    });
    for action in [
        SetRecordArm { id: t(1), armed: true },
        SetMonitoring {
            id: t(1),
            monitoring: Monitoring::On,
        },
    ] {
        mixer = apply(&mixer, action).unwrap();
    }
    assert!(mixer.strip(t(1)).records(), "armed, recording its input by default");
    let only = apply(
        &mixer,
        SetRecord {
            id: t(1),
            record: Record::MonitorOnly,
        },
    )
    .unwrap();
    assert_eq!(only.strip(t(1)).record, Record::MonitorOnly);
    assert!(!only.strip(t(1)).records(), "monitor only: nothing written");
    assert!(only.strip(t(1)).hears_input(true, true), "and heard, recording or not");
    assert!(
        !Strip {
            armed: false,
            ..only.strip(t(1))
        }
        .records(),
        "unarmed: nothing either way"
    );
}

#[test]
fn set_record_on_a_track_that_isnt_there_is_refused() {
    assert!(
        apply(
            &Mixer::default(),
            SetRecord {
                id: t(99),
                record: Record::MonitorOnly
            }
        )
        .is_err()
    );
}

#[test]
fn set_trim_sets_a_strips_gain_before_its_chain() {
    let mixer = after(SetTrim { id: t(2), db: -6.5 });
    assert_eq!(mixer.strip(t(2)).trim, -6.5);
    assert_eq!(
        after(SetTrim { id: t(2), db: MAX_TRIM }).strip(t(2)).trim,
        MAX_TRIM,
        "the ends are in range"
    );
    assert_eq!(after(SetTrim { id: t(2), db: MIN_TRIM }).strip(t(2)).trim, MIN_TRIM);
}

#[test]
fn set_trim_refuses_past_its_range_and_a_track_that_isnt_there() {
    for db in [MIN_TRIM - 0.1, MAX_TRIM + 0.1, f64::NAN] {
        assert!(
            matches!(
                apply(&Mixer::default(), SetTrim { id: t(2), db }),
                Err(MixerError::TrimOutOfRange { .. })
            ),
            "{db}"
        );
    }
    assert_eq!(
        apply(&Mixer::default(), SetTrim { id: t(9), db: 0.0 }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn a_track_is_left_out_of_the_arrangement_or_the_mixer_and_shown_again() {
    let out = after(SetShownInArrangement { id: t(2), shown: false });
    assert!(out.look(t(2)).hidden_in_arrangement, "out of the arrangement");
    assert!(!out.look(t(2)).hidden_in_mixer, "the mixer still shows it");
    let both = apply(&out, SetShownInMixer { id: t(2), shown: false }).expect("allowed");
    assert!(both.look(t(2)).hidden_in_arrangement && both.look(t(2)).hidden_in_mixer);
    let back = apply(&both, SetShownInArrangement { id: t(2), shown: true }).expect("allowed");
    let back = apply(&back, SetShownInMixer { id: t(2), shown: true }).expect("allowed");
    assert_eq!(back.looks().count(), 0, "shown everywhere is the default look, not kept");
    assert_eq!(
        both.without_track(t(2)).looks().count(),
        0,
        "a track removed takes its look with it"
    );
    assert_eq!(
        apply(&Mixer::default(), SetShownInArrangement { id: t(9), shown: false }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
    assert_eq!(
        apply(&Mixer::default(), SetShownInMixer { id: t(9), shown: false }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn set_notes_keeps_a_tracks_notes_and_empty_is_none() {
    let noted = after(SetNotes {
        id: t(2),
        notes: Some("the 47, a foot off".into()),
    });
    assert_eq!(noted.look(t(2)).notes.as_deref(), Some("the 47, a foot off"));
    let cleared = apply(
        &noted,
        SetNotes {
            id: t(2),
            notes: Some("  ".into()),
        },
    )
    .expect("allowed");
    assert_eq!(cleared.looks().count(), 0, "blank notes are none, and a default look isn't kept");
}

#[test]
fn set_notes_refuses_too_long_and_a_track_that_isnt_there() {
    let long: String = core::iter::repeat_n('a', MAX_NOTES + 1).collect();
    assert_eq!(
        apply(
            &Mixer::default(),
            SetNotes {
                id: t(2),
                notes: Some(long)
            }
        ),
        Err(MixerError::NotesTooLong { length: MAX_NOTES + 1 })
    );
    let most: String = core::iter::repeat_n('a', MAX_NOTES).collect();
    assert!(
        apply(
            &Mixer::default(),
            SetNotes {
                id: t(2),
                notes: Some(most)
            }
        )
        .is_ok(),
        "the most is allowed"
    );
    assert_eq!(
        apply(&Mixer::default(), SetNotes { id: t(9), notes: None }),
        Err(MixerError::NoSuchTrack { id: t(9) })
    );
}

#[test]
fn a_scroll_stays_within_the_strips_and_a_non_number_is_refused() {
    use crate::{MixerViewAction, MixerViewError};
    assert_eq!(MixerViewAction::ScrollMixer { by: 48.0 }.scrolled(100.0, 500.0), Ok(148.0));
    assert_eq!(
        MixerViewAction::ScrollMixer { by: -480.0 }.scrolled(100.0, 500.0),
        Ok(0.0),
        "not before the first strip"
    );
    assert_eq!(
        MixerViewAction::ScrollMixerTo { x: 900.0 }.scrolled(0.0, 500.0),
        Ok(500.0),
        "not past the last"
    );
    assert_eq!(
        MixerViewAction::ScrollMixerTo { x: 40.0 }.scrolled(0.0, -20.0),
        Ok(0.0),
        "strips narrower than the view stay put"
    );
    assert_eq!(
        MixerViewAction::ScrollMixer { by: f64::NAN }.scrolled(0.0, 500.0),
        Err(MixerViewError::NotADistance)
    );
    let read: MixerViewAction = serde_json::from_str(r#"{"action":"scroll_mixer","by":48}"#).expect("reads");
    assert_eq!(read, MixerViewAction::ScrollMixer { by: 48.0 });
}

/// REAPER 7's own matrices (a left-only and a right-only signal rendered
/// through each mode; `ll lr rl rr`): exact at 0 dB and -6 dB.
#[test]
fn the_pan_matrix_is_reapers() {
    let at = |mode, law, pan, width, dual: (f64, f64)| {
        Panning {
            mode,
            law,
            pan,
            width,
            dual: DualPan {
                left: dual.0,
                right: dual.1,
            },
        }
        .matrix()
    };
    let measured = [
        (at(PanMode::Balance, 0.5, 0.25, 1.0, (-1.0, 1.0)), [0.375, 0.0, 0.0, 0.625]),
        (at(PanMode::Balance, 1.0, -0.75, 1.0, (-1.0, 1.0)), [1.0, 0.0, 0.0, 0.25]),
        (at(PanMode::StereoPan, 1.0, 0.5, 1.0, (-1.0, 1.0)), [0.5, 0.0, 0.25, 0.75]),
        (at(PanMode::StereoPan, 1.0, -0.5, 0.5, (-1.0, 1.0)), [0.625, 0.375, 0.125, 0.375]),
        (at(PanMode::StereoPan, 0.5, 0.5, 0.5, (-1.0, 1.0)), [0.1875, 0.0625, 0.3125, 0.4375]),
        (at(PanMode::StereoPan, 0.5, -0.5, -1.0, (-1.0, 1.0)), [0.25, 0.5, 0.25, 0.0]),
        (at(PanMode::StereoPan, 1.0, 1.0, 1.0, (-1.0, 1.0)), [0.0, 0.0, 0.5, 0.5]),
        (at(PanMode::DualPan, 1.0, 0.0, 1.0, (0.5, -0.5)), [0.5, 1.0, 1.0, 0.5]),
        (at(PanMode::DualPan, 0.5, 0.0, 1.0, (-0.5, 1.0)), [0.75, 0.0, 0.25, 1.0]),
    ];
    for (matrix, [ll, lr, rl, rr]) in measured {
        assert!(
            close(matrix, Matrix { ll, lr, rl, rr }),
            "{matrix:?} against REAPER's {:?}",
            [ll, lr, rl, rr]
        );
    }
}

#[test]
fn a_fader_keeps_the_level_its_locked_at_until_its_unlocked() {
    let tracks = tracks();
    let id = StripId::MASTER;
    let level = LockedLevel {
        target_lufs: -23.0,
        measured_lufs: -22.95,
        tolerance_lu: 0.1,
    };
    let lock = |locked, level| MixerAction::SetVolumeLocked { id, locked, level };
    let mixer = Mixer::default().apply(&tracks, &lock(true, Some(level))).unwrap();
    assert_eq!(mixer.master.locked_level, Some(level));
    assert!(level.holds(-23.1) && !level.holds(-22.8));
    assert_eq!(level.drift(-20.0), 3.0);
    let open = mixer.apply(&tracks, &lock(false, Some(level))).unwrap();
    assert_eq!(open.master, Strip::default(), "gone with the lock");
    let wild = LockedLevel {
        target_lufs: f64::NAN,
        ..level
    };
    assert_eq!(mixer.apply(&tracks, &lock(true, Some(wild))), Err(MixerError::NoSuchLevel));
    // Put back, whatever it was before.
    for (from, to) in [
        (open.master, mixer.master),
        (mixer.master, open.master),
        (mixer.master, mixer.master),
    ] {
        let start = Mixer {
            master: from,
            ..Mixer::default()
        };
        let steps = restore_volume(id, from.fader(), to.fader());
        let back = steps.iter().fold(start, |mixer, step| mixer.apply(&tracks, step).unwrap());
        assert_eq!(back.master, to, "{steps:?}");
    }
}

#[test]
fn volume_lock_only_guards_the_fader() {
    let tracks = tracks();
    for id in [t(1).into(), StripId::MASTER] {
        let mixer = Mixer::default()
            .apply(
                &tracks,
                &SetVolumeLocked {
                    id,
                    locked: true,
                    level: None,
                },
            )
            .unwrap();
        let volume = SetVolume { id, gain: 0.5 };
        assert_eq!(mixer.apply(&tracks, &volume), Err(MixerError::Locked));
        let mixer = mixer.apply(&tracks, &SetPan { id, pan: 0.2 }).unwrap();
        let mixer = mixer.apply(&tracks, &SetMute { id, muted: true }).unwrap();
        let mixer = mixer
            .apply(
                &tracks,
                &SetVolumeLocked {
                    id,
                    locked: false,
                    level: None,
                },
            )
            .unwrap();
        mixer.apply(&tracks, &volume).unwrap();
    }
}
