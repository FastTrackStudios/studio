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
        assert_eq!(
            PluginId::parse(text),
            Err(PluginError::NotAPluginId { text: text.into() }),
            "{text:?}"
        );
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
    assert_eq!(
        processing.apply(&InstanceAction::StopProcessing { instance: ONE }),
        Ok(active.clone())
    );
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
        Lifecycle::Inactive.apply(&InstanceAction::Activate {
            instance: ONE,
            rate: 0,
            max_frames: 512
        }),
        Err(PluginError::BadActivation)
    );
    assert_eq!(
        Lifecycle::Inactive.apply(&InstanceAction::Activate {
            instance: ONE,
            rate: 48_000,
            max_frames: 0
        }),
        Err(PluginError::BadActivation)
    );
    assert_eq!(active.apply(&activate), Err(PluginError::AlreadyActive));
    assert_eq!(processing.apply(&activate), Err(PluginError::AlreadyActive));
    assert_eq!(
        processing.apply(&InstanceAction::StartProcessing { instance: ONE }),
        Err(PluginError::AlreadyProcessing)
    );
    assert_eq!(
        processing.apply(&InstanceAction::Deactivate { instance: ONE }),
        Err(PluginError::StillProcessing)
    );
    for action in [
        InstanceAction::StartProcessing { instance: ONE },
        InstanceAction::StopProcessing { instance: ONE },
        InstanceAction::Deactivate { instance: ONE },
    ] {
        assert_eq!(Lifecycle::Inactive.apply(&action), Err(PluginError::NotActive), "{action:?}");
    }
    assert_eq!(
        active.apply(&InstanceAction::StopProcessing { instance: ONE }),
        Err(PluginError::NotActive)
    );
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
    let action: InstanceAction =
        serde_json::from_str(r#"{"action": "activate", "instance": 3, "rate": 48000, "max_frames": 512}"#).unwrap();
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
    for change in [change, ParameterChange::State] {
        let json = serde_json::to_string(&change).unwrap();
        assert_eq!(serde_json::from_str::<ParameterChange>(&json).unwrap(), change);
    }
}

