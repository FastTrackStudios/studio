//! Two people's Studios on one project, with the engine: an edit in one
//! appears in the other and in what the engine plays; each undoes only
//! their own steps; and over a network that loses a fifth of everything,
//! a few version exchanges bring every copy to the same project.

use super::common;

use common::{Room, engine, run};
use dioxus::prelude::{ReadableExt, WritableExt};
use item::{Item, ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::{HistoryAction, Project, ProjectState};
use track::{Track, TrackAction, TrackId};

/// A project with two tracks and an item, opened in the engine.
fn song() -> ProjectState {
    ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")],
        [Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0)],
    )
}

fn room(lose_one_in: u64) -> Room {
    let engine = engine();
    engine.project.execute_all(song().building_actions()).expect("the song builds");
    Room::new(engine, lose_one_in)
}

#[test]
fn a_newcomer_gets_the_project_the_engine_has() {
    let mut room = room(0);
    let cody = room.join(1, "Cody");
    room.pump();
    assert_eq!(cody.borrow().project(), song());
}

#[test]
fn an_edit_in_one_appears_in_the_other_and_in_the_engine() {
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();

    run(
        &cody,
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 4.0,
        },
    )
    .expect("the item moves");
    run(
        &cody,
        MixerAction::SetVolume {
            id: StripId::Track(TrackId(1)),
            gain: 0.5,
        },
    )
    .expect("the fader moves");
    run(
        &carter,
        TrackAction::AddTrack {
            track: Track::new(TrackId(3), "Keys"),
        },
    )
    .expect("a track is added");
    room.pump();

    let seen = carter.borrow().project();
    assert_eq!(seen, cody.borrow().project(), "both copies agree");
    let item = seen.items.get(ItemId(10)).expect("the item");
    assert_eq!((item.track, item.position), (TrackId(2), 4.0), "Cody's move is in Carter's copy");
    assert_eq!(seen.mixer.strip(TrackId(1)).gain, 0.5, "and Cody's fader");
    assert!(seen.tracks.get(TrackId(3)).is_some(), "Carter's track is in Cody's copy");
    assert_eq!(room.engine.project.state(), seen, "the engine plays what both see");
}

#[test]
fn each_undoes_their_own_steps_only() {
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    run(
        &cody,
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(1),
            position: 6.0,
        },
    )
    .expect("Cody moves the item");
    room.pump();
    run(
        &carter,
        MixerAction::SetVolume {
            id: StripId::Track(TrackId(2)),
            gain: 0.25,
        },
    )
    .expect("Carter's fader");
    room.pump();

    // Carter undoes: his fader goes back; Cody's move stays.
    run(&carter, HistoryAction::Undo).expect("Carter has a step to undo");
    room.pump();
    let project = cody.borrow().project();
    assert_eq!(
        project.items.get(ItemId(10)).expect("the item").position,
        6.0,
        "Cody's move survives Carter's undo"
    );
    assert_eq!(project.mixer.strip(TrackId(2)).gain, 1.0, "Carter's fader is undone everywhere");

    // Carter has nothing more of his own to undo, and Cody's step is still Cody's.
    assert!(run(&carter, HistoryAction::Undo).is_err(), "nothing of Carter's is left to undo");
    run(&cody, HistoryAction::Undo).expect("Cody undoes his own move");
    room.pump();
    assert_eq!(carter.borrow().project().items.get(ItemId(10)).expect("the item").position, 1.0);
    assert_eq!(room.engine.project.state(), song(), "and the engine follows both undos");
}

#[test]
fn presence_travels_and_is_never_the_documents() {
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    run(
        &cody,
        timeline::TimelineAction::SelectItems {
            items: vec![ItemId(10)],
            how: timeline::Pick::Only,
        },
    )
    .expect("a selection");
    cody.borrow_mut().point(Some(session::Pointer {
        seconds: 3.5,
        track: Some(TrackId(1)),
        tool: timeline::Tool::Pointer,
        down: 0.5,
    }));
    room.now_ms += 200.0;
    cody.borrow_mut().send_presence(room.now_ms);
    room.pump();

    let others = carter.borrow().others();
    assert_eq!(
        others.len(),
        1,
        "Cody is here (the engine's hub never joins the session): {others:?}"
    );
    let presence = &others[0].presence;
    assert_eq!(others[0].author, common::author(1));
    assert_eq!(presence.timeline.items, [ItemId(10)], "Cody's selection");
    assert_eq!(presence.pointer.map(|pointer| pointer.seconds), Some(3.5), "Cody's pointer");
    assert!(
        carter.borrow().timeline().presence.items.is_empty(),
        "Carter's own selection is his"
    );
    assert_eq!(carter.borrow().project(), song(), "and none of it is in the document");
}

