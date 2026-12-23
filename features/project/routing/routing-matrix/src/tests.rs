//! The matrix with plain values, every gesture as the action it sends, and
//! the table drawn and pressed with no screen.

use std::{cell::RefCell, rc::Rc};

use actions::Action;
use dioxus::prelude::*;
use headless_window::Headless;
use mixer::StripId;
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, Send, SendId};
use track::{Track, TrackId};

use super::*;

const DRUMS: TrackId = TrackId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const VERB: TrackId = TrackId(4);

/// Drums over a kick and a snare, and a reverb the snare sends to at half.
fn project() -> ProjectState {
    let within = |id, name: &str| Track {
        parent: Some(DRUMS),
        ..Track::new(id, name)
    };
    let tracks = [
        Track::new(DRUMS, "Drums"),
        within(KICK, "Kick"),
        within(SNARE, "Snare"),
        Track::new(VERB, "Verb"),
    ];
    let send = Send {
        gain: 0.5,
        ..Send::to_track(SendId(7), SNARE, VERB)
    };
    ProjectState::from_parts(tracks, [])
        .apply(&RoutingAction::AddSend { send }.into())
        .expect("sends")
}

fn names(heads: &[Head]) -> Vec<&str> {
    heads.iter().map(|head| head.name.as_str()).collect()
}

/// What a press where `from` meets `to` does now.
fn done(project: &ProjectState, from: impl Into<StripId>, to: impl Into<StripId>) -> Action {
    match press(project, from.into(), to.into()) {
        Press::Do(action) => action,
        other => panic!("an action: {other:?}"),
    }
}

fn at(from: TrackId, to: TrackId) -> (StripId, StripId) {
    (from.into(), to.into())
}