fn at(beats: f64, tempo: f64) -> SongPosition {
    SongPosition {
        frame: (beats * 60.0 / tempo * 48_000.0) as i64,
        rate: 48_000.0,
        tempo,
        quarters_past: 0.0,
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
    let in_four = SongPosition {
        meter: Some(four),
        ..at(6.0, 120.0)
    };
    assert_eq!(in_four.bar(), Some(Bar { number: 1, start: 4.0 }));
    // 6/8 is three quarters a bar; a one-beat pickup puts bar 0 at 1.
    let six_eight = Meter {
        signature: TimeSignature {
            numerator: 6,
            denominator: 8,
        },
        origin: 1.0,
    };
    let in_six = SongPosition {
        meter: Some(six_eight),
        ..at(7.5, 90.0)
    };
    assert_eq!(in_six.bar(), Some(Bar { number: 2, start: 7.0 }));
    // Before the pickup's downbeat: bar -1.
    let pickup = SongPosition {
        meter: Some(six_eight),
        ..at(0.5, 90.0)
    };
    assert_eq!(pickup.bar(), Some(Bar { number: -1, start: -2.0 }));
}

#[test]
fn a_signature_with_a_zero_has_no_bars() {
    let broken = Meter {
        signature: TimeSignature {
            numerator: 0,
            denominator: 4,
        },
        origin: 0.0,
    };
    assert_eq!(
        SongPosition {
            meter: Some(broken),
            ..at(2.0, 120.0)
        }
        .bar(),
        None
    );
}

#[test]
fn third_party_formats_run_sandboxed_in_a_mix_and_in_the_engine_on_the_live_rig() {
    for format in Format::ALL {
        let in_a_mix = if format.is_built_in() {
            Placement::InProcess
        } else {
            Placement::Sandboxed
        };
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
    assert_eq!(
        place(&built_in, Some(Placement::Sandboxed), Purpose::Mix).placement,
        Placement::InProcess
    );
}

#[test]
fn a_plugin_that_asks_for_an_extension_the_sandbox_doesnt_forward_runs_in_the_engine_and_says_why() {
    let forwarded = described(Format::Clap, &["com.fasttrackstudio.host-timeline/1"]);
    assert_eq!(
        place(&forwarded, None, Purpose::Mix).placement,
        Placement::Sandboxed,
        "the timeline crosses"
    );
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
    let crashed = Trouble::of(&PluginError::Crashed {
        why: "its process died".into(),
    });
    assert_eq!(crashed.to_string(), "Crashed: its process died");
    let missing = Trouble::of(&PluginError::NoSuchPlugin { id: "vst3:x".into() });
    assert_eq!(missing.to_string(), "Not installed; kept with its settings");
    let refused = Trouble::of(&PluginError::BadActivation);
    assert_eq!(
        refused.to_string(),
        "Could not start: activating needs a sample rate and a block size"
    );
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
        expressions: alloc::vec![crate::TimelineExpression {
            qn: 0.5,
            note: 0,
            kind: crate::ExpressionKind::Tuning,
            value: -0.5
        }],
        articulations: alloc::vec!["staccato".into()],
        loop_qn: Some((0.0, 4.0)),
        regions: alloc::vec![crate::TimelineRegion {
            start_qn: 0.0,
            end_qn: 8.0
        }],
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

// ── a VST2 played by its VST3 ───────────────────────────────────────────

fn installed(format: Format, id: &str, vendor: &str, name: &str) -> Descriptor {
    Descriptor {
        id: PluginId::new(format, id),
        name: name.into(),
        vendor: vendor.into(),
        ..described(format, &[])
    }
}

/// Pro-C 3 and Seventh Heaven as VST3s (Seventh Heaven's class id is its
/// VST2's, wrapped: `VST7H_1seventh h`), and Pro-C 3's CLAP.
fn shelf() -> alloc::vec::Vec<Descriptor> {
    alloc::vec![
        installed(Format::Clap, "com.FabFilter.Pro-C.3", "FabFilter", "Pro-C 3"),
        installed(Format::Vst3, "B0A765D64EFE42FA8C7EFA87BF5DA0A9", "FabFilter", "Pro-C 3"),
        installed(Format::Vst3, "56535437485F31736576656E74682068", "LiquidSonics", "Seventh Heaven"),
        installed(Format::Vst3, "ED57BD725C60467EA64DD2F400758B6F", "FabFilter", "Pro-Q 4"),
    ]
}

/// A FabFilter chunk: `FFBS`, version 1, two values, then its preset.
fn fabfilter_chunk() -> alloc::vec::Vec<u8> {
    let mut chunk = b"FFBS\x01\x00\x00\x00\x02\x00\x00\x00".to_vec();
    chunk.extend_from_slice(&0.5f32.to_le_bytes());
    chunk.extend_from_slice(&(-3.0f32).to_le_bytes());
    chunk.extend_from_slice(b"FC3p\x03\x00\x00\x00\x0d\x00\x00\x00Drumbus Magic");
    chunk
}

#[test]
fn a_vst2_is_played_by_the_vst3_named_as_it_is_alone_or_after_its_maker() {
    let pro_c = stand_in(&PluginId::new(Format::Vst, "FabFilter Pro-C 3.vst"), None, &shelf()).expect("Pro-C 3's VST3");
    assert_eq!(
        pro_c,
        StandIn {
            id: PluginId::new(Format::Vst3, "B0A765D64EFE42FA8C7EFA87BF5DA0A9"),
            state: None
        },
        "the VST3, not the CLAP"
    );
    let heaven = stand_in(&PluginId::new(Format::Vst, "Seventh Heaven.vst"), None, &shelf()).expect("Seventh Heaven's VST3");
    assert_eq!(heaven.id.id, "56535437485F31736576656E74682068");
    assert_eq!(
        stand_in(&PluginId::new(Format::Vst, "FabFilter Pro-C 2.vst"), None, &shelf()),
        None,
        "no Pro-C 2 is installed"
    );
    assert_eq!(
        stand_in(&PluginId::new(Format::Vst3, "FabFilter Pro-C 3.vst3"), None, &shelf()),
        None,
        "only a VST2 is stood in for"
    );
    assert_eq!(
        stand_in(&PluginId::new(Format::Vst, "Pro-Q 4.dll"), None, &shelf()).map(|found| found.id.id),
        Some("ED57BD725C60467EA64DD2F400758B6F".into())
    );
}

#[test]
fn a_fabfilter_chunk_is_split_into_its_vst3_values_and_preset() {
    let chunk = fabfilter_chunk();
    let found = stand_in(&PluginId::new(Format::Vst, "FabFilter Pro-C 3.vst"), Some(&chunk), &shelf()).expect("Pro-C 3's VST3");
    let state = found.state.expect("its state");
    let (component, controller) = state.vst3_parts().expect("a VST3's state");
    assert_eq!(&component[..20], &chunk[..20], "its values, as they were");
    assert_eq!(
        &component[20..],
        b"FFpr\x01\x00\x00\x00\x00\x00\x00\x00",
        "closed as the VST3 closes them"
    );
    assert_eq!(controller, &chunk[20..], "its preset, the controller's");
}

/// Parallax X: a VST2 and an Audio Unit, no VST3. Its songs were silent
/// where it was asked for as a VST2.
#[test]
fn a_vst2_with_no_vst3_is_played_by_its_audio_unit() {
    let parallax = PluginId::new(Format::Vst, "Parallax X.vst");
    let mut shelf = shelf();
    shelf.push(installed(Format::Au, "aumf.NPAX.NDSP", "Neural DSP", "Parallax X"));
    shelf.push(installed(Format::Au, "aumf.FC3p.FabF", "FabFilter", "Pro-C 3"));
    let found = stand_in(&parallax, Some(b"VC2!<x/>"), &shelf).expect("Parallax X's Audio Unit");
    assert_eq!(found.id, PluginId::new(Format::Au, "aumf.NPAX.NDSP"));
    let state = alloc::string::String::from_utf8(found.state.expect("its state").0).expect("a property list's text");
    for (key, value) in [
        ("type", "<integer>1635085670</integer>"),
        ("subtype", "<integer>1313882456</integer>"),
        ("manufacturer", "<integer>1313100624</integer>"),
        ("version", "<integer>0</integer>"),
        ("jucePluginState", "<data>VkMyITx4Lz4=</data>"),
        ("vstdata", "<data>VkMyITx4Lz4=</data>"),
    ] {
        assert!(state.contains(&alloc::format!("<key>{key}</key>{value}")), "{key} in {state}");
    }
    assert_eq!(
        stand_in(&PluginId::new(Format::Vst, "FabFilter Pro-C 3.vst"), None, &shelf).map(|found| found.id.format),
        Some(Format::Vst3),
        "the VST3 where there is one"
    );
}

/// Its state given back is the one the Audio Unit saved (a binary property
/// list), not taken for a VST2's chunk again.
#[test]
fn what_the_audio_unit_saved_itself_is_its_state_as_it_is() {
    let playing = PluginId::new(Format::Au, "aumf.NPAX.NDSP");
    assert_eq!(stand_in_state(b"bplist00\xd1", &playing), State(b"bplist00\xd1".to_vec()));
    let vst3 = PluginId::new(Format::Vst3, "B0A765D64EFE42FA8C7EFA87BF5DA0A9");
    assert_eq!(stand_in_state(&fabfilter_chunk(), &vst3), vst3_state(&fabfilter_chunk(), &vst3.id));
}

/// What an Audio Unit saved holds the VST2's chunk, short or long; anything
/// that isn't such a list, or is cut off, holds none.
#[test]
fn an_audio_units_state_has_the_vst2s_chunk_in_it() {
    let parallax = PluginId::new(Format::Au, "aumf.NPAX.NDSP");
    // Written by a property list library: seven entries, the chunk 14 bytes.
    let saved: &[u8] = b"bplist00\xd7\x01\x02\x03\x04\x05\x06\x07\x08\t\n\x0b\x0c\r\x0eTdata_\x10\x0fjucePluginState\\manufacturerTnameWsubtypeTtypeWversionC\x00\x00\x00NVC2!\x05\x00\x00\x00<a/>x\x00\x12NDSPXUntitled\x12NPAX\x12aumf\x10\x00\x08\x17\x1c.;@HMUYhmv{\x80\x00\x00\x00\x00\x00\x00\x01\x01\x00\x00\x00\x00\x00\x00\x00\x0f\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x82";
    let chunk = b"VC2!\x05\x00\x00\x00<a/>x\x00";
    assert_eq!(stand_in_chunk(saved, &parallax), Some(State(chunk.to_vec())));
    assert_eq!(stand_in_chunk(saved, &PluginId::new(Format::Vst3, "00")), None);

    // 300 bytes of data, one entry: a count past 14 is written after it.
    let mut long = b"bplist00\xd1\x01\x02_\x10\x0fjucePluginState\x4f\x11\x01\x2c".to_vec();
    let data: Vec<u8> = (0..300u32).map(|at| at as u8).collect();
    long.extend_from_slice(&data);
    let offsets = long.len() as u64;
    long.extend_from_slice(&[0, 8, 0, 11, 0, 29]);
    long.extend_from_slice(&[0, 0, 0, 0, 0, 0, 2, 1]);
    for word in [3, 0, offsets] {
        long.extend_from_slice(&u64::to_be_bytes(word));
    }
    assert_eq!(stand_in_chunk(&long, &parallax), Some(State(data)));

    for cut in 0..saved.len() {
        assert_eq!(stand_in_chunk(&saved[..cut], &parallax), None, "cut at {cut}");
        assert_eq!(stand_in_chunk(&saved[cut + 1..], &parallax), None, "from {}", cut + 1);
    }
    assert_eq!(stand_in_chunk(b"VC2!", &parallax), None);
}

/// Edited in its VST3's window, the VST2's block keeps what the VST3 saved:
/// opened again, that isn't taken for a VST2's chunk and wrapped once more.
#[test]
fn what_the_vst3_saved_itself_is_its_state_as_it_is() {
    for class in ["B0A765D64EFE42FA8C7EFA87BF5DA0A9", "56535437485F31736576656E74682068"] {
        let saved = vst3_state(&fabfilter_chunk(), class);
        assert_eq!(vst3_state(&saved.0, class), saved);
        // A byte more, and it's some other chunk.
        let longer = [saved.0.as_slice(), b"!"].concat();
        assert_ne!(vst3_state(&longer, class).0, longer);
    }
}

#[test]
fn a_chunk_too_short_for_its_values_is_given_as_it_is() {
    let short = b"FFBS\x01\x00\x00\x00\xff\x00\x00\x00".to_vec();
    let state = vst3_state(&short, "B0A765D64EFE42FA8C7EFA87BF5DA0A9");
    assert_eq!(state.vst3_parts(), Some((&short[..], &[][..])));
}

#[test]
fn a_wrapped_vst2s_chunk_is_its_wrappers_bank() {
    let chunk = b"opaque".to_vec();
    let state = vst3_state(&chunk, "56535437485F31736576656E74682068");
    let (component, controller) = state.vst3_parts().expect("a VST3's state");
    assert!(controller.is_empty());
    // As Seventh Heaven's VST3 saved itself in the Coco mix: its header,
    // the bank's, its id; then 128 kept bytes, the chunk's length, the chunk.
    assert_eq!(&component[..16], b"VstW\x00\x00\x00\x08\x00\x00\x00\x01\x00\x00\x00\x00");
    assert_eq!(&component[16..24], b"CcnK\x00\x00\x00\x9e", "152 bytes and the chunk's 6");
    assert_eq!(&component[24..36], b"FBCh\x00\x00\x00\x027H_1");
    assert_eq!(component.len(), 176 + chunk.len());
    assert_eq!(&component[172..176], &6u32.to_be_bytes());
    assert_eq!(&component[176..], b"opaque");
}