/// Who has only the song's chart open (Keyflow) follows our playhead: sent
/// when it starts, moves or stops, and not while it goes on as expected.
#[test]
fn the_playhead_is_sent_as_it_starts_and_stops() {
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let mut seen = |act: Option<transport::TransportAction>| {
        if let Some(act) = act {
            run(&cody, act).expect("the transport does it");
        }
        room.engine.render_wav(256).expect("a block");
        room.now_ms += 200.0;
        cody.borrow_mut().send_presence(room.now_ms);
        room.pump();
        carter.borrow().others()[0].presence.playhead
    };
    assert_eq!(seen(None), None, "at the start, stopped");
    let at = seen(Some(transport::TransportAction::Seek { seconds: 2.0 })).expect("it moved");
    assert!(!at.playing && (at.seconds - 2.0).abs() < 0.01, "{at:?}");
    assert!(seen(Some(transport::TransportAction::Play)).expect("still there").playing);
    assert!(!seen(Some(transport::TransportAction::Stop)).expect("still there").playing);
}

deterministic::test! {
    iterations = 4;
    /// The testing page's shared-state test, through the app: three people
    /// and the engine make random edits over a network that loses one message
    /// in five; then heartbeats (each says what it has, whoever has more
    /// answers) until a round changes nothing. Every copy, and the engine,
    /// ends the same. Who edits what, and which messages are lost, come from
    /// the seed: `SEED=<n>` re-runs one case, `ITERATIONS=<n>` tries more.
    fn everyone_converges_over_a_network_that_loses_a_fifth(seed) {
        converge(seed);
    }
}

fn converge(seed: deterministic::Seed) {
    let engine = engine();
    engine.project.execute_all(song().building_actions()).expect("the song builds");
    let mut room = Room::losing(engine, 5, seed);
    let people: Vec<_> = (1..=3).map(|n| room.join(n, &format!("Person {n}"))).collect();
    // The project's first transfer can be lost too: heartbeats until every
    // newcomer has it, so nobody edits a track they haven't been sent.
    for _ in 0..20 {
        room.heartbeat();
        if people.iter().all(|person| person.borrow().project() == song()) {
            break;
        }
    }
    assert!(
        people.iter().all(|person| person.borrow().project() == song()),
        "every newcomer got the project"
    );
    let mut rng = seed.rng();
    let mut next = move |below: u64| rng.below(below);
    let (edits, mut added) = (120, 0);
    for n in 0..edits {
        let who = &people[next(3) as usize];
        let edit = match next(3) {
            0 => run(
                who,
                MixerAction::SetVolume {
                    id: StripId::Track(TrackId(1 + next(2))),
                    gain: (next(100) as f64) / 100.0,
                },
            ),
            1 => run(
                who,
                ItemAction::MoveItem {
                    id: ItemId(10),
                    track: TrackId(1 + next(2)),
                    position: next(32) as f64,
                },
            ),
            _ => {
                added += 1;
                run(
                    who,
                    TrackAction::AddTrack {
                        track: Track::new(TrackId(100 + n), format!("Track {n}")),
                    },
                )
            }
        };
        edit.expect("every edit is one the contract takes");
        room.pump();
    }
    let lost = room.network.lost();
    let sent_before_repair = room.sent();
    let mut rounds = 0;
    loop {
        rounds += 1;
        // Everyone's copy, the engine's last: repair ends when none changes and all agree.
        let copies = |room: &Room| -> Vec<ProjectState> {
            people
                .iter()
                .map(|person| person.borrow().project())
                .chain([room.engine.project.state()])
                .collect()
        };
        let before = copies(&room);
        room.heartbeat();
        let after = copies(&room);
        if before == after && after.windows(2).all(|pair| pair[0] == pair[1]) {
            break;
        }
        assert!(rounds < 20, "repair finishes");
    }
    let first = people[0].borrow().project();
    for person in &people {
        assert_eq!(person.borrow().project(), first);
    }
    assert_eq!(room.engine.project.state(), first, "the engine plays what everyone sees");
    assert_eq!(first.tracks.len(), 2 + added, "every track anyone added arrived");
    // `sent` counts frames handed to a carrier (most to everyone: three
    // deliveries each); the network counts deliveries lost.
    eprintln!(
        "convergence: {edits} edits by 3 people, the engine following; {lost} deliveries lost of the \
         {sent_before_repair} frames sent (most to 3 others) before repair; {rounds} heartbeat rounds to agree; \
         {} frames sent in all",
        room.sent()
    );
    // At least a tenth of the deliveries (about three a frame) were lost.
    assert!(
        lost * 10 >= sent_before_repair * 3,
        "messages really were lost: {lost} deliveries of {sent_before_repair} frames"
    );
}

