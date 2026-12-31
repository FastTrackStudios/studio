use std::collections::BTreeSet;
use std::rc::Rc;

use actions::Action;
use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use effect_chains::BlockId;
use mixer::StripId;
use parameters::{Address, Holder, Parameter, ParameterId, Unit};
use project::{ProjectAction, ProjectState, Unwritten};
use timeline::TimelineAction;
use track::{Track, TrackAction, TrackId};

use crate::{Asked, Control, Line, Switch, gone_to, lines, pointed, removed, switched, unwritten};

/// `count` tracks, the first three with a ride on the volume, the second's
/// lane hidden, and a lane of the third's pan with nothing on it.
fn song(count: u64) -> ProjectState {
    let tracks: Vec<ProjectAction> = (1..=count)
        .map(|n| {
            let name = if n == 2 { "Vocal".into() } else { format!("Guitar {n}") };
            TrackAction::AddTrack {
                track: Track::new(TrackId(n), name),
            }
            .into()
        })
        .collect();
    let mut song = ProjectState::default().apply_all(&tracks).expect("tracks");
    let ride = |n: u64| Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(2.0, 0.5)],
        visible: n != 2,
        ..Envelope::new(EnvelopeId(n), Target::Volume(TrackId(n)))
    };
    let bare = Envelope::new(EnvelopeId(9), Target::Pan(TrackId(3)));
    song.automation = Automation::from_envelopes([ride(1), ride(2), ride(3), bare]);
    song
}

/// What every effect here has: 60 knobs.
fn knobs() -> impl Fn(BlockId) -> Option<Rc<Vec<Parameter>>> {
    let many: Rc<Vec<Parameter>> = Rc::new(
        (0..60)
            .map(|n| Parameter::new(n, format!("Knob {n}"), Unit::Percent, 0.0, 1.0, 0.0))
            .collect(),
    );
    move |_| Some(many.clone())
}

fn listed(song: &ProjectState, asked: &Asked) -> Vec<Line> {
    lines(song, asked, &knobs())
}

fn names(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|line| match line {
            Line::Track(heading) => format!("[{}]", heading.name),
            Line::Control(control) => control.name.clone(),
        })
        .collect()
}

fn controls(lines: &[Line]) -> Vec<&Control> {
    lines
        .iter()
        .filter_map(|line| match line {
            Line::Control(control) => Some(control),
            Line::Track(_) => None,
        })
        .collect()
}

#[test]
fn what_has_points_is_listed_first_and_words_find_it_by_track_and_name() {
    let song = song(5);
    let mut asked = Asked::default();
    assert_eq!(
        names(&listed(&song, &asked)),
        ["[Guitar 1]", "Volume", "[Vocal]", "Volume", "[Guitar 3]", "Volume"]
    );
    asked.words = "voc VOL".into();
    assert_eq!(names(&listed(&song, &asked)), ["[Vocal]", "Volume"]);
    asked.words = "voc pan".into();
    assert!(listed(&song, &asked).is_empty(), "its pan has no points");
    asked.all = true;
    let found = names(&listed(&song, &asked));
    assert!(found[0] == "[Vocal]" && found[1].starts_with("Pan"), "{found:?}");
}

#[test]
fn everything_lists_every_track_closed_till_its_pressed() {
    let song = song(5);
    let mut asked = Asked {
        all: true,
        ..Asked::default()
    };
    assert_eq!(listed(&song, &asked).len(), 6, "five tracks and the master");
    asked.turned = BTreeSet::from([StripId::Track(TrackId(4))]);
    let lines = listed(&song, &asked);
    let open = controls(&lines);
    assert!(open.iter().any(|control| control.name == "Mute") && open.iter().all(|control| control.envelope.is_none()));
}

#[test]
fn one_switch_does_one_lane_and_the_headings_all_of_them_as_one_step() {
    let song = song(3);
    let lines = listed(&song, &Asked::default());
    let all = controls(&lines);
    let lanes_up: Action = TimelineAction::ShowAllAutomation { on: true }.into();
    let shown = |id, visible| -> Action {
        AutomationAction::ShowEnvelope {
            id: EnvelopeId(id),
            visible,
        }
        .into()
    };
    // The one that's hidden is shown; then all are, and all go.
    assert_eq!(
        switched(&song, Switch::Show, all.iter().copied(), &knobs()),
        [shown(2, true), lanes_up.clone()]
    );
    assert_eq!(switched(&song, Switch::Show, [all[0]], &knobs()), [shown(1, false)]);
    let clear = switched(&song, Switch::Clear, all.iter().copied(), &knobs());
    assert_eq!(clear.len(), 3, "{clear:?}");
    // One with no envelope gets one, armed.
    let everything = Asked {
        words: "guitar 1 pan".into(),
        all: true,
        ..Asked::default()
    };
    let lines = listed(&song, &everything);
    let pan = controls(&lines)[0];
    let made = switched(&song, Switch::Arm, [pan], &knobs());
    assert!(
        matches!(&made[..], [Action::Automation(AutomationAction::Automate { address, .. }), then] if *then == lanes_up && *address == pan.address),
        "{made:?}"
    );
    assert!(switched(&song, Switch::Bypass, [pan], &knobs()).is_empty());
    assert!(matches!(
        gone_to(&song, all[1], &knobs()).last(),
        Some(Action::Timeline(TimelineAction::SelectTracks { tracks, .. })) if *tracks == [TrackId(2)]
    ));
}

