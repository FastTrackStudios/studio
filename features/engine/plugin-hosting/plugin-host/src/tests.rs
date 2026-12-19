extern crate std;

use super::*;

const ONE: InstanceId = InstanceId(1);

#[test]
fn an_effect_id_names_its_format_and_the_formats_own_id() {
    assert_eq!(
        PluginId::parse("clap:com.fasttrackstudio.eq"),
        Ok(PluginId::new(Format::Clap, "com.fasttrackstudio.eq"))
    );
    assert_eq!(PluginId::parse("vst:ReaEQ").map(|id| id.format), Ok(Format::Vst));
    assert_eq!(PluginId::parse("VST3: 0123ABCD").map(|id| id.id), Ok("0123ABCD".into()));
    assert_eq!(PluginId::parse("js:utility/volume").map(|id| id.format), Ok(Format::Js));
    assert_eq!(PluginId::parse("fts:FTS Mic").map(|id| id.format), Ok(Format::BuiltIn));
}

#[test]
fn every_format_reads_back_as_itself() {
    for format in Format::ALL {
        let id = PluginId::new(format, "x:y");
        assert_eq!(PluginId::parse(&id.to_string()), Ok(id.clone()), "{format:?}");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<PluginId>(&json).unwrap(), id);
    }
    assert_eq!(serde_json::to_string(&PluginId::new(Format::Clap, "a")).unwrap(), r#""clap:a""#);
}

#[test]
fn only_studios_own_are_built_in() {
    let built_in: std::vec::Vec<Format> = Format::ALL.into_iter().filter(|format| format.is_built_in()).collect();
    assert_eq!(built_in, [Format::BuiltIn]);
}