/// An action run on the engine directly, the way `engine do`, HTTP and MCP
/// run it (`Engine::run`, a named request), is in an open window's project
/// on the window's next frame: the engine's own document is on the carrier.
#[test]
fn an_action_run_on_the_engine_appears_in_an_open_window() {
    use dioxus::prelude::*;
    let mut room = room(0);
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = common::Window::open(cody.clone(), Some(room.hub.clone()));
    window.tick();

    let request = actions::Request::from_value(
        serde_json::from_value::<action_call::Value>(serde_json::json!({
            "action": "track.rename_track", "id": 2, "name": "Bass DI"
        }))
        .expect("JSON reads as a value"),
    )
    .expect("a named request, as the command line sends it");
    room.engine.run(request).expect("the engine runs it");
    // The window's next frame sends what the engine was told; the frame
    // after takes it in (the loopback carrier is a real socket: wait on
    // what's in flight, bounded).
    window.tick();
    room.network.settle();
    window.tick();

    assert_eq!(cody.borrow().project().tracks.get(TrackId(2)).expect("bass").name, "Bass DI");
    assert_eq!(
        window.does(|screen| screen.project.peek().tracks.get(TrackId(2)).map(|t| t.name.clone())),
        Some("Bass DI".into()),
        "and on screen"
    );
    assert!(
        window.named("lane").iter().any(|lane| lane == "Bass DI"),
        "drawn: its lane is named so"
    );
}

/// What one window shows of another in the arrangement: their edit
/// cursor, time selection, selection and razor areas (presence), and none
/// of their view (zoom, scroll, folds, snap) or their arrangement's style
/// and page, which never leave their window; and none of it is the
/// project's.
#[test]
fn a_second_window_sees_the_others_presence_and_nothing_of_their_view() {
    use timeline::{ArrangementAction, ItemStyle, Pick, Range, RazorArea, TimelineAction};
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    let range = |start: f64, end: f64| Range { start, end };
    // Presence: what Cody is doing.
    run(&cody, TimelineAction::SetEditCursor { at: 1.5 }).expect("the edit cursor");
    run(
        &cody,
        TimelineAction::SetTimeSelection {
            range: Some(range(1.0, 3.0)),
        },
    )
    .expect("a time selection");
    run(
        &cody,
        TimelineAction::SelectItems {
            items: vec![ItemId(10)],
            how: Pick::Only,
        },
    )
    .expect("an item selected");
    run(
        &cody,
        TimelineAction::SelectTracks {
            tracks: vec![TrackId(2)],
            how: Pick::Only,
        },
    )
    .expect("a track selected");
    let area = RazorArea {
        track: TrackId(1),
        range: range(2.0, 4.0),
    };
    run(
        &cody,
        TimelineAction::SetRazor {
            areas: vec![area],
            how: Pick::Only,
        },
    )
    .expect("a razor area");
    // Cody's window's own.
    run(&cody, TimelineAction::SetZoom { zoom: 400.0 }).expect("zoomed");
    run(&cody, TimelineAction::ScrollTo { at: 7.0 }).expect("scrolled");
    run(
        &cody,
        TimelineAction::FoldTrack {
            track: TrackId(1),
            folded: true,
        },
    )
    .expect("folded");
    run(&cody, TimelineAction::SetSnap { on: false }).expect("snap off");
    run(
        &cody,
        ArrangementAction::SetItemStyle {
            style: ItemStyle::Outlined,
        },
    )
    .expect("outlined");
    cody.borrow_mut().send_presence(1_000.0);
    room.pump();

    let carter = carter.borrow();
    let seen = carter
        .others()
        .into_iter()
        .find(|device| device.author.person == session::PersonId(1))
        .expect("Cody, seen by Carter");
    let shown = &seen.presence.timeline;
    assert_eq!(shown, &cody.borrow().timeline().presence, "Carter sees all of Cody's presence");
    // The time selection put the edit cursor at its start.
    assert_eq!((shown.edit_cursor, shown.time_selection), (1.0, Some(range(1.0, 3.0))));
    assert_eq!(
        (shown.items.as_slice(), shown.tracks.as_slice(), shown.razor.as_slice()),
        (&[ItemId(10)][..], &[TrackId(2)][..], &[area][..])
    );
    // Nothing of Cody's view reaches Carter's window, and none of it is the project's.
    assert_eq!(
        carter.timeline(),
        &timeline::Timeline::default(),
        "Carter's own view and presence are untouched"
    );
    assert_eq!(carter.arrangement(), &timeline::Arrangement::default());
    assert_eq!(carter.project(), song(), "a presence and a view change nothing in the project");
    let cody = cody.borrow();
    assert_eq!(
        (cody.timeline().view.zoom, cody.timeline().view.scroll, cody.timeline().view.snap),
        (400.0, 7.0, false),
        "Cody's view is Cody's"
    );
    assert!(cody.timeline().view.is_folded(TrackId(1)));
    assert_eq!(cody.arrangement().item_style, ItemStyle::Outlined);
}

