use std::collections::BTreeSet;
use std::rc::Rc;

use actions::Action;
use automation::{Automation, AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use mixer::StripId;
use parameters::{Address, Holder, Parameter, Unit};
use project::{ProjectAction, ProjectState};
use timeline::TimelineAction;
use track::{Track, TrackAction, TrackId};

use crate::{Asked, Control, Line, Switch, gone_to, lines, switched};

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

fn listed(song: &ProjectState, asked: &Asked) -> Vec<Line> {
    let many: Rc<Vec<Parameter>> = Rc::new(
        (0..60)
            .map(|n| Parameter::new(n, format!("Knob {n}"), Unit::Percent, 0.0, 1.0, 0.0))
            .collect(),
    );
    lines(song, asked, &|_| Some(many.clone()))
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
        switched(&song, Switch::Show, all.iter().copied()),
        [lanes_up.clone(), shown(2, true)]
    );
    assert_eq!(switched(&song, Switch::Show, [all[0]]), [shown(1, false)]);
    let clear = switched(&song, Switch::Clear, all.iter().copied());
    assert_eq!(clear.len(), 3, "{clear:?}");
    // One with no envelope gets one, armed.
    let everything = Asked {
        words: "guitar 1 pan".into(),
        all: true,
        ..Asked::default()
    };
    let lines = listed(&song, &everything);
    let pan = controls(&lines)[0];
    let made = switched(&song, Switch::Arm, [pan]);
    assert!(
        matches!(&made[..], [first, Action::Automation(AutomationAction::Automate { address, .. })] if *first == lanes_up && *address == pan.address),
        "{made:?}"
    );
    assert!(switched(&song, Switch::Bypass, [pan]).is_empty());
    assert!(matches!(
        gone_to(&song, all[1]).last(),
        Some(Action::Timeline(TimelineAction::SelectTracks { tracks, .. })) if *tracks == [TrackId(2)]
    ));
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
    let said = [(0, 0), (0, 1), (0, 40), (1, 2), (12, 17)].map(|(parameters, lines)| super::counted(parameters, lines));
    assert_eq!(said, ["0 parameters", "1 track", "40 tracks", "1 parameter", "12 parameters"]);
}
