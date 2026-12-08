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
    let json = serde_json::to_string(&change).unwrap();
    assert_eq!(serde_json::from_str::<ParameterChange>(&json).unwrap(), change);
}
