extern crate std;

use alloc::{string::ToString, vec};

use super::{OutputAction::*, *};

fn sacn(universe: u16) -> Output {
    Output::new(universe, OutputKind::Sacn(Sacn::default()))
}

fn artnet(net: u8, subnet: u8, universe: u8) -> OutputKind {
    OutputKind::Artnet(Artnet {
        net,
        subnet,
        universe,
        broadcast: true,
        unicast: vec![],
    })
}

fn outputs() -> Outputs {
    Outputs::default().apply(&AddOutput { output: sacn(1) }).unwrap()
}

#[test]
fn outputs_come_and_go() {
    let both = Output {
        kinds: vec![OutputKind::Sacn(Sacn::default()), artnet(0, 0, 1)],
        ..sacn(2)
    };
    let more = outputs().apply(&AddOutput { output: both.clone() }).unwrap();
    assert_eq!(more.all().count(), 2);
    let replaced = more
        .apply(&ReplaceOutput {
            output: Output { max_hz: 30.0, ..both },
        })
        .unwrap();
    assert_eq!(replaced.get(2).unwrap().max_hz, 30.0);
    let off = replaced.apply(&SetUniverseEnabled { universe: 2, enabled: false }).unwrap();
    assert!(!off.get(2).unwrap().enabled);
    let desk_off = off.apply(&SetEnabled { enabled: false }).unwrap();
    assert!(!desk_off.enabled);
    let fewer = desk_off.apply(&RemoveOutput { universe: 1 }).unwrap();
    assert!(fewer.get(1).is_none());
}

#[test]
fn each_refusal_says_why() {
    let refused = |output: Output| outputs().apply(&AddOutput { output }).unwrap_err();
    assert_eq!(refused(sacn(0)), OutputError::BadUniverse { universe: 0 });
    assert_eq!(refused(sacn(64_000)), OutputError::BadUniverse { universe: 64_000 });
    assert_eq!(refused(sacn(1)), OutputError::UniverseTaken { universe: 1 });
    assert_eq!(refused(Output { max_hz: 60.0, ..sacn(3) }), OutputError::BadRate { hz: 60.0 });
    assert_eq!(refused(Output { keepalive_hz: 0.0, ..sacn(3) }), OutputError::BadRate { hz: 0.0 });
    assert_eq!(refused(Output { kinds: vec![], ..sacn(3) }), OutputError::NoProtocol { universe: 3 });
    assert_eq!(
        refused(Output {
            kinds: vec![artnet(0, 0, 0), artnet(0, 0, 1)],
            ..sacn(3)
        }),
        OutputError::TwoOfOneProtocol { universe: 3 }
    );
    assert_eq!(
        refused(Output::new(
            3,
            OutputKind::Sacn(Sacn {
                priority: 201,
                ..Sacn::default()
            })
        )),
        OutputError::BadPriority { priority: 201 }
    );
    assert_eq!(
        refused(Output::new(3, artnet(128, 0, 0))),
        OutputError::BadPortAddress {
            net: 128,
            subnet: 0,
            universe: 0
        }
    );
    assert_eq!(outputs().apply(&RemoveOutput { universe: 9 }), Err(OutputError::NoSuchUniverse { universe: 9 }));
    assert_eq!(
        outputs().apply(&ReplaceOutput { output: sacn(9) }),
        Err(OutputError::NoSuchUniverse { universe: 9 })
    );
}

/// Moved from `dmx-artnet` (`rate_limiter_caps_at_44_hz_and_keeps_alive_at_1_hz`),
/// in seconds instead of `Instant`s.
#[test]
fn the_rate_rule_caps_changes_and_keeps_alive() {
    let mut limiter = Limiter::new(44.0, 1.0);
    let (a, b) = ([0; CHANNELS], [1; CHANNELS]);
    assert!(limiter.should_send(&a, 0.0), "the first frame always goes");
    assert!(!limiter.should_send(&a, 0.01), "unchanged, not due");
    assert!(!limiter.should_send(&b, 0.01), "changed, but too soon");
    assert!(limiter.should_send(&b, 1.0 / 44.0), "changed, the window is open");
    assert!(!limiter.should_send(&b, 0.5));
    assert!(limiter.should_send(&b, 1.0 / 44.0 + 1.0), "kept alive after a second");
}

/// Moved from `dmx-artnet` (`a_change_that_arrived_too_soon_is_not_lost_when_the_frame_reverts`).
#[test]
fn a_change_that_came_too_soon_is_still_owed() {
    let mut limiter = Limiter::new(44.0, 1.0);
    let (a, b) = ([0; CHANNELS], [1; CHANNELS]);
    assert!(limiter.should_send(&a, 0.0));
    assert!(!limiter.should_send(&b, 0.001));
    assert!(limiter.should_send(&a, 0.03), "b was owed; the window opened, so the frame goes");
    limiter.reset();
    assert!(limiter.should_send(&a, 0.031), "a reset sends at once");
}

#[test]
fn the_summary_line_reads_as_before() {
    let summary = OutputSummary {
        enabled: true,
        protocols: vec!["sACN".to_string()],
        universes: 4,
        hz: 44.0,
        error: None,
        lines: vec![],
    };
    assert_eq!(summary.line(), "OUT sACN ×4 44Hz");
    assert_eq!(OutputSummary::default().line(), "OUT off");
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["add_output", "replace_output", "remove_output", "set_universe_enabled", "set_enabled"] {
        assert!(schema.contains(name), "{name}");
    }
}

#[test]
fn reads_are_named_as_the_action_table_names_them() {
    let text = |read: OutputRead| serde_json::to_string(&read).unwrap();
    assert_eq!(text(OutputRead::ListOutputs), r#"{"action":"list_outputs"}"#);
    assert_eq!(text(OutputRead::OutputStatus), r#"{"action":"output_status"}"#);
    let schema = serde_json::to_string(&read_schema()).unwrap();
    assert!(schema.contains("list_outputs") && schema.contains("output_status"));
}