/// A mute's moves aren't written while the song plays: its lane is shown to
/// draw on, not armed, and there's nothing to arm.
#[test]
fn a_control_whose_moves_are_not_written_gets_a_lane_that_is_not_armed() {
    let song = song(1);
    let everything = Asked {
        words: "guitar 1 mute".into(),
        all: true,
        ..Asked::default()
    };
    let lines = listed(&song, &everything);
    let mute = controls(&lines)[0];
    assert_eq!(unwritten(&song, &mute.address, &knobs()), Some(Unwritten::SetOnly));
    assert!(!Switch::Arm.can(mute, Some(Unwritten::SetOnly)));
    assert!(switched(&song, Switch::Arm, [mute], &knobs()).is_empty());
    let shown = switched(&song, Switch::Show, [mute], &knobs());
    assert!(
        matches!(&shown[..], [Action::Automation(AutomationAction::AddEnvelope { envelope }), Action::Timeline(_)]
            if envelope.visible && !envelope.armed && envelope.target == mute.address),
        "{shown:?}"
    );
}

/// No curve moves an effect whose chain plays as one: its parameters get no
/// lane, and one automated before can still be cleared or removed.
#[test]
fn an_effect_in_a_chain_with_two_layers_gets_no_lane() {
    let plain = with_effects(&[3.into()]);
    let with_another_layer = effect_chains::EffectsAction {
        owner: effect_chains::Owner::Track(TrackId(1)),
        action: signal::ChainAction::AddLayer {
            layer: signal::Layer {
                name: "Parallel".into(),
                ..Default::default()
            },
            at: None,
        },
    };
    let as_one = plain.apply(&with_another_layer.into()).expect("a second layer");
    let asked = |words: &str| Asked {
        words: words.into(),
        all: true,
        ..Asked::default()
    };
    let before = listed(&plain, &asked("knob 42"));
    assert_eq!(unwritten(&plain, &controls(&before)[0].address, &knobs()), None);
    let lines = listed(&as_one, &asked("knob 42"));
    let knob = controls(&lines)[0];
    let why = unwritten(&as_one, &knob.address, &knobs());
    assert_eq!(why, Some(Unwritten::InChain));
    assert_eq!(Switch::ALL.map(|which| which.can(knob, why)), [false; 4]);
    for which in Switch::ALL {
        assert!(switched(&as_one, which, [knob], &knobs()).is_empty(), "{which:?}");
    }
    assert!(matches!(
        gone_to(&as_one, knob, &knobs())[..],
        [Action::Timeline(TimelineAction::SelectTracks { .. })]
    ));
    let lines = listed(&as_one, &asked("knob 3"));
    let automated = controls(&lines)
        .into_iter()
        .find(|control| control.envelope.is_some())
        .expect("knob 3");
    let can = Switch::ALL.map(|which| which.can(automated, why));
    assert_eq!(can, [true, automated.armed, true, true], "shown, bypassed and cleared, not armed");
}

/// An effect of ours in another's place: the original keeps its ride, which
/// isn't listed while it's off; the one of ours has its own.
#[test]
fn an_original_that_was_replaced_is_out_of_the_list_with_its_rides() {
    let original = signal::Block {
        unloaded: true,
        ..signal::Block::signal("71", "comp")
    };
    let ours = signal::Block {
        replaces: Some("71".into()),
        ..signal::Block::signal("72", "comp")
    };
    let chain = [original, ours].map(|block| -> ProjectAction {
        effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(TrackId(1)),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        }
        .into()
    });
    let mut song = song(1).apply_all(&chain).expect("the chain");
    let ride = |n: u64, slot: u64| Envelope {
        points: vec![Point::new(0.0, 0.5)],
        ..Envelope::new(EnvelopeId(n), Address::new(Holder::Slot(slot), 3))
    };
    song.automation = Automation::from_envelopes([ride(1, 71), ride(2, 72)]);
    let lines = listed(&song, &Asked::default());
    let of: Vec<_> = controls(&lines).iter().map(|control| control.address.holder).collect();
    assert_eq!(of, [Holder::Slot(72)]);
    assert!(matches!(&lines[0], Line::Track(heading) if heading.automated == 1));
}