#[test]
fn text_that_isnt_an_id_is_refused() {
    for text in ["ReaEQ", "dx:thing", "clap:", "clap:  ", ""] {
        assert_eq!(PluginId::parse(text), Err(PluginError::NotAPluginId { text: text.into() }), "{text:?}");
    }
    assert!(serde_json::from_str::<PluginId>(r#""nope""#).is_err());
}

#[test]
fn an_instance_goes_inactive_active_processing_and_back() {
    let inactive = Lifecycle::Inactive;
    let active = inactive
        .apply(&InstanceAction::Activate {
            instance: ONE,
            rate: 48_000,
            max_frames: 512,
        })
        .unwrap();
    assert_eq!(
        active,
        Lifecycle::Active {
            rate: 48_000,
            max_frames: 512
        }
    );
    let processing = active.apply(&InstanceAction::StartProcessing { instance: ONE }).unwrap();
    assert!(processing.is_processing());
    assert_eq!(processing.apply(&InstanceAction::StopProcessing { instance: ONE }), Ok(active.clone()));
    assert_eq!(active.apply(&InstanceAction::Deactivate { instance: ONE }), Ok(Lifecycle::Inactive));
}

#[test]
fn each_step_out_of_order_is_refused() {
    let active = Lifecycle::Active {
        rate: 48_000,
        max_frames: 512,
    };
    let processing = Lifecycle::Processing {
        rate: 48_000,
        max_frames: 512,
    };
    let activate = InstanceAction::Activate {
        instance: ONE,
        rate: 48_000,
        max_frames: 512,
    };
    assert_eq!(
        Lifecycle::Inactive.apply(&InstanceAction::Activate { instance: ONE, rate: 0, max_frames: 512 }),
        Err(PluginError::BadActivation)
    );
    assert_eq!(
        Lifecycle::Inactive.apply(&InstanceAction::Activate { instance: ONE, rate: 48_000, max_frames: 0 }),
        Err(PluginError::BadActivation)
    );
    assert_eq!(active.apply(&activate), Err(PluginError::AlreadyActive));
    assert_eq!(processing.apply(&activate), Err(PluginError::AlreadyActive));
    assert_eq!(processing.apply(&InstanceAction::StartProcessing { instance: ONE }), Err(PluginError::AlreadyProcessing));
    assert_eq!(processing.apply(&InstanceAction::Deactivate { instance: ONE }), Err(PluginError::StillProcessing));
    for action in [InstanceAction::StartProcessing { instance: ONE }, InstanceAction::StopProcessing { instance: ONE }, InstanceAction::Deactivate { instance: ONE }] {
        assert_eq!(Lifecycle::Inactive.apply(&action), Err(PluginError::NotActive), "{action:?}");
    }
    assert_eq!(active.apply(&InstanceAction::StopProcessing { instance: ONE }), Err(PluginError::NotActive));
}

#[test]
fn a_crashed_instance_refuses_everything() {
    let crashed = Lifecycle::Crashed { why: "segfault".into() };
    for action in [
        InstanceAction::Activate {
            instance: ONE,
            rate: 48_000,
            max_frames: 64,
        },
        InstanceAction::Deactivate { instance: ONE },
        InstanceAction::StartProcessing { instance: ONE },
        InstanceAction::StopProcessing { instance: ONE },
    ] {
        assert_eq!(crashed.apply(&action), Err(PluginError::Crashed { why: "segfault".into() }));
    }
}

#[test]
fn a_plugin_is_blocked_at_its_third_crash_and_stays_blocked() {
    let once = Health::Fine.after_crash("scan");
    assert_eq!(
        once,
        Health::Crashing {
            crashes: 1,
            why: "scan".into()
        }
    );
    let twice = once.after_crash("load");
    assert!(!twice.is_blocked());
    let thrice = twice.after_crash("process");
    assert_eq!(
        thrice,
        Health::Blocked {
            why: "crashed 3 times, last: process".into()
        }
    );
    assert_eq!(thrice.after_crash("again"), thrice);
}

#[test]
fn every_format_but_au_off_a_mac_and_the_built_ins_has_somewhere_to_look() {
    for format in Format::ALL {
        for os in [Os::Linux, Os::MacOs, Os::Windows] {
            let none = format.is_built_in() || (format == Format::Au && os != Os::MacOs);
            assert_eq!(search_folders(format, os).is_empty(), none, "{format:?} on {os:?}");
        }
    }
    assert_eq!(path_variable(Format::Clap), Some("CLAP_PATH"));
    assert_eq!(search_folders(Format::Clap, Os::Linux)[0], "~/.clap");
}

#[test]
fn the_fake_answers_what_a_test_tells_it() {
    let fake = FakePluginHost::new();
    fake.on_health(|_| Health::Blocked { why: "test".into() });
    assert!(fake.health(PluginId::new(Format::Clap, "a")).is_blocked());
}

#[test]
fn an_action_names_its_instance_and_reads_as_json() {
    let action: InstanceAction = serde_json::from_str(r#"{"action": "activate", "instance": 3, "rate": 48000, "max_frames": 512}"#).unwrap();
    assert_eq!(action.instance(), InstanceId(3));
    assert_eq!(
        serde_json::to_string(&InstanceAction::Deactivate { instance: InstanceId(3) }).unwrap(),
        r#"{"action":"deactivate","instance":3}"#
    );
}

#[test]
fn a_change_reads_as_json() {
    let change = ParameterChange::Value {
        parameter: ParameterId::Number(0),
        value: Normalized::new(0.5),
    };
    let json = serde_json::to_string(&change).unwrap();
    assert_eq!(serde_json::from_str::<ParameterChange>(&json).unwrap(), change);
}

fn at(beats: f64, tempo: f64) -> SongPosition {
    SongPosition {
        frame: (beats * 60.0 / tempo * 48_000.0) as i64,
        rate: 48_000.0,
        tempo,
        playing: true,
        meter: None,
        looping: None,
    }
}

#[test]
fn a_song_position_counts_seconds_and_quarter_notes_from_the_start() {
    let position = at(6.0, 120.0);
    assert_eq!(position.seconds(), 3.0);
    assert_eq!(position.beats(), 6.0);
    assert_eq!(SongPosition::default().seconds(), 0.0, "no rate: the start");
}

#[test]
fn a_bar_needs_a_meter_and_counts_from_its_origin() {
    assert_eq!(at(6.0, 120.0).bar(), None, "no meter, no bar");
    let four = Meter {
        signature: TimeSignature::COMMON,
        origin: 0.0,
    };
    let in_four = SongPosition { meter: Some(four), ..at(6.0, 120.0) };
    assert_eq!(in_four.bar(), Some(Bar { number: 1, start: 4.0 }));
    // 6/8 is three quarters a bar; a one-beat pickup puts bar 0 at 1.
    let six_eight = Meter {
        signature: TimeSignature { numerator: 6, denominator: 8 },
        origin: 1.0,
    };
    let in_six = SongPosition { meter: Some(six_eight), ..at(7.5, 90.0) };
    assert_eq!(in_six.bar(), Some(Bar { number: 2, start: 7.0 }));
    // Before the pickup's downbeat: bar -1.
    let pickup = SongPosition { meter: Some(six_eight), ..at(0.5, 90.0) };
    assert_eq!(pickup.bar(), Some(Bar { number: -1, start: -2.0 }));
}

#[test]
fn a_signature_with_a_zero_has_no_bars() {
    let broken = Meter {
        signature: TimeSignature { numerator: 0, denominator: 4 },
        origin: 0.0,
    };
    assert_eq!(SongPosition { meter: Some(broken), ..at(2.0, 120.0) }.bar(), None);
}

#[test]
fn third_party_formats_run_sandboxed_in_a_mix_and_in_the_engine_on_the_live_rig() {
    for format in Format::ALL {
        let in_a_mix = if format.is_built_in() { Placement::InProcess } else { Placement::Sandboxed };
        assert_eq!(Placement::default_for(format, Purpose::Mix), in_a_mix, "{format:?}");
        assert_eq!(Placement::default_for(format, Purpose::LiveRig), Placement::InProcess, "{format:?}");
    }
}

fn described(format: Format, host_extensions: &[&str]) -> Descriptor {
    Descriptor {
        id: PluginId::new(format, "a"),
        name: "A".into(),
        vendor: String::new(),
        version: String::new(),
        instrument: false,
        ports: Ports::default(),
        path: None,
        host_extensions: host_extensions.iter().map(|extension| (*extension).into()).collect(),
    }
}

#[test]
fn a_choice_beats_the_default_but_never_sandboxes_a_built_in() {
    let clap = described(Format::Clap, &[]);
    assert_eq!(
        place(&clap, None, Purpose::Mix),
        Placed {
            placement: Placement::Sandboxed,
            because: PlacedBecause::Default
        }
    );
    assert_eq!(
        place(&clap, Some(Placement::Sandboxed), Purpose::LiveRig),
        Placed {
            placement: Placement::Sandboxed,
            because: PlacedBecause::Chosen
        },
        "the player opted in"
    );
    let built_in = described(Format::BuiltIn, &[]);
    assert_eq!(place(&built_in, Some(Placement::Sandboxed), Purpose::Mix).placement, Placement::InProcess);
}

#[test]
fn a_plugin_that_asks_for_an_extension_the_sandbox_doesnt_forward_runs_in_the_engine_and_says_why() {
    let forwarded = described(Format::Clap, &["com.fasttrackstudio.host-timeline/1"]);
    assert_eq!(place(&forwarded, None, Purpose::Mix).placement, Placement::Sandboxed, "the timeline crosses");
    let sampler = described(Format::Clap, &["com.fasttrackstudio.host-automation/1"]);
    let placed = place(&sampler, Some(Placement::Sandboxed), Purpose::Mix);
    assert_eq!(placed.placement, Placement::InProcess, "whatever was chosen");
    assert_eq!(
        placed.because,
        PlacedBecause::NeedsHostExtension {
            extension: "com.fasttrackstudio.host-automation/1".into()
        }
    );
}

#[test]
fn trouble_reads_as_the_slot_shows_it() {
    let crashed = Trouble::of(&PluginError::Crashed { why: "its process died".into() });
    assert_eq!(crashed.to_string(), "Crashed: its process died");
    let missing = Trouble::of(&PluginError::NoSuchPlugin { id: "vst3:x".into() });
    assert_eq!(missing.to_string(), "Not installed; kept with its settings");
    let refused = Trouble::of(&PluginError::BadActivation);
    assert_eq!(refused.to_string(), "Could not start: activating needs a sample rate and a block size");
}

#[test]
fn a_placement_and_a_position_read_as_json() {
    assert_eq!(serde_json::to_string(&Placement::Sandboxed).unwrap(), r#""sandboxed""#);
    let position = SongPosition {
        looping: Some(LoopRange { start: 4.0, end: 8.0 }),
        ..at(2.0, 120.0)
    };
    let json = serde_json::to_string(&position).unwrap();
    assert_eq!(serde_json::from_str::<SongPosition>(&json).unwrap(), position);
}

#[test]
fn a_track_timeline_reads_as_json_and_the_fake_feed_answers_what_a_test_tells_it() {
    let timeline = TrackTimeline {
        end_qn: 8.0,
        notes: alloc::vec![TimelineNote {
            start_qn: 0.0,
            end_qn: 1.0,
            channel: 0,
            key: 60,
            velocity: 100,
            release_velocity: 64,
            id: Some(7),
            articulation: Some(0),
        }],
        controls: alloc::vec![TimelineControl {
            qn: 0.5,
            channel: 1,
            control: Control::Cc { controller: 58, value: 3 },
        }],
        tempo: alloc::vec![TempoPoint {
            qn: 0.0,
            seconds: 0.0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            ramp: false,
        }],
        expressions: alloc::vec![crate::TimelineExpression { qn: 0.5, note: 0, kind: crate::ExpressionKind::Tuning, value: -0.5 }],
        articulations: alloc::vec!["staccato".into()],
        loop_qn: Some((0.0, 4.0)),
        regions: alloc::vec![crate::TimelineRegion { start_qn: 0.0, end_qn: 8.0 }],
    };
    let json = serde_json::to_string(&timeline).unwrap();
    // An older writer's timeline (none of the later fields) still reads.
    let old = r#"{"end_qn":1.0,"notes":[{"start_qn":0.0,"end_qn":1.0,"channel":0,"key":60,"velocity":100,"release_velocity":64}],"controls":[],"tempo":[]}"#;
    let read: TrackTimeline = serde_json::from_str(old).unwrap();
    assert_eq!((read.notes[0].id, read.notes[0].articulation, read.loop_qn), (None, None, None));
    assert_eq!(serde_json::from_str::<TrackTimeline>(&json).unwrap(), timeline);
    let feed = FakeTimelineFeed::new();
    feed.on_playback_claimed(|_| Ok(true));
    assert_eq!(feed.playback_claimed(ONE), Ok(true));
}

#[test]
fn a_vst3_state_gives_back_its_component_and_controller() {
    let state = State::vst3(b"component", b"ctl");
    assert_eq!(state.vst3_parts(), Some((&b"component"[..], &b"ctl"[..])));
    assert_eq!(State::vst3(b"", b"").vst3_parts(), Some((&b""[..], &b""[..])));
    assert_eq!(State(alloc::vec![9, 0, 0, 0, 1]).vst3_parts(), None);
    assert_eq!(State(state.0[..6].to_vec()).vst3_parts(), None, "cut short");
}