fn after(project: &ProjectState, action: &Action) -> ProjectState {
    let action = action.project().expect("the project's");
    project.apply(&action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

#[test]
fn every_track_is_a_row_and_what_takes_sound_a_column() {
    let project = project();
    let shown = matrix(&project, "", false);
    assert_eq!(names(&shown.rows), ["Drums", "Kick", "Snare", "Verb"]);
    assert_eq!(
        names(&shown.columns),
        ["Master", "Drums", "Verb"],
        "the folder, and the track sent to"
    );
    assert_eq!(
        names(&matrix(&project, "", true).columns),
        ["Master", "Drums", "Kick", "Snare", "Verb"]
    );
    assert_eq!(names(&matrix(&project, " SN", false).rows), ["Snare"]);
    let snare = &shown.cells[2];
    assert_eq!(snare[0], Cell::Nothing, "it reaches the master through its folder");
    assert_eq!(snare[1], Cell::Parent { on: true });
    assert_eq!(snare[2], Cell::Send(mixer_view_model::sends::out_of(&project, SNARE).remove(0)));
    assert!(says(&snare[2], "Snare", "Verb").starts_with("Snare sends to Verb at -6.0 dB: "));
    assert_eq!(shown.cells[0], [Cell::Parent { on: true }, Cell::Nothing, Cell::Open]);
}

/// The cells marked as feeding back are exactly those the routing refuses.
#[test]
fn a_feedback_cell_is_refused_before_the_click() {
    let project = project();
    let mut fed_back = 0;
    for from in [DRUMS, KICK, SNARE, VERB] {
        for to in [DRUMS, KICK, SNARE, VERB] {
            let add = ProjectAction::from(RoutingAction::AddSend {
                send: Send::to_track(SendId(99), from, to),
            });
            let (cell, refused) = (cell(&project, from.into(), to.into()), project.apply(&add).is_err());
            match cell {
                Cell::FeedsBack => assert!(refused, "{from:?} to {to:?}"),
                Cell::Open => assert!(!refused, "{from:?} to {to:?}"),
                _ => continue,
            }
            fed_back += usize::from(refused);
            assert_eq!(press(&project, from.into(), to.into()) == Press::Nothing, refused);
        }
    }
    assert_eq!(fed_back, 3, "the drums to what's in them, the reverb to the snare");
}

#[test]
fn a_press_sends_opens_a_send_and_switches_the_folder() {
    let project = project();
    let sent = after(&project, &done(&project, KICK, VERB));
    assert_eq!(sent.routing.send(SendId(8)), Some(&Send::to_track(SendId(8), KICK, VERB)));
    assert_eq!(
        press(&project, SNARE.into(), VERB.into()),
        Press::Open(SendId(7)),
        "a send is changed or taken off from its list"
    );
    let apart = after(&project, &done(&project, KICK, DRUMS));
    assert!(!apart.routing.parent_send(KICK));
    assert_eq!(cell(&apart, KICK.into(), DRUMS.into()), Cell::Parent { on: false });
    let unheard = after(&project, &done(&project, VERB, StripId::MASTER));
    assert!(!unheard.routing.parent_send(VERB));
    // Two sends to one place: no one of them is the cell's.
    let two = project
        .apply(
            &RoutingAction::AddSend {
                send: Send::to_track(SendId(8), SNARE, VERB),
            }
            .into(),
        )
        .expect("sends");
    assert_eq!(cell(&two, SNARE.into(), VERB.into()), Cell::Several(2));
    assert_eq!(press(&two, SNARE.into(), VERB.into()), Press::Nothing);
}

/// What a cell says of a send that isn't plain: the channels it lands on,
/// or that it is MIDI and has no level.
#[test]
fn a_send_onto_other_channels_and_one_of_midi_say_so() {
    let to = routing::Destination::Track {
        track: VERB,
        channels: mixer_view_model::sends::ASIDE,
    };
    let aside = Send::new(SendId(8), KICK, to);
    let midi = Send {
        audio: None,
        midi: Some(routing::MidiRoute::default()),
        ..aside.clone()
    };
    for (send, said) in [
        (aside, "Kick sends to Verb at 0.0 dB, onto its channels 3/4: "),
        (midi, "Kick sends its MIDI to Verb: "),
    ] {
        let project = project().apply(&RoutingAction::AddSend { send }.into()).expect("sends");
        let cell = cell(&project, KICK.into(), VERB.into());
        assert!(says(&cell, "Kick", "Verb").starts_with(said), "{}", says(&cell, "Kick", "Verb"));
    }
}

/// What the matrix sent, every call.
#[derive(Clone, Default)]
struct Sent(Rc<RefCell<Vec<Action>>>);

impl PartialEq for Sent {
    fn eq(&self, other: &Sent) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Props, Clone, PartialEq)]
struct BenchProps {
    sent: Sent,
}

#[allow(non_snake_case)]
fn Bench(props: BenchProps) -> Element {
    let sent = props.sent.clone();
    rsx! {
        div { style: "width:900px; height:500px; display:flex;",
            RoutingMatrix { project: project(), execute: move |actions: Vec<Action>| sent.0.borrow_mut().extend(actions) }
        }
    }
}

#[test]
fn a_cell_pressed_sends_and_a_sends_list_sets_its_level_or_takes_it_off() {
    let sent = Sent::default();
    let mut window = Headless::new(
        VirtualDom::new_with_props(Bench, BenchProps { sent: sent.clone() }),
        (900, 500),
        0.0,
    );
    window.settle(0.0);
    let mut now = 0.0;
    let mut click = |window: &mut Headless, selector: &str| {
        now += 700.0;
        let at = window.middle(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        window.down(at, now);
        window.up(at, now + 10.0);
        window.settle(now + 30.0);
    };
    let cell = |(from, to): (StripId, StripId)| format!("[data-routing-cell={}:{}]", key_of(from), key_of(to));
    click(&mut window, &cell(at(KICK, VERB)));
    assert_eq!(sent.0.take(), [done(&project(), KICK, VERB)]);
    click(&mut window, &cell(at(SNARE, VERB)));
    assert!(sent.0.borrow().is_empty(), "opened, not taken off");
    assert!(window.find("[data-menu-item=Muted]").is_some(), "its list, over the matrix");
    click(&mut window, "[data-menu-item=Remove]");
    assert_eq!(sent.0.take(), [RoutingAction::RemoveSend { id: SendId(7) }.into()]);
    assert!(window.find("[data-menu]").is_none(), "picked: the list shut");
}
