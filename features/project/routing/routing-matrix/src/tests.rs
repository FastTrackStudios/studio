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

fn names<T>(heads: &[Head<T>]) -> Vec<&str> {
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
        names(&shown.columns[..3]),
        ["Master", "Drums", "Verb"],
        "the folder, and the track sent to"
    );
    assert_eq!(
        names(&matrix(&project, "", true).columns[..5]),
        ["Master", "Drums", "Kick", "Snare", "Verb"]
    );
    assert_eq!(names(&matrix(&project, " SN", false).rows), ["Snare"]);
    let line = |row: usize| {
        shown
            .columns
            .iter()
            .take(3)
            .map(|column| column.id.cell(&project, shown.rows[row].id))
            .collect::<Vec<_>>()
    };
    let snare = line(2);
    assert_eq!(snare[0], Cell::Nothing, "it reaches the master through its folder");
    assert_eq!(snare[1], Cell::Parent { on: true });
    assert_eq!(snare[2], Cell::Send(mixer_view_model::sends::out_of(&project, SNARE).remove(0)));
    assert!(says(&snare[2], "Snare", "Verb").starts_with("Snare sends to Verb at -6.0 dB: "));
    assert_eq!(line(0), [Cell::Parent { on: true }, Cell::Nothing, Cell::Open]);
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
    let effect = Send {
        output: Some(false),
        ..Send::to_track(SendId(8), KICK, VERB)
    };
    assert_eq!(sent.routing.send(SendId(8)), Some(&effect));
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
    assert_eq!(
        press(&two, SNARE.into(), VERB.into()),
        Press::List(SNARE),
        "its sends listed instead"
    );
}

/// A track in a folder that's sent to it as well goes there two ways, and
/// one taken out of a folder that feeds it can't be put back.
#[test]
fn a_folder_reached_twice_says_so_and_one_that_would_feed_back_is_marked() {
    let project = project();
    let add = |id, from, to| {
        ProjectAction::from(RoutingAction::AddSend {
            send: Send::to_track(SendId(id), from, to),
        })
    };
    let twice = project.apply(&add(8, KICK, DRUMS)).expect("a send beside the folder");
    assert_eq!(cell(&twice, KICK.into(), DRUMS.into()), Cell::Several(2));
    let apart = after(&project, &done(&project, KICK, DRUMS))
        .apply(&add(8, DRUMS, KICK))
        .expect("no loop with the folder off");
    assert_eq!(cell(&apart, KICK.into(), DRUMS.into()), Cell::FeedsBack);
    assert_eq!(press(&apart, KICK.into(), DRUMS.into()), Press::Nothing);
    assert!(
        apart.apply(&RoutingAction::SetParentSend { track: KICK, on: true }.into()).is_err(),
        "as the routing refuses it"
    );
}

#[test]
fn a_level_is_dragged_along_the_faders_taper_and_nudged_a_decibel() {
    let db = |gain: f64| 20.0 * gain.log10();
    assert_eq!(level(0.5, 0.0, false), 0.5, "held still it stays");
    let (coarse, fine) = (level(1.0, -10.0, false), level(1.0, -10.0, true));
    assert!(coarse < fine && fine < 1.0, "{coarse} {fine}");
    assert!((level(coarse, 10.0, false) - 1.0).abs() < 1e-9, "and back");
    assert_eq!(
        (level(1.0, -9_999.0, false), level(1.0, 9_999.0, false)),
        (0.0, routing::MAX_GAIN.min(mixer_view_model::fader::gain(1.0)))
    );
    assert!((db(nudged(1.0, false, false)) + 1.0).abs() < 1e-9 && (db(nudged(1.0, true, true)) - 0.1).abs() < 1e-9);
    assert!(nudged(0.0, true, false) > 0.0, "up from silence");
}

/// A session of 150 tracks draws the cells in view, and scrolls no further
/// than its last.
#[test]
fn only_the_cells_in_view_are_worked_out() {
    let big = Matrix {
        rows: heads(150),
        columns: heads(40)
            .into_iter()
            .map(|h| Head {
                id: To::Strip(h.id),
                name: h.name,
                colour: h.colour,
                depth: h.depth,
            })
            .collect(),
    };
    let window = Window {
        at: (0.0, 0.0),
        room: (300.0, 200.0),
        cell: (68.0, 32.0),
    };
    assert_eq!(window.shown(&big), (0..5, 0..7));
    let end = window.scrolled((99_999.0, 99_999.0), &big);
    assert_eq!(end.at, (40.0 * 68.0 - 300.0, 150.0 * 32.0 - 200.0));
    assert_eq!(end.shown(&big), (35..40, 143..150));
    assert_eq!(end.scrolled((-99_999.0, -99_999.0), &big), window);
    assert_eq!(window.showing((2, 3)), window, "in view already");
    assert_eq!(window.showing((10, 20)).at, (11.0 * 68.0 - 300.0, 21.0 * 32.0 - 200.0));
    assert_eq!(end.showing((0, 149)).at, (0.0, end.at.1));
    assert_eq!(window.shown(&Matrix::default()), (0..0, 0..0));
}