/// A batch in a window (a named history step around twenty edits, as an
/// agent's batch through `studio mcp` opens one) is sent to everyone once,
/// when the step closes: nothing goes out while it's open, the engine
/// takes the whole batch in one update (one rebuild, not twenty), and ends
/// with the project the window has.
#[test]
fn a_batch_in_a_window_is_sent_once_when_its_step_closes() {
    let mut room = room(0);
    let cody = room.join(1, "Cody");
    room.pump();
    let sent = cody.borrow().sent();
    let step = |action: history::HistoryAction| run(&cody, actions::Action::ProjectHistory(action)).expect("the step");
    step(history::HistoryAction::BeginHistoryStep {
        name: "Agent: batch".into(),
        timeout_s: None,
    });
    for n in 0..20 {
        run(
            &cody,
            MixerAction::SetVolume {
                id: StripId::Track(TrackId(1)),
                gain: f64::from(n) / 20.0,
            },
        )
        .expect("the fader moves");
    }
    assert_eq!(cody.borrow().sent(), sent, "nothing sent while the step is open");
    room.pump();
    assert_ne!(
        room.engine.project.state().mixer.strip(TrackId(1)).gain,
        0.95,
        "the engine hasn't the batch yet"
    );
    step(history::HistoryAction::EndHistoryStep {
        discard_if_exclusive: false,
        name: "Agent: batch".into(),
        unfinished: false,
    });
    assert_eq!(cody.borrow().sent(), sent + 1, "the batch, in one update");
    room.pump();
    assert_eq!(
        room.engine.project.state(),
        cody.borrow().project(),
        "the engine has what the window has"
    );
}

/// A finger's drag on a phone's mixer: each move is sent as it's made, so
/// the engine plays it, and one undo takes the whole drag back, the edit
/// before it kept.
#[test]
fn a_fingers_drag_is_heard_as_it_goes_and_is_one_undo() {
    let mut room = room(0);
    let cody = room.join(1, "Cody");
    room.pump();
    let gain_to = |gain: f64| {
        let id = StripId::Track(TrackId(1));
        run(&cody, MixerAction::SetVolume { id, gain }).expect("the fader moves");
    };
    let gain_in = |project: &project::ProjectState| project.mixer.strip(TrackId(1)).gain;
    gain_to(0.8);
    room.pump();
    cody.borrow_mut().drag(true);
    for gain in [0.7, 0.6, 0.5] {
        gain_to(gain);
        room.pump();
        assert_eq!(gain_in(&room.engine.project.state()), gain, "heard as it goes");
    }
    cody.borrow_mut().drag(false);
    gain_to(0.4);
    run(&cody, project::HistoryAction::Undo).expect("the edit after it");
    assert_eq!(gain_in(&cody.borrow().project()), 0.5, "the drag stays");
    run(&cody, project::HistoryAction::Undo).expect("the drag");
    assert_eq!(gain_in(&cody.borrow().project()), 0.8, "one undo takes the drag back");
    run(&cody, project::HistoryAction::Redo).expect("the drag again");
    assert_eq!(gain_in(&cody.borrow().project()), 0.5);
}

