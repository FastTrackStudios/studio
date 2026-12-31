//! Edits the engine works out (`edit.*`), asked for with a window open: a
//! step of the window's own copy, so its undo takes it back, whoever asked
//! (its own button, or an agent through the control socket).

use std::time::Duration;

use actions::{Action, Request};
use agent_socket::Host as _;
use editing::{ClassLabel, EditGroup, EditGroupId, EditRequest, EditingAction, GroupTrack};
use project::HistoryAction;
use track::{Track, TrackAction, TrackId};

use super::common::{Room, Window, author, engine, run};
use crate::control::{Host, Inbox, Slot};

const GROUP: EditGroupId = EditGroupId(1);

fn place(at: f64) -> Action {
    Action::Edit(EditRequest::AddSnappedEvent {
        group: GROUP,
        class: ClassLabel::new("Kick"),
        at,
        now: false,
        snap: false,
        note: String::new(),
    })
}

#[test]
fn an_edit_an_agent_asks_for_is_the_windows_own_step_to_undo() {
    let engine = engine();
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Someone");
    room.pump();
    let mut group = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    group.tracks = vec![GroupTrack::new(TrackId(900), [ClassLabel::new("Kick")])];
    run(
        &studio,
        TrackAction::AddTrack {
            track: Track::new(TrackId(900), "Kick In"),
        },
    )
    .expect("a track");
    run(&studio, EditingAction::AddEditGroup { group }).expect("a kit");
    let events = {
        let studio = studio.clone();
        move || studio.borrow().project().editing.group(GROUP).expect("the kit").events.len()
    };
    let mut window = Window::open_on(studio.clone(), Some(room.hub.clone()), "Session");
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine,
        shots: None,
        who: None,
    };
    let slot = Slot { inbox, window: 0 };
    // The agent asks from a thread of its own; the window answers between frames.
    let mut ask = |action: Action| {
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            while !asked.is_finished() {
                window.does(|screen| slot.serve(screen, &screen.platform));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            asked.join().expect("answered")
        })
    };
    let answer = ask(place(1.0)).expect("placed").expect("an answer");
    assert_eq!(answer["made"]["editing"], 1, "{answer}");
    ask(place(2.0)).expect("placed");
    assert_eq!(events(), 2);
    ask(Action::History(HistoryAction::Undo)).expect("the last taken back");
    assert_eq!(events(), 1);
    ask(Action::History(HistoryAction::Undo)).expect("and the one before");
    assert_eq!(events(), 0);
    ask(Action::History(HistoryAction::Redo)).expect("made again");
    assert_eq!(events(), 1);
}