/// Track 1 with two effects, `ours` (its parameters known: 0 to 59) in
/// slot 71 and another of it in slot 72, and rides on slot 71.
fn with_effects(on: &[ParameterId]) -> ProjectState {
    let chain = ["71", "72"].map(|id| -> ProjectAction {
        effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(TrackId(1)),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: signal::Block::signal(id, "comp"),
                at: None,
            },
        }
        .into()
    });
    let mut song = song(1).apply_all(&chain).expect("the chain");
    let rides = on.iter().zip(1..).map(|(parameter, n)| Envelope {
        points: vec![Point::new(0.0, 0.5), Point::new(1.0, 0.25)],
        ..Envelope::new(EnvelopeId(n), Address::new(Holder::Slot(71), parameter.clone()))
    });
    song.automation = Automation::from_envelopes(rides);
    song
}

#[test]
fn one_whose_effect_has_no_such_parameter_is_said_to_move_nothing() {
    let on = ["old_gain".into(), 3.into(), automation::SLOT_BYPASS.into(), 60.into()];
    let song = with_effects(&on);
    for all in [false, true] {
        let asked = Asked {
            all,
            turned: BTreeSet::from_iter(all.then_some(StripId::Track(TrackId(1)))),
            ..Asked::default()
        };
        let lines = listed(&song, &asked);
        let gone = controls(&lines).into_iter().filter(|control| control.gone);
        let gone: Vec<_> = gone.map(|control| control.address.parameter.clone()).collect();
        assert_eq!(
            gone,
            [ParameterId::from("old_gain"), ParameterId::from(60)],
            "everything listed: {all}"
        );
        let bypass = controls(&lines).into_iter().find(|control| control.name.ends_with(" / Bypass"));
        assert!(bypass.is_some_and(|control| !control.gone), "everything listed: {all}");
    }
    // Of a plug-in whose parameters aren't known it isn't said.
    let unknown = lines(&song, &Asked::default(), &|_| None);
    assert!(controls(&unknown).iter().all(|control| !control.gone));
}

#[test]
fn it_is_pointed_at_another_parameter_with_its_points_or_removed() {
    let song = with_effects(&["old_gain".into(), 3.into()]);
    let mut asked = Asked {
        pointing: Some(EnvelopeId(1)),
        ..Asked::default()
    };
    let there = listed(&song, &asked);
    let there = controls(&there);
    // The effects' own that aren't automated, its own effect's first.
    assert_eq!(there.len(), 60 - 1 + 60);
    assert!(there[..59].iter().all(|control| control.address.holder == Holder::Slot(71)));
    assert!(there.iter().all(|control| control.envelope.is_none()));
    asked.words = "knob 42".into();
    let found = listed(&song, &asked);
    let to = controls(&found)[0];
    let after = song.apply_all(&edits(pointed(EnvelopeId(1), to))).expect("pointed");
    let moved = after.automation.get(EnvelopeId(1)).expect("still there");
    assert_eq!(moved.target, Address::new(Holder::Slot(71), 42));
    assert_eq!(moved.points, song.automation.get(EnvelopeId(1)).unwrap().points);
    let lines = listed(&after, &Asked::default());
    assert!(controls(&lines).iter().all(|control| !control.gone));
    // Or it goes; and what's picked for one that went lists the song again.
    let lines = listed(&song, &Asked::default());
    let gone = controls(&lines).into_iter().find(|control| control.gone).expect("one");
    assert!(gone.points > 0);
    assert!(removed(gone).is_empty(), "one click must not discard a populated lane");
    let without = song.apply_all(&edits(crate::model::confirmed(gone))).expect("removed");
    assert!(without.automation.get(EnvelopeId(1)).is_none());
    asked.words.clear();
    assert!(matches!(listed(&without, &asked)[0], Line::Track(_)));
}

fn edits(actions: Vec<Action>) -> Vec<ProjectAction> {
    let edits = actions.into_iter().map(|action| match action {
        Action::Automation(action) => ProjectAction::Automation(action),
        other => panic!("not a change of the song: {other:?}"),
    });
    edits.collect()
}

/// 200 tracks searched for one word, everything listed, in one go: the time
/// is said, and it's far under what a hand types at.
#[test]
fn two_hundred_tracks_are_searched_at_once() {
    let song = song(200);
    let asked = Asked {
        words: "pan".into(),
        all: true,
        ..Asked::default()
    };
    let started = std::time::Instant::now();
    let found = listed(&song, &asked);
    let took = started.elapsed();
    assert!(controls(&found).len() >= 200);
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");
}

#[test]
fn a_list_of_shut_tracks_is_counted_in_tracks() {
    let said = [(0, 0), (0, 1), (0, 40), (1, 2), (12, 17)].map(|(parameters, lines)| super::counted(parameters, lines, 0));
    assert_eq!(said, ["0 parameters", "1 track", "40 tracks", "1 parameter", "12 parameters"]);
    assert_eq!(
        [1, 2].map(|gone| super::counted(12, 17, gone)),
        ["12 parameters, 1 moves nothing", "12 parameters, 2 move nothing"]
    );
}