/// A best comp lands while a hand holds a fader: the name is the comp's, not
/// the drag's it ends.
#[test]
fn a_step_with_a_name_keeps_it_from_the_drag_it_ends() {
    use crate::studio::Source;
    let mut room = room(0);
    let ann = room.join(1, "Ann");
    room.pump();
    let gain_to = |track: u64, gain: f64| {
        let id = StripId::Track(TrackId(track));
        run(&ann, MixerAction::SetVolume { id, gain }).expect("the fader moves");
    };
    ann.borrow_mut().drag(true);
    gain_to(1, 0.7);
    ann.borrow().source.set(Source::Socket);
    ann.borrow_mut().known_by(Some("Best comp, Bass".into()));
    gain_to(2, 0.5);
    ann.borrow_mut().known_by(None);
    ann.borrow().source.set(Source::Window);
    ann.borrow_mut().drag(false);
    let steps = ann.borrow();
    let words: Vec<_> = steps.steps().iter().map(|step| step.words.as_str()).collect();
    assert_eq!(words.len(), 2, "{words:?}");
    assert!(words[0] != "Best comp, Bass" && words[1] == "Best comp, Bass", "{words:?}");
}

/// A person holds a knob of an effect's window while their agent moves a
/// fader: one undo took back both, called the person's.
#[test]
fn an_agents_edit_in_the_middle_of_a_drag_is_a_step_of_its_own() {
    use crate::steps::By;
    use crate::studio::Source;
    let mut room = room(0);
    let ann = room.join(1, "Ann");
    room.pump();
    let gain_to = |source: Source, track: u64, gain: f64| {
        ann.borrow().source.set(source);
        let id = StripId::Track(TrackId(track));
        run(&ann, MixerAction::SetVolume { id, gain }).expect("the fader moves");
        ann.borrow().source.set(Source::Window);
    };
    let step = |action: history::HistoryAction| {
        ann.borrow().source.set(Source::Socket);
        run(&ann, action).expect("a step");
        ann.borrow().source.set(Source::Window);
    };
    let gains = || [1, 2].map(|track| ann.borrow().state().mixer.strip(TrackId(track)).gain);
    let undone = || {
        run(&ann, HistoryAction::Undo).expect("a step to take back");
        gains()
    };
    let by = || {
        ann.borrow()
            .steps()
            .iter()
            .filter(|line| !line.undone)
            .map(|line| line.by)
            .collect::<Vec<_>>()
    };

    ann.borrow_mut().drag(true);
    ann.borrow_mut().drag(false);
    assert_eq!(by(), [], "pressed and let go: nothing changed");

    ann.borrow_mut().drag(true);
    gain_to(Source::Window, 1, 0.7);
    gain_to(Source::Window, 1, 0.6);
    gain_to(Source::Socket, 2, 0.5);
    gain_to(Source::Window, 1, 0.4);
    gain_to(Source::Window, 1, 0.3);
    ann.borrow_mut().drag(false);
    assert_eq!(by(), [By::You, By::Agent, By::You]);
    assert_eq!(gains(), [0.3, 0.5]);
    assert_eq!(undone(), [0.6, 0.5], "the drag since the agent's");
    assert_eq!(undone(), [0.6, 1.0], "the agent's alone");
    assert_eq!(undone(), [1.0, 1.0], "the drag before it");

    // A batch of its own, begun and ended while the hand still holds.
    ann.borrow_mut().drag(true);
    gain_to(Source::Window, 1, 0.6);
    step(history::HistoryAction::BeginHistoryStep {
        name: "Balance".into(),
        timeout_s: None,
    });
    gain_to(Source::Socket, 2, 0.5);
    gain_to(Source::Socket, 2, 0.4);
    step(history::HistoryAction::EndHistoryStep {
        name: "Balance".into(),
        unfinished: false,
        discard_if_exclusive: false,
    });
    gain_to(Source::Window, 1, 0.4);
    gain_to(Source::Window, 1, 0.3);
    ann.borrow_mut().drag(false);
    assert_eq!(by(), [By::You, By::Agent, By::You]);
    assert_eq!(undone(), [0.6, 0.4], "one step of the hand's");
    assert_eq!(undone(), [0.6, 1.0], "the batch");
    assert_eq!(undone(), [1.0, 1.0]);
}