fn heads(count: u64) -> Vec<Head> {
    (1..=count)
        .map(|id| Head {
            id: TrackId(id).into(),
            name: format!("Track {id}"),
            colour: None,
            depth: 0,
        })
        .collect()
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
    let cell = |(from, to): (StripId, StripId)| format!("[data-routing-cell=\"{}:{}\"]", key_of(from), key_of(to));
    click(&mut window, "[data-routing-cell=\"2:out-3-4\"]");
    let routed = after(&project(), &sent.0.take()[0]);
    assert!(routed.routing.parent_send(KICK));
    assert!(matches!(
        routed.routing.sends_from(KICK).next().unwrap().to,
        routing::Destination::Hardware {
            outputs: routing::Channels { start: 2, count: 2 }
        }
    ));
    click(&mut window, &cell(at(KICK, VERB)));
    assert_eq!(sent.0.take(), [done(&project(), KICK, VERB)]);
    click(&mut window, &cell(at(SNARE, VERB)));
    assert!(sent.0.borrow().is_empty(), "opened, not taken off");
    assert!(window.find("[data-menu-item=Muted]").is_some(), "its list, over the matrix");
    click(&mut window, "[data-menu-item=Remove]");
    assert_eq!(sent.0.take(), [RoutingAction::RemoveSend { id: SendId(7) }.into()]);
    assert!(window.find("[data-menu]").is_none(), "picked: the list shut");
}

/// The same by a drag and by the keys: a send's level set once as it's let
/// go, the cursor walked to a cell and Enter pressing it.
#[test]
fn a_send_is_dragged_to_a_level_and_the_keys_do_the_same() {
    let sent = Sent::default();
    let mut window = Headless::new(
        VirtualDom::new_with_props(Bench, BenchProps { sent: sent.clone() }),
        (900, 500),
        0.0,
    );
    window.settle(0.0);
    let on = format!("[data-routing-cell=\"{}:{}\"]", key_of(SNARE.into()), key_of(VERB.into()));
    let from = window.middle(&on).expect("the snare's send");
    window.down(from, 100.0);
    window.move_to((from.0, from.1 - 20.0), true, 120.0);
    window.move_to((from.0, from.1 - 30.0), true, 140.0);
    window.settle(150.0);
    assert!(sent.0.borrow().is_empty(), "drawn as it's dragged, written as it's let go");
    window.up((from.0, from.1 - 30.0), 160.0);
    window.settle(170.0);
    assert_eq!(
        sent.0.take(),
        [RoutingAction::SetSendLevel {
            id: SendId(7),
            gain: level(0.5, 30.0, false)
        }
        .into()]
    );
    assert!(window.find("[data-menu]").is_none(), "a drag opens nothing");

    // The cursor is on the cell pressed: up to the kick's, and sent there.
    for key in ["-", "ArrowUp", "Enter"] {
        window.key(key, 300.0);
        window.settle(320.0);
    }
    assert_eq!(
        sent.0.take(),
        [
            RoutingAction::SetSendLevel {
                id: SendId(7),
                gain: nudged(0.5, false, false)
            }
            .into(),
            done(&project(), KICK, VERB)
        ]
    );
}
#[test]
fn mono_hardware_sends_reopen_on_their_own_channel() {
    let p = project();
    let target = To::Hardware(routing::Channels { start: 3, count: 1 });
    let Press::Do(add) = target.press(&p, KICK.into()) else { panic!() };
    let wired = after(&p, &add);
    assert_eq!(
        target.press(&wired, KICK.into()),
        Press::Open(wired.routing.sends_from(KICK).next().unwrap().id)
    );
    assert_eq!(matrix(&wired, "", false).columns.iter().filter(|c| c.id == target).count(), 1);
    assert_eq!(
        To::Hardware(routing::Channels { start: 2, count: 2 }).cell(&wired, KICK.into()),
        Cell::Open
    );
}