/// Run explicitly on an idle machine. The offline render waits for pending media and graph changes.
#[test]
#[ignore = "four minutes of generated audio, wall-clock budgets"]
fn twelve_mics_plan_apply_and_undo() {
    use editing::{Event, EventId, Where};
    use item::{ItemAction, ItemId};
    use std::time::Instant;
    use transport::{Transport as _, TransportAction};

    let dir = tempfile::tempdir().unwrap();
    let engine = engine();
    engine.new_session(&dir.path().join("Kit")).unwrap();
    let ask = |action| engine.run(Request { by: author(1), action }).unwrap();
    let mut kit = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut mic = hound::WavWriter::create(dir.path().join("source.wav"), spec).unwrap();
    // Sixteenth notes at 120 bpm, alternate 12 and 20 ms late.
    // A uniform delay can be fixed with a single slide of each track.
    let delay = |n: i32| if n % 2 == 0 { 576 } else { 960 };
    for frame in 0..240 * 48_000 {
        mic.write_sample(if frame >= 6000 && (0..48).contains(&(frame % 6000 - delay(frame / 6000))) {
            1000i16
        } else {
            0
        })
        .unwrap();
    }
    mic.finalize().unwrap();
    for id in 1..=12 {
        let path = dir.path().join(format!("mic-{id}.wav"));
        std::fs::copy(dir.path().join("source.wav"), &path).unwrap();
        let track = TrackId(id);
        kit.tracks.push(GroupTrack::new(track, [ClassLabel::new("Kick")]));
        ask(TrackAction::AddTrack {
            track: Track::new(track, format!("Mic {id}")),
        }
        .into());
        let item = audio_item::AudioItem::new(&*path.to_string_lossy()).item(ItemId(id), track, 0., 240.);
        ask(ItemAction::AddItem { item }.into());
    }
    kit.events = (1..1920)
        .map(|n| {
            Event::new(
                EventId(format!("hit-{n}")),
                ClassLabel::new("Kick"),
                f64::from(n) * 0.125 + f64::from(delay(n)) / 48_000.,
            )
        })
        .collect();
    ask(EditingAction::AddEditGroup { group: kit }.into());
    ask(Action::Edit(EditRequest::SetUpLanes {
        group: GROUP,
        reset: false,
    }));
    engine.transport.execute(TransportAction::Play).unwrap();
    let hear = || {
        engine.transport.execute(TransportAction::SeekNow { seconds: 1.99 }).unwrap();
        let mut samples = Vec::new();
        engine.render_into(1920, &mut samples).unwrap();
        samples.iter().position(|x| x.abs() > 0.001).expect("a stroke")
    };
    let before = hear();
    let plan = |apply| {
        Action::Edit(EditRequest::Plan {
            group: GROUP,
            place: Where::everywhere(),
            settings: editing::plan::Settings::default(),
            apply,
        })
    };
    let mut room = Room::new(engine.clone(), 0);
    let studio = room.join(1, "Editor");
    studio.borrow_mut().set_recorder(engine.clone());
    room.pump();
    // Use the desktop arrangement worker and the real drawing cache.
    let layout = studio.borrow().layout.clone();
    let mut platform = super::common::platform(studio.clone(), Some(room.hub.clone()), "Session");
    platform.kind = "desktop";
    let screen = platform.screen.clone();
    let mut dom = dioxus::prelude::VirtualDom::new(crate::screen::App).with_root_context(platform);
    dom.rebuild_in_place();
    let mut window = Window {
        dom,
        screen: screen.borrow().clone().unwrap(),
    };
    window.settle();
    let inbox = Inbox::default();
    let host = Host {
        inbox: inbox.clone(),
        windows: 1,
        engine: engine.clone(),
        shots: None,
        who: None,
    };
    let slot = Slot { inbox, window: 0 };
    // The agent asks from a thread of its own; the window answers between frames.
    let cut = || layout.drawn() > 12 * 1000;
    let mut ask = |apply| {
        let action = plan(apply);
        let start = Instant::now();
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| host.run(None, Request { by: author(1), action }));
            let mut shown = None;
            let mut heard = None;
            while !asked.is_finished() {
                window.does(|screen| slot.serve(screen, &screen.platform));
                window.tick();
                if apply && shown.is_none() && cut() {
                    shown = Some(start.elapsed());
                }
                if shown.is_some() && heard.is_none() && hear() < before {
                    heard = Some(start.elapsed());
                }
                assert!(start.elapsed() < Duration::from_secs(60));
                std::thread::park_timeout(Duration::from_millis(1));
            }
            let answer = asked.join().unwrap().unwrap().unwrap();
            eprintln!("apply={apply} shown {shown:?}, heard {heard:?}, answered {:?}", start.elapsed());
            (answer, shown, heard)
        })
    };
    let start = Instant::now();
    let (preview, _, _) = ask(false);
    assert_eq!(preview["report"]["events"], 1919);
    let (applied, shown, heard) = ask(true);
    let total = start.elapsed();
    eprintln!("plan and apply {total:?}, made {}", applied["made"]);
    assert!(applied["made"]["items"].as_u64().unwrap() > 12 * 1000);
    room.pump();
    window.tick();
    let after = hear();
    assert!(after < before, "attack sample {before} moved to {after}");
    let mut undo = Vec::new();
    let mut redo = Vec::new();
    for _ in 0..20 {
        for (direction, expected, measurements) in [(HistoryAction::Undo, before, &mut undo), (HistoryAction::Redo, after, &mut redo)] {
            let start = Instant::now();
            let screen = window.screen.clone();
            window
                .dom
                .in_scope(dioxus::prelude::ScopeId::ROOT, || screen.run_request(Action::History(direction)))
                .unwrap();
            let requested = start.elapsed();
            window.settle();
            while cut() != (direction == HistoryAction::Redo) && start.elapsed() < Duration::from_secs(2) {
                window.tick();
            }
            let is_cut = cut();
            let visible = start.elapsed();
            let mut attack = hear();
            while attack != expected && start.elapsed() < Duration::from_secs(3) {
                window.tick();
                attack = hear();
            }
            let audible = start.elapsed();
            eprintln!("{direction:?} request {requested:?} visible {visible:?} cut={is_cut}, heard {audible:?}, sample {attack}");
            assert_eq!(is_cut, direction == HistoryAction::Redo);
            assert_eq!(attack, expected);
            measurements.push(audible);
            while window.does(|screen| screen.still_working().0) > 0 {
                window.tick();
                assert!(start.elapsed() < Duration::from_secs(60));
            }
            room.pump();
            window.tick();
            assert_eq!(hear(), expected);
            eprintln!("confirmed {:?}", start.elapsed());
        }
    }
    undo.sort();
    redo.sort();
    eprintln!("undo p95 {:?}, redo p95 {:?}", undo[18], redo[18]);
    assert!(total < Duration::from_secs(60));
    let budget = Duration::from_millis(50);
    assert!(undo[18] <= budget && redo[18] <= budget);
    assert!(shown.unwrap() <= budget && heard.unwrap() <= budget);
}