/// Every step in a window is listed with who made it: yours, a finger's
/// drag as one, an agent's batch as one, each undone in turn; and the
/// engine's history lists them for whoever asks it.
#[test]
fn every_step_says_what_it_did_and_who_made_it() {
    use history::HistoryStore as _;

    use crate::steps::By;
    use crate::studio::Source;
    let mut room = room(0);
    let ann = room.join(1, "Ann");
    ann.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    let listed = || {
        let studio = ann.borrow();
        let lines = studio.steps().iter();
        lines.map(|line| (line.by, line.words.clone(), line.undone)).collect::<Vec<_>>()
    };
    assert_eq!(listed(), [], "opening the song is no step");
    let gain_to = |track: u64, gain: f64| {
        let id = StripId::Track(TrackId(track));
        run(&ann, MixerAction::SetVolume { id, gain }).expect("the fader moves");
    };
    ann.borrow_mut().drag(true);
    gain_to(1, 0.7);
    gain_to(1, 0.5);
    ann.borrow_mut().drag(false);
    let mine = (By::You, "Drums: volume 0.0 \u{2192} -6.0 dB".to_owned(), false);
    assert_eq!(listed().as_slice(), std::slice::from_ref(&mine), "a drag is one step");

    ann.borrow().source.set(Source::Socket);
    let step = |action| run(&ann, action).expect("a step");
    step(history::HistoryAction::BeginHistoryStep {
        name: "Balance".into(),
        timeout_s: None,
    });
    gain_to(1, 1.0);
    gain_to(2, 0.5);
    step(history::HistoryAction::EndHistoryStep {
        name: "Balance".into(),
        unfinished: false,
        discard_if_exclusive: false,
    });
    ann.borrow().source.set(Source::Window);
    let words = "Drums: volume -6.0 \u{2192} 0.0 dB, Bass: volume 0.0 \u{2192} -6.0 dB";
    assert_eq!(
        listed(),
        [mine.clone(), (By::Agent, words.to_owned(), false)],
        "its batch is one step"
    );
    run(&ann, HistoryAction::Undo).expect("the agent's step");
    assert_eq!(listed(), [mine, (By::Agent, words.to_owned(), true)]);

    room.pump();
    let asked = || {
        let query = history::HistoryQuery::ListHistory { offset: 0, limit: None };
        room.engine.history.answer(query)
    };
    let labels = |answer: history::HistoryAnswer| match answer {
        history::HistoryAnswer::History(moments) => moments.moments.len(),
        other => panic!("{other:?}"),
    };
    // Told on a thread of its own.
    let told = (0..500).any(|_| {
        std::thread::park_timeout(std::time::Duration::from_millis(10));
        labels(asked()) >= 3
    });
    assert!(told, "the engine's history has all three: {:?}", asked());
}

/// An agent's step open in a window: another client's isn't begun over it,
/// nor does ending that one end it, and left open it ends by itself, so a
/// person's next undo takes back their own edit and no more.
#[test]
fn a_step_in_a_window_is_ended_by_its_name_or_by_being_left() {
    let mut room = room(0);
    let cody = room.join(1, "Cody");
    room.pump();
    let author = cody.borrow().who().author;
    let at = |now_ms: f64, action: actions::Action| cody.borrow_mut().execute(actions::Request { by: author, action }, now_ms);
    let begin = |name: &str, timeout_s| {
        actions::Action::ProjectHistory(history::HistoryAction::BeginHistoryStep {
            name: name.into(),
            timeout_s,
        })
    };
    let end = |name: &str| {
        actions::Action::ProjectHistory(history::HistoryAction::EndHistoryStep {
            discard_if_exclusive: false,
            name: name.into(),
            unfinished: false,
        })
    };
    let fader = |gain| {
        actions::Action::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(1)),
            gain,
        })
    };
    let gain = || cody.borrow().project().mixer.strip(TrackId(1)).gain;
    at(0.0, begin("Agent: tidy", Some(60.0))).expect("begun");
    at(1_000.0, fader(0.5)).expect("the agent's");
    let refused = at(2_000.0, begin("Batch", None)).unwrap_err();
    assert!(
        matches!(refused, actions::Refusal::ProjectHistory(history::HistoryError::StepOpen { .. })),
        "{refused:?}"
    );
    let refused = at(2_000.0, end("Batch")).unwrap_err();
    assert!(
        matches!(refused, actions::Refusal::ProjectHistory(history::HistoryError::NoOpenStep { .. })),
        "{refused:?}"
    );
    at(30_000.0, fader(0.4)).expect("still in it");
    // Its client forgot it: two minutes on, a person moves the fader.
    at(150_000.0, fader(0.3)).expect("a person's");
    at(151_000.0, fader(0.2)).expect("and again");
    run(&cody, HistoryAction::Undo).expect("undone");
    assert_eq!(gain(), 0.3, "the last edit alone");
    run(&cody, HistoryAction::Undo).expect("undone");
    assert_eq!(gain(), 0.4, "the first");
    run(&cody, HistoryAction::Undo).expect("undone");
    assert_eq!(gain(), 1.0, "and the agent's two as the one step they were");
}

#[test]
fn item_commands_undo_in_the_requesting_window_and_reach_the_other_copy() {
    use serde_json::json;
    let mut room = room(0);
    let editor = room.join(1, "Editor");
    let peer = room.join(2, "Peer");
    room.pump();
    let ask = |value| {
        run(
            &editor,
            actions::Action::from_value(serde_json::from_value(value).unwrap()).unwrap(),
        )
        .unwrap()
    };
    for (id, kind, source, edit) in [
        (
            11,
            "audio",
            "take.wav",
            json!({"action":"audio_item.set_item_gain","id":11,"gain":0.5}),
        ),
        (
            12,
            "video",
            "take.mp4",
            json!({"action":"video_item.set_opacity","id":12,"opacity":0.5}),
        ),
    ] {
        ask(json!({"action":"item.add_item","item":{"id":id,"track":1,"kind":kind,"position":3.0,"length":1.0,"data":{"source":source}}}));
        let before = editor.borrow().project();
        ask(edit);
        let after = editor.borrow().project();
        assert_ne!(before, after);
        for (step, expected) in [(HistoryAction::Undo, before), (HistoryAction::Redo, after)] {
            run(&editor, step).unwrap();
            room.pump();
            assert_eq!(editor.borrow().project(), expected);
            assert_eq!(peer.borrow().project(), expected);
            assert_eq!(room.engine.project.state(), expected);
        }
    }
}

#[test]
fn rename_undo_restores_the_absence_of_a_colour() {
    let mut room = room(0);
    let editor = room.join(1, "Editor");
    room.pump();
    let before = editor.borrow().project();
    let id = TrackId(2);
    assert_eq!(before.mixer.look(id).color, None);
    run(&editor, TrackAction::RenameTrack { id, name: "Drums".into() }).unwrap();
    room.pump();
    let after = room.engine.project.state();
    assert!(after.mixer.look(id).color.is_some());
    for (step, expected) in [(HistoryAction::Undo, before), (HistoryAction::Redo, after)] {
        run(&editor, step).unwrap();
        room.pump();
        assert_eq!(room.engine.project.state(), expected);
        assert_eq!(editor.borrow().project(), expected);
    }
}

/// Carter follows Cody: his window shows Cody's bars at its own width, and
/// goes on where he scrolls himself. Then Cody brings him back.
#[test]
fn one_follows_anothers_view_and_everyone_is_brought_here() {
    use session::PersonId;
    use timeline::TimelineAction;
    let mut room = room(0);
    let (cody, carter) = (room.join(1, "Cody"), room.join(2, "Carter"));
    room.pump();
    cody.borrow_mut().is_drawn(1_000.0);
    carter.borrow_mut().is_drawn(500.0);
    let acts = |who: &std::cell::RefCell<crate::studio::Studio>, action: session::SessionAction| {
        let mut who = who.borrow_mut();
        let by = who.who().author;
        who.execute(actions::Request { by, action: action.into() }, 0.0)
            .expect("they're here");
    };
    let looks = |who: &std::cell::RefCell<crate::studio::Studio>, width: f64| {
        session::follow::Looking::at(&who.borrow().timeline().view, width).expect("drawn")
    };
    let passes = |room: &mut Room| {
        for _ in 0..3 {
            room.now_ms += 200.0;
            for who in [&cody, &carter] {
                who.borrow_mut().send_presence(room.now_ms);
            }
            room.pump();
        }
    };
    passes(&mut room);
    acts(&carter, session::SessionAction::Follow { whom: Some(PersonId(1)) });
    run(&cody, TimelineAction::ScrollTo { at: 40.0 }).expect("a scroll");
    passes(&mut room);
    assert_eq!(looks(&carter, 500.0), looks(&cody, 1_000.0), "the same bars");
    run(&carter, TimelineAction::ScrollTo { at: 2.0 }).expect("a scroll");
    passes(&mut room);
    assert_eq!(carter.borrow().timeline().view.scroll, 2.0, "his own again");
    assert_eq!(cody.borrow().session().follows(PersonId(2)), None, "and everyone knows");
    acts(&cody, session::SessionAction::Gather);
    passes(&mut room);
    assert_eq!(looks(&carter, 500.0), looks(&cody, 1_000.0), "brought here");
}

/// Undo while a hand still holds the fader: what it has done so far goes,
/// and what it does next is a step of its own.
#[test]
fn an_undo_in_the_middle_of_a_drag_takes_back_what_it_has_done_so_far() {
    let mut room = room(0);
    let ann = room.join(1, "Ann");
    room.pump();
    let gain_to = |gain: f64| {
        let id = StripId::Track(TrackId(1));
        run(&ann, MixerAction::SetVolume { id, gain }).expect("the fader moves");
    };
    let gain = || ann.borrow().state().mixer.strip(TrackId(1)).gain;
    gain_to(0.9);
    ann.borrow_mut().drag(true);
    gain_to(0.7);
    gain_to(0.6);
    run(&ann, HistoryAction::Undo).expect("the drag so far");
    assert_eq!(gain(), 0.9);
    gain_to(0.5);
    gain_to(0.4);
    ann.borrow_mut().drag(false);
    run(&ann, HistoryAction::Undo).expect("the drag since");
    assert_eq!(gain(), 0.9);
}

/// Undo where another person has changed part of the step since: theirs
/// stays, and the window says whose and what, once.
#[test]
fn an_undo_says_what_it_left_and_whose_it_is() {
    let mut room = room(0);
    let (ann, bea) = (room.join(1, "Ann"), room.join(2, "Bea"));
    room.pump();
    let id = StripId::Track(TrackId(1));
    ann.borrow_mut().drag(true);
    run(&ann, MixerAction::SetVolume { id, gain: 0.5 }).expect("Ann's fader");
    run(&ann, MixerAction::SetPan { id, pan: -0.5 }).expect("Ann's pan");
    ann.borrow_mut().drag(false);
    room.pump();
    run(&bea, MixerAction::SetVolume { id, gain: 0.8 }).expect("Bea's fader");
    room.pump();

    let mut window = common::Window::open(ann.clone(), None);
    window.does(|screen| screen.run_action(HistoryAction::Undo.into()));
    // Worked out on a thread of its own: drawn once it's there.
    while window.does(|screen| screen.still_working().0) > 0 {
        window.tick();
        std::thread::yield_now();
    }
    let strip = ann.borrow().state().mixer.strip(TrackId(1));
    assert_eq!((strip.gain, strip.pan), (0.8, 0.0));
    let kept = |window: &mut common::Window| window.does(|screen| screen.kept.peek().clone());
    // Frames go by, and what the window does by itself in them (the song
    // fitted to it, a page turned): still there.
    for _ in 0..3 {
        window.tick();
    }
    window.does(|screen| screen.run_action(timeline::TimelineAction::ScrollTo { at: 1.0 }.into()));
    assert_eq!(kept(&mut window).as_deref(), Some("Kept Bea's Drums volume"));
    assert!(window.html().contains("Kept Bea&#39;s Drums volume") || window.html().contains("Kept Bea's Drums volume"));

    // Read and gone, whatever the others do next.
    window.does(|screen| {
        let mut said = screen.kept;
        said.set(None);
    });
    run(&bea, MixerAction::SetPan { id, pan: 0.25 }).expect("Bea's pan");
    room.pump();
    window.tick();
    assert_eq!(kept(&mut window), None);
}
