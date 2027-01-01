//! The audio editor in the window: a double-click opens it on the kit, its
//! keys are the keymap's, and what it asks for is done.

use super::common;

use audio_editor::{AudioEditorAction, EditTool};
use audio_item::AudioItem;
use common::{Room, Window, engine};
use dioxus::prelude::ReadableExt as _;
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline_view_model::tools::Opens;
use track::{Track, TrackId};

fn room() -> Room {
    let engine = engine();
    let audio = |id: u64, track: u64| Item {
        data: AudioItem::new("Media/kick.wav").to_data(),
        ..Item::new(ItemId(id), TrackId(track), audio_item::KIND, 0.0, 8.0)
    };
    let inside = |id: u64, name: &str| Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(id), name)
    };
    let song = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Kick In"),
            inside(3, "Snare Top"),
            Track::new(TrackId(4), "Bass"),
        ],
        [audio(20, 2), audio(30, 3), audio(40, 4)],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, 0)
}

fn key(window: &mut Window, keys: &str) -> bool {
    let chord = key_bindings::Keys::parse(keys).expect("keys").0.remove(0);
    window.does(|screen| {
        screen.key_in(key_bindings::Context::Custom(audio_editor_view::CONTEXT.to_owned()));
        screen.key(chord, false, false)
    })
}

/// The editor's lanes given a size: nothing is painted here.
fn sized(window: &mut Window) {
    window.settle();
    assert!(
        window.does(|screen| screen.audio_remote.sized((1000.0, 600.0))),
        "the editor's shown"
    );
    window.settle();
}

/// The right button pressed and let go at `at`: its menu.
fn right_press(window: &mut Window, at: tool::Point) {
    use tool_host::host::Raw;
    let held = tool::Held::default();
    let button = tool::Button::Right;
    for raw in [
        Raw::Down {
            at,
            button,
            clicks: 1,
            held,
        },
        Raw::Up { at, held },
    ] {
        assert!(window.does(|screen| screen.audio_remote.feed(&raw)), "the editor's shown");
        window.settle();
    }
}

/// The left button pressed at `from` and let go at `to`.
fn drag(window: &mut Window, from: tool::Point, to: tool::Point) {
    use tool_host::host::Raw;
    let held = tool::Held::default();
    let press = Raw::Down {
        at: from,
        held,
        button: tool::Button::Left,
        clicks: 1,
    };
    for raw in [press, Raw::Move { at: to, held }, Raw::Up { at: to, held }] {
        window.does(|screen| screen.audio_remote.feed(&raw));
    }
    window.settle();
}

/// The lanes drawn now, by name.
fn lanes(window: &mut Window) -> Vec<String> {
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("the editor's drawn");
    drawn.of_kind("audio-lane").map(|lane| lane.text("name").to_owned()).collect()
}

fn wide(window: &mut Window) -> f64 {
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("the editor's drawn");
    drawn.of_kind("audio-item").next().map_or(0.0, |item| item.rect.w)
}

#[test]
fn a_double_click_opens_the_kit_and_never_hides_the_editor() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    assert!(window.html().contains(r#"data-midi-editor="none""#), "nothing open");

    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    assert!(window.html().contains(r#"data-audio-editor="Drums""#), "the folder's mics");
    assert_eq!(lanes(&mut window), ["Kick In", "Snare Top"]);

    window.does(|screen| screen.open_editor(Opens::Item(ItemId(40))));
    window.settle();
    assert!(window.html().contains(r#"data-audio-editor="Bass""#), "still there, on the bass");
    assert_eq!(lanes(&mut window), ["Bass"]);
}

#[test]
fn its_keys_are_the_keymaps_and_a_click_in_it_picks_and_seeks() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(ItemId(20))));
    sized(&mut window);
    let before = wide(&mut window);
    assert!(before > 0.0, "drawn");
    assert!(key(&mut window, "="), "the keymap's");
    window.settle();
    assert!((wide(&mut window) / before - 1.5).abs() < 1e-6, "nearer");

    let at = {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        let lane = drawn.of_kind("audio-lane").nth(1).expect("the snare").rect;
        tool::Point {
            x: lane.w / 2.0,
            y: lane.y + lane.h / 2.0,
        }
    };
    drag(&mut window, at, at);
    let picked: Vec<u64> = cody.borrow().timeline().presence.items.iter().map(|item| item.0).collect();
    assert_eq!(picked, [20, 30], "both mics' items at that moment");
}

#[test]
fn an_agents_request_does_what_the_key_does_and_says_when_nothing_is_shown() {
    use audio_editor::{AudioEditorError, AudioKey};
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    let refused = window.does(|screen| screen.run_request(AudioKey::ZoomIn.into()));
    assert!(
        matches!(refused, Err(actions::Refusal::AudioEditor(AudioEditorError::NotShown))),
        "{refused:?}"
    );

    window.does(|screen| screen.open_editor(Opens::Item(ItemId(20))));
    sized(&mut window);
    let before = wide(&mut window);
    window
        .does(|screen| screen.run_request(AudioKey::ZoomIn.into()))
        .expect("shown now");
    window.settle();
    assert!((wide(&mut window) / before - 1.5).abs() < 1e-6, "nearer, as its key does");

    window
        .does(|screen| screen.run_request(AudioEditorAction::SetEditTool { tool: EditTool::Trim }.into()))
        .expect("a tool");
    assert_eq!(window.does(|screen| screen.audio_shown.peek().tool), EditTool::Trim);
}

#[test]
fn what_it_shows_is_the_windows_own() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(ItemId(20))));
    sized(&mut window);
    window.does(|screen| {
        screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::SetEditTool {
            tool: EditTool::Slip,
        }))
    });
    assert_eq!(window.does(|screen| screen.audio_shown.peek().tool), EditTool::Slip);
}

#[test]
fn a_kits_hits_are_dragged_nudged_locked_deleted_and_undone() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, Event, EventId, GroupTrack, Origin};
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let kick = ClassLabel::new("Kick");
    let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
    group.tracks = [(2, "Kick"), (3, "Snare")]
        .map(|(track, class)| GroupTrack::new(TrackId(track), [ClassLabel::new(class)]))
        .to_vec();
    group.events = [("k1", 1.0), ("k2", 3.0)]
        .map(|(id, at)| Event::new(EventId(id.into()), kick.clone(), at))
        .to_vec();
    super::common::run(&cody, EditingAction::AddEditGroup { group }).expect("the kit");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    let page = window.html();
    assert!(
        page.contains(r#"data-hit-row="Kick""#) && page.contains(r#"data-hits="2""#),
        "the kick's row counts its hits"
    );
    let hits = || -> Vec<(f64, Origin)> {
        let project = cody.borrow().project();
        project
            .editing
            .group(EditGroupId(1))
            .expect("the kit")
            .events
            .iter()
            .map(|event| (event.at, event.origin))
            .collect()
    };
    let near = |at: f64, want: f64| (at - want).abs() < 2e-3;

    // The first hit, dragged half a second later.
    let (from, to) = {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        let lane = drawn.of_kind("audio-lane").next().expect("the kick").rect;
        let item = drawn.of_kind("audio-item").next().expect("its item").rect;
        let at = |seconds: f64| tool::Point {
            x: item.x + item.w * seconds / 8.0,
            y: lane.y + lane.h / 2.0,
        };
        (at(1.0), at(1.5))
    };
    drag(&mut window, from, to);
    assert!(near(hits()[0].0, 1.5), "dragged: {:?}", hits());

    // It's still picked: nudged, locked, taken away, each a step of its own.
    assert!(key(&mut window, "<S-right>"));
    window.settle();
    assert!(near(hits()[0].0, 1.51), "nudged: {:?}", hits());
    assert!(key(&mut window, "<tab>"));
    window.settle();
    let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
    let picked: Vec<bool> = drawn.of_kind("audio-hit").map(|hit| hit.flag("selected")).collect();
    assert_eq!(picked, [false, true], "on to the next");
    assert!(key(&mut window, "l"));
    window.settle();
    assert_eq!(hits()[1].1, Origin::Approved);
    assert!(key(&mut window, "<delete>"));
    window.settle();
    assert_eq!(hits().len(), 1);
    super::common::run(&cody, project::HistoryAction::Undo).expect("a step to undo");
    assert_eq!(hits().len(), 2, "one step");
}

#[test]
fn a_kit_is_sliced_slipped_and_cut_out_as_one_and_each_is_one_step() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    // Each mic's slices: where they are, and what of the recording they play.
    let slices = |track: u64| -> Vec<[f64; 3]> {
        let project = cody.borrow().project();
        let mut on: Vec<[f64; 3]> = project
            .items
            .on(TrackId(track))
            .map(|item| [item.position, item.end(), item.offset].map(|at| (at * 1000.0).round() / 1000.0))
            .collect();
        on.sort_by(|a, b| a[0].total_cmp(&b[0]));
        on
    };
    let at = |window: &mut Window, seconds: f64| {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        let lane = drawn.of_kind("audio-lane").next().expect("the kick").rect;
        let first = drawn.of_kind("audio-item").next().expect("a slice");
        let (item, start, length) = (first.rect, first.num("start"), first.num("length"));
        tool::Point {
            x: item.x + item.w * (seconds - start) / length,
            y: lane.y + lane.h / 2.0,
        }
    };
    assert!(key(&mut window, "2"), "the slice tool");
    window.settle();
    for seconds in [2.0, 4.0] {
        let here = at(&mut window, seconds);
        drag(&mut window, here, here);
    }
    assert_eq!(slices(2).len(), 3);
    assert_eq!(slices(2), slices(3), "both mics, at the same moments");
    assert_eq!(slices(4).len(), 1, "the bass is no part of the kit");

    assert!(key(&mut window, "3"), "the slip tool");
    window.settle();
    let (from, to) = (at(&mut window, 3.0), at(&mut window, 2.5));
    drag(&mut window, from, to);
    let slid = slices(2);
    assert!((slid[1][2] - 2.5).abs() < 0.01, "half a second more of it has gone by: {slid:?}");
    assert_eq!(slid, slices(3));

    common::run(&cody, project::HistoryAction::Undo).expect("the slip");
    assert!((slices(3)[1][2] - 2.0).abs() < 0.01, "back in one step");
    common::run(&cody, project::HistoryAction::Undo).expect("the second cut");
    assert_eq!((slices(2).len(), slices(3).len()), (2, 2));

    // A slice taken out.
    assert!(key(&mut window, "1"), "the pointer");
    window.settle();
    let here = at(&mut window, 1.0);
    drag(&mut window, here, here);
    key(&mut window, "<delete>");
    window.settle();
    assert_eq!((slices(2).len(), slices(3).len()), (2, 2), "Delete takes hits, and none is picked");
    right_press(&mut window, here);
    // What the row does is the model's test (`Offer::TakeOut`).
    assert!(window.html().contains("Delete slice"), "its menu takes it out");
}

/// An agent's undo straight after its edit would take back the step before
/// it, maybe someone else's, and its save leave the edit out. For one that
/// takes long nothing waits (`long`'s tests).
#[test]
fn an_undo_or_a_save_waits_for_an_edit_made_in_a_moment() {
    use editing::{EditGroupId, EditRequest};
    use project::HistoryAction;
    use project_file::ProjectFileAction;
    let mut room = room();
    let (cody, mut window) = with_hits(&mut room, &[1.0, 3.0]);
    // What an undo would take back; the kinds may be marked at any moment.
    let lanes = || {
        let song = cody.borrow().project();
        let tracks = &song.editing.groups()[0].tracks;
        tracks.iter().map(|track| track.lanes).collect::<Vec<_>>()
    };
    let before = lanes();
    let again = EditRequest::MarkKinds { group: EditGroupId(1) };
    let (undone, saved) = window.does(|screen| {
        screen.run_audio_edit(audio_editor_view::Edit::Engine(vec![audio_editor_view::Ask::Edit(again)]));
        (
            screen.run_request(HistoryAction::Undo.into()),
            screen.run_request(ProjectFileAction::SaveSession { to: None }.into()),
        )
    });
    for refused in [undone.map(drop), saved.map(drop)] {
        let why = refused.expect_err("not while it's worked out").to_string();
        assert!(why.contains("still being worked out"), "{why}");
    }
    assert_eq!(before, lanes(), "nothing undone");
    worked_out(&mut window);
    window
        .does(|screen| screen.run_request(HistoryAction::Undo.into()))
        .expect("undone now");
}

#[test]
fn an_agent_is_told_when_nothing_was_done_and_no_item_goes_with_the_hits() {
    use audio_editor::AudioKey;
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(ItemId(20))));
    sized(&mut window);
    common::run(
        &cody,
        timeline::TimelineAction::SelectItems {
            items: vec![ItemId(20), ItemId(40)],
            how: timeline::Pick::Only,
        },
    )
    .expect("selected");
    window.settle();
    let before = cody.borrow().project().items.all().len();
    let said = window
        .does(|screen| screen.run_request(AudioKey::DeleteHits.into()))
        .expect("nothing to refuse");
    window.settle();
    assert_eq!(said, Some(serde_json::json!({ "did": false })));
    assert_eq!(cody.borrow().project().items.all().len(), before, "no hit picked: nothing goes");
}

/// The room's kit with a kick at each of `at`, its lanes set up as finding
/// its hits does, open in a window.
fn with_hits(room: &mut Room, at: &[f64]) -> (std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>, Window) {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditRequest, EditingAction, Event, EventId, GroupTrack};
    let cody = room.join(1, "Cody");
    cody.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
    group.tracks = [(2, "Kick"), (3, "Snare")]
        .map(|(track, class)| GroupTrack::new(TrackId(track), [ClassLabel::new(class)]))
        .to_vec();
    group.events = at
        .iter()
        .enumerate()
        .map(|(n, at)| Event::new(EventId(format!("k{n}")), ClassLabel::new("Kick"), *at))
        .collect();
    common::run(&cody, EditingAction::AddEditGroup { group }).expect("the kit");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Folder(TrackId(1))));
    sized(&mut window);
    let lanes = EditRequest::SetUpLanes {
        group: EditGroupId(1),
        reset: false,
    };
    window.does(|screen| screen.run_audio_edit(audio_editor_view::Edit::Engine(vec![audio_editor_view::Ask::Edit(lanes)])));
    until(&mut window, "the lanes", |_| {
        cody.borrow()
            .project()
            .editing
            .group(EditGroupId(1))
            .is_some_and(|group| group.tracks.iter().all(|track| track.lanes.is_some()))
    });
    worked_out(&mut window);
    (cody, window)
}

/// Frames until nothing asked for is still being worked out.
fn worked_out(window: &mut Window) {
    let mut left = 20_000;
    while window.does(|screen| screen.still_working().0) > 0 {
        left -= 1;
        assert!(left > 0, "never worked out");
        window.tick();
        window.settle();
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
}

/// Frames until `done`, the engine's thread given its turns between them.
fn until(window: &mut Window, what: &str, mut done: impl FnMut(&Window) -> bool) {
    for _ in 0..20_000 {
        window.tick();
        window.settle();
        if done(window) {
            return;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
    let refused = window.does(|screen| screen.refused.peek().clone());
    panic!("never: {what}; refused: {refused:?}");
}

#[test]
fn a_quantise_is_seen_before_its_made_and_is_one_step_to_undo() {
    use audio_editor::Quantise;
    let mut room = room();
    // At 120, an eighth is a quarter of a second: 20 ms late, 30 early, on it.
    let (cody, mut window) = with_hits(&mut room, &[1.02, 1.47, 2.0]);
    let plays = || -> Vec<f64> {
        let project = cody.borrow().project();
        let song = editing::Song {
            editing: project.editing.clone(),
            items: project.items.clone(),
            ..editing::Song::default()
        };
        let group = project.editing.group(editing::EditGroupId(1)).expect("the kit");
        let playing = editing::Playing::of(&song, group);
        group
            .events
            .iter()
            .filter_map(|event| playing.plays(event))
            .map(|at| (at * 1000.0).round() / 1000.0)
            .collect()
    };
    assert_eq!(plays(), [1.02, 1.47, 2.0]);
    let eighths = Quantise {
        grid: Some(8),
        ..Quantise::default()
    };
    window.does(|screen| screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::SetQuantise { quantise: eighths })));
    assert!(!window.html().contains("data-quantise-bar"));
    assert!(key(&mut window, "q"), "the bar");
    until(&mut window, "what it comes to", |window| {
        window.html().contains(r#"data-quantise-comes="16.7 0.0""#)
    });
    assert!(window.html().contains("Move 2 hits"));
    assert_eq!(plays(), [1.02, 1.47, 2.0], "nothing is changed by looking");

    assert!(key(&mut window, "<S-q>"), "done");
    until(&mut window, "the hits on their lines", |_| plays() == [1.0, 1.5, 2.0]);
    until(&mut window, "what's left to move", |window| {
        window.html().contains(r#"data-quantise-comes="0.0 0.0""#)
    });
    common::run(&cody, project::HistoryAction::Undo).expect("one step");
    assert_eq!(plays(), [1.02, 1.47, 2.0]);
}

#[test]
fn whats_left_to_hear_is_stepped_through_accepted_and_put_back() {
    use editing::{EditGroupId, Origin};
    let mut room = room();
    // Two eighths far from their lines (30 and 45 ms) and one on it.
    let (cody, mut window) = with_hits(&mut room, &[1.03, 1.5, 2.045]);
    let eighths = audio_editor::Quantise {
        grid: Some(8),
        ..audio_editor::Quantise::default()
    };
    window.does(|screen| screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::SetQuantise { quantise: eighths })));
    let playing = |window: &mut Window| window.does(|screen| (screen.transport.peek().playing, screen.audio_shown.peek().judging));
    assert_eq!(playing(&mut window), (false, false));
    let picked = |window: &mut Window| -> Vec<f64> {
        let drawn = window.does(|screen| screen.audio_remote.geometry()).expect("drawn");
        drawn
            .of_kind("audio-hit")
            .filter(|hit| hit.flag("selected"))
            .map(|hit| (hit.num("at") * 1000.0).round() / 1000.0)
            .collect()
    };

    assert!(key(&mut window, "n"), "the list, and the worst of it heard");
    until(&mut window, "the two of them", |window| window.html().contains(r#"data-judge="2""#));
    until(&mut window, "it plays", |window| {
        window.html().contains(r#"data-place="0" data-on="true""#) || window.html().contains(r#"data-on="true" data-place="0""#)
    });
    assert_eq!(picked(&mut window), [2.045], "the furthest off first");

    // Accepted, its hit is locked, and the next is heard.
    assert!(key(&mut window, "a"));
    until(&mut window, "one left", |window| window.html().contains(r#"data-judge="1""#));
    assert_eq!(picked(&mut window), [1.03]);
    let origins = || {
        cody.borrow()
            .project()
            .editing
            .group(EditGroupId(1))
            .expect("the kit")
            .events
            .iter()
            .map(|event| event.origin)
            .collect::<Vec<_>>()
    };
    assert_eq!(origins(), [Origin::Auto, Origin::Auto, Origin::Approved]);

    // Put back, that stretch is held as recorded.
    assert!(key(&mut window, "x"));
    let zones = || cody.borrow().project().editing.group(EditGroupId(1)).expect("the kit").zones.len();
    until(&mut window, "held", |_| zones() == 1);
    until(&mut window, "nothing left", |window| window.html().contains(r#"data-judge="0""#));

    // The recording and the edit, heard in turn.
    let sides = |window: &mut Window| window.html().matches(r#"data-press="Recorded" data-on="true""#).count();
    assert_eq!(sides(&mut window), 0);
    assert!(key(&mut window, "b"));
    window.settle();
    assert_eq!(sides(&mut window), 1, "the lane it was cut from plays");
    // The recording isn't there to be edited, by hand or by name, meanwhile.
    let heard = cody.borrow().project();
    let source = heard.compared().first().expect("a mic heard as recorded").1;
    let item = heard
        .items
        .all()
        .iter()
        .find(|item| item.lane == Some(source))
        .expect("its recording")
        .id;
    let gone = item::ItemAction::RemoveItem { id: item };
    assert!(common::run(&cody, gone.clone()).is_err());
    let engine = room.engine.clone();
    // It takes edits in on a thread of its own.
    until(&mut window, "the engine plays it too", |_| {
        room.pump();
        engine.project.state().compared() == heard.compared()
    });
    assert!(engine.execute(studio_engine::EngineAction::Project(gone.into())).is_err());
    assert!(key(&mut window, "b"));
    window.settle();
    assert_eq!(sides(&mut window), 0);
    // Shut while the recording is heard: its edit plays again.
    assert!(key(&mut window, "b"));
    window.settle();
    assert!(!cody.borrow().project().compared().is_empty());
    window.does(|screen| screen.toggle_panel("midi editor")).expect("shut");
    window.settle();
    assert!(cody.borrow().project().compared().is_empty());
}

#[test]
fn render_as_take_is_available_on_the_audio_selection() {
    let mut room = room();
    let person = room.join(1, "Editor");
    room.pump();
    let mut window = Window::open_on(person, None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(ItemId(40))));
    sized(&mut window);
    assert!(window.html().contains(r#"data-press="Render as take""#));
    window.does(|screen| screen.run_audio_edit(audio_editor_view::Edit::RenderTakes(vec![ItemId(40)])));
    window.settle();
    assert!(window.html().contains("Before all inserts"));
}

#[test]
fn item_insert_badge_opens_the_clips_chain() {
    use tool_host::host::Raw;
    let mut room = room();
    let owner = effect_chains::Owner::Item(ItemId(40));
    let mut chain = effect_chains::new_chain(owner);
    chain.lanes[0].blocks.push(signal::Block::signal("1", "eq"));
    room.engine
        .project
        .execute_all(vec![project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })])
        .unwrap();
    let person = room.join(1, "Editor");
    room.pump();
    let (mut window, screen) = super::window_point::draw_with_hub(person, "MIDI", None);
    window.in_runtime(|| screen.open_editor(Opens::Item(ItemId(40))));
    window.settle(65.);
    let _ = window.pixels();
    window.settle(85.);
    let geometry = window.in_runtime(|| screen.audio_remote.geometry().unwrap());
    let clip = geometry.of_kind("audio-item").next().unwrap().rect;
    let at = tool::Point {
        x: clip.x.max(0.) + 20.,
        y: clip.y + 14.,
    };
    let held = tool::Held::default();
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        headless_window::write_png(&std::path::PathBuf::from(dir).join("883-clip.png"), &window.pixels()).unwrap();
    }
    window.in_runtime(|| {
        for raw in [
            Raw::Down {
                at,
                button: tool::Button::Left,
                clicks: 1,
                held,
            },
            Raw::Up { at, held },
        ] {
            screen.audio_remote.feed(&raw);
        }
    });
    window.settle(110.);
    assert_eq!(window.in_runtime(|| *screen.item_effects.peek()), Some(ItemId(40)));
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        headless_window::write_png(&std::path::PathBuf::from(dir).join("883.png"), &window.pixels()).unwrap();
    }
}

/// A part recorded twice, the first take playing, on disk so it's heard and
/// drawn.
fn two_takes(dir: &std::path::Path) -> Room {
    use comping::{Area, CompId, CompingAction, Lane, LaneId};
    use project::{ProjectAction, lanes};
    let engine = engine();
    engine.new_session(&dir.join("Takes")).expect("a song");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let track = TrackId(4);
    let lanes = |action| {
        ProjectAction::Lanes(lanes::LaneAction {
            owner: lanes::Owner::Track(track),
            action,
        })
    };
    let mut actions = vec![ProjectAction::Track(track::TrackAction::AddTrack {
        track: Track::new(track, "Bass"),
    })];
    for n in [1_u64, 2] {
        let path = dir.join(format!("take-{n}.wav"));
        let mut wav = hound::WavWriter::create(&path, spec).expect("a file");
        for frame in 0..48_000 * 8 {
            let at = f64::from(frame) / 48_000.0;
            let swell = (at * n as f64 * 2.0).fract();
            wav.write_sample(((at * 110.0 * std::f64::consts::TAU).sin() * (1.0 - swell) * 16_000.0) as i16)
                .expect("written");
        }
        wav.finalize().expect("closed");
        actions.push(lanes(CompingAction::AddLane {
            lane: Lane::new(LaneId(n), format!("Take {n}")),
            at: None,
        }));
        let mut item = AudioItem::new(&*path.to_string_lossy()).item(ItemId(40 + n), track, 0.0, 8.0);
        item.lane = Some(LaneId(n));
        actions.push(ProjectAction::Item(item::ItemAction::AddItem { item }));
    }
    actions.push(lanes(CompingAction::CreateComp {
        id: CompId(1),
        name: "Comp 1".into(),
    }));
    actions.push(lanes(CompingAction::AddCompArea {
        comp: CompId(1),
        area: Area::new(0.0, 8.0, LaneId(1)),
    }));
    engine.project.execute_all(actions).expect("two takes");
    Room::new(engine, 0)
}

/// Its takes are lanes under it, a swipe over one plays it there, its line
/// is shaped with the lanes' own gestures, and a gain is seen against the
/// true peak: each one step to undo.
#[test]
fn an_items_takes_line_and_gain_are_edited_there_each_one_step() {
    use audio_editor::Line;
    use automation::Target;
    use tool_host::host::Raw;
    let dir = tempfile::tempdir().expect("a folder");
    let mut room = two_takes(dir.path());
    let person = room.join(1, "Editor");
    person.borrow_mut().set_recorder(room.engine.clone());
    room.pump();
    let (mut window, screen) = super::window_point::draw_with_hub(person.clone(), "MIDI", Some(room.hub.clone()));
    let mut now = 65.0;
    let mut frames = |window: &mut headless_window::Headless, count: u32| {
        for _ in 0..count {
            now += 16.7;
            window.in_runtime(|| screen.tick());
            window.settle(now);
        }
    };
    let shot = |window: &mut headless_window::Headless, name: &str| {
        if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
            headless_window::write_png(&std::path::PathBuf::from(dir).join(format!("864-{name}.png")), &window.pixels())
                .expect("a picture");
        }
    };
    let view =
        |window: &mut headless_window::Headless, action| window.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(action)));
    window.in_runtime(|| screen.open_editor(Opens::Item(ItemId(41))));
    frames(&mut window, 3);
    view(&mut window, AudioEditorAction::ShowTakes { on: true });
    frames(&mut window, 3);
    let _ = window.pixels();
    frames(&mut window, 3);
    let geometry = window.in_runtime(|| screen.audio_remote.geometry()).expect("drawn");
    let lanes: Vec<(String, tool::Rect)> = geometry
        .of_kind("audio-lane")
        .map(|lane| (lane.text("name").to_owned(), lane.rect))
        .collect();
    let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Bass", "Take 1", "Take 2"]);
    let clip = geometry.of_kind("audio-item").next().expect("what plays").rect;
    let at = |lane: usize, seconds: f64, down: f64| tool::Point {
        x: clip.x + clip.w * seconds / 8.0,
        y: lanes[lane].1.y + lanes[lane].1.h * down,
    };
    let drag = |window: &mut headless_window::Headless, from, to, clicks| {
        let held = tool::Held::default();
        let press = Raw::Down {
            at: from,
            held,
            button: tool::Button::Left,
            clicks,
        };
        window.in_runtime(|| {
            for raw in [press, Raw::Move { at: to, held }] {
                screen.audio_remote.feed(&raw);
            }
        });
        to
    };
    let let_go = |window: &mut headless_window::Headless, at: tool::Point| {
        let held = tool::Held::default();
        window.in_runtime(|| screen.audio_remote.feed(&Raw::Up { at, held }));
    };
    let song = || person.borrow().project();
    let undo = |window: &mut headless_window::Headless| {
        window
            .in_runtime(|| screen.run_request(project::HistoryAction::Undo.into()))
            .expect("a step");
    };

    // Two seconds of the second take.
    let before = song();
    let last = drag(&mut window, at(2, 2.0, 0.5), at(2, 4.0, 0.5), 1);
    frames(&mut window, 2);
    shot(&mut window, "takes");
    assert_eq!(song(), before, "nothing yet");
    let_go(&mut window, last);
    frames(&mut window, 3);
    let used = audio_editor_view::model::shown::used(&song().compings, TrackId(4), comping::LaneId(2));
    assert!(
        matches!(used[..], [(from, to)] if (from - 2.0).abs() < 0.05 && (to - 4.0).abs() < 0.05),
        "{used:?}"
    );
    undo(&mut window);
    frames(&mut window, 2);
    assert_eq!(song().compings, before.compings, "in one step");

    // A point on its volume, dragged down.
    view(&mut window, AudioEditorAction::SetEditTool { tool: EditTool::Level });
    view(&mut window, AudioEditorAction::SetItemLine { line: Line::Pan });
    frames(&mut window, 2);
    let last = drag(&mut window, at(0, 3.0, 0.5), at(0, 3.0, 0.5), 2);
    let_go(&mut window, last);
    frames(&mut window, 2);
    let points = || {
        song()
            .automation
            .on(&Target::ItemPan(ItemId(41)).address())
            .map(|own| own.points.clone())
    };
    let one = points().expect("its envelope");
    assert!(one.len() == 1 && (one[0].at - 3.0).abs() < 0.02, "{one:?}");
    let last = drag(&mut window, at(0, 3.0, 0.5), at(0, 5.0, 0.8), 1);
    frames(&mut window, 2);
    shot(&mut window, "line");
    assert_eq!(points().as_ref(), Some(&one), "only drawn");
    let_go(&mut window, last);
    frames(&mut window, 2);
    let moved = points().expect("its envelope");
    assert!((moved[0].at - 5.0).abs() < 0.02 && moved[0].value != one[0].value, "{moved:?}");
    undo(&mut window);
    frames(&mut window, 2);
    assert_eq!(points().as_ref(), Some(&one), "back in one step");

    // The panel: measured by the engine.
    common::run(
        &person,
        timeline::TimelineAction::SelectItems {
            items: vec![ItemId(41)],
            how: timeline::Pick::Only,
        },
    )
    .expect("selected");
    frames(&mut window, 2);
    let press = window.middle("[data-press=Item\u{a0}properties]").expect("its button");
    window.down(press, 9_000.0);
    window.up(press, 9_001.0);
    for _ in 0..5_000 {
        frames(&mut window, 1);
        if window.find("[data-item-peak]").is_some() && window.tree().snapshot().contains("True peak") {
            break;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
    assert!(window.tree().snapshot().contains("True peak -6."), "{}", window.tree().snapshot());
    shot(&mut window, "properties");
    drop(window);

    // The same editor on a phone.
    let (mut phone, screen) = super::window_point::draw_at(person.clone(), "MIDI", Some(room.hub.clone()), None, (402, 874));
    let mut now = 20_000.0;
    let mut frames = |phone: &mut headless_window::Headless| {
        for _ in 0..4 {
            now += 16.7;
            phone.in_runtime(|| screen.tick());
            phone.settle(now);
        }
        phone.pixels()
    };
    phone.in_runtime(|| screen.open_editor(Opens::Item(ItemId(41))));
    let _ = frames(&mut phone);
    for action in [
        AudioEditorAction::ShowTakes { on: true },
        AudioEditorAction::SetEditTool { tool: EditTool::Level },
    ] {
        phone.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(action)));
    }
    let pixels = frames(&mut phone);
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        headless_window::write_png(&std::path::PathBuf::from(dir).join("864-phone.png"), &pixels).expect("a picture");
    }
    let (x, _, w, _) = phone.find("[data-press=Item\u{a0}properties]").expect("its button");
    assert!(x >= 0.0 && w > 0.0);
}

/// Its frequencies are drawn on a thread of their own, the pointer says
/// what's under it, and what's drawn is the window's own.
#[test]
fn a_recording_is_drawn_as_its_frequencies_and_says_whats_under_the_pointer() {
    use audio_editor::{Drawn, SpectralRange};
    use tool_host::host::Raw;
    let dir = tempfile::tempdir().expect("a folder");
    let mut room = two_takes(dir.path());
    let person = room.join(1, "Editor");
    room.pump();
    let (mut window, screen) = super::window_point::draw_with_hub(person.clone(), "MIDI", Some(room.hub.clone()));
    let mut now = 65.0;
    let mut frames = |window: &mut headless_window::Headless, count: u32| {
        for _ in 0..count {
            now += 16.7;
            window.in_runtime(|| screen.tick());
            window.settle(now);
        }
    };
    window.in_runtime(|| screen.open_editor(Opens::Item(ItemId(41))));
    frames(&mut window, 3);
    let press = window.middle("[data-press=Spectrum]").expect("its button");
    window.down(press, 200.0);
    window.up(press, 201.0);
    frames(&mut window, 3);
    assert_eq!(window.in_runtime(|| screen.audio_shown.peek().drawn), Drawn::Both);
    let range = SpectralRange {
        high_hz: 4_000.0,
        ..SpectralRange::default()
    };
    window.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::SetSpectralRange { range })));
    frames(&mut window, 2);
    let _ = window.pixels();
    frames(&mut window, 3);
    // The tone is at 110 Hz: a little under a quarter of the way from 40 Hz
    // to 4 kHz, in octaves.
    let up = (110.0_f64 / 40.0).ln() / (4_000.0_f64 / 40.0).ln();
    let at = {
        let geometry = window.in_runtime(|| screen.audio_remote.geometry()).expect("drawn");
        let lane = geometry.of_kind("audio-lane").next().expect("the bass").rect;
        let clip = geometry.of_kind("audio-item").next().expect("what plays").rect;
        tool::Point {
            x: clip.x + clip.w * 2.02 / 8.0,
            y: lane.y + (lane.h - 1.0) * (1.0 - up),
        }
    };
    let held = tool::Held::default();
    let mut said = None;
    for n in 0..5_000 {
        // Painted, for its tiles to be asked for.
        let _ = window.pixels();
        let at = tool::Point {
            x: at.x + f64::from(n % 2) * 0.01,
            ..at
        };
        window.in_runtime(|| screen.audio_remote.feed(&Raw::Move { at, held }));
        frames(&mut window, 1);
        let tree = window.tree();
        said = tree
            .elements
            .iter()
            .find_map(|element| element.attr("data-spectrum-under"))
            .map(str::to_owned);
        if said.as_ref().is_some_and(|said| said.contains("dB")) {
            break;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(1));
    }
    let said = said.expect("something's under it");
    assert!(said.contains("110 Hz") && said.contains("A2") && said.contains("dB"), "{said}");
    // And it's painted: the tone's line is there, and gone from a range
    // that's all above it.
    let mut painted = |window: &mut headless_window::Headless, low_hz: f64, most: usize, until: &dyn Fn(&[u8]) -> bool| {
        let range = SpectralRange { low_hz, ..range };
        for edit in [
            AudioEditorAction::SetDrawn { drawn: Drawn::Spectrum },
            AudioEditorAction::SetSpectralRange { range },
        ] {
            window.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(edit)));
        }
        let mut seen = Vec::new();
        for _ in 0..most {
            seen = window.pixels().rgba;
            frames(window, 1);
            if until(&seen) {
                break;
            }
            std::thread::park_timeout(std::time::Duration::from_millis(1));
        }
        seen
    };
    let above = painted(&mut window, 1_000.0, 5, &|_| false);
    let differing = |seen: &[u8]| {
        let pixels = |all: &[u8]| all.as_chunks::<4>().0.to_vec();
        pixels(seen).iter().zip(pixels(&above)).filter(|(a, b)| **a != *b).count()
    };
    let with = painted(&mut window, range.low_hz, 500, &|seen| differing(seen) > 2_000);
    assert!(differing(&with) > 2_000, "{} pixels of the tone", differing(&with));
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        let dir = std::path::PathBuf::from(dir);
        for drawn in [Drawn::Both, Drawn::Spectrum] {
            window.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(AudioEditorAction::SetDrawn { drawn })));
            for _ in 0..40 {
                let _ = window.pixels();
                frames(&mut window, 1);
                std::thread::park_timeout(std::time::Duration::from_millis(5));
            }
            headless_window::write_png(&dir.join(format!("869-{drawn:?}.png")), &window.pixels()).expect("a picture");
        }
        drop(window);
        let (mut phone, screen) = super::window_point::draw_at(person, "MIDI", Some(room.hub.clone()), None, (402, 874));
        phone.in_runtime(|| screen.open_editor(Opens::Item(ItemId(41))));
        let mut now = 20_000.0;
        for n in 0..60 {
            if n == 5 {
                // Low enough that the tone is over the status sheet.
                let range = SpectralRange { high_hz: 400.0, ..range };
                for edit in [
                    AudioEditorAction::SetDrawn { drawn: Drawn::Both },
                    AudioEditorAction::SetSpectralRange { range },
                ] {
                    phone.in_runtime(|| screen.run_audio_edit(audio_editor_view::Edit::View(edit)));
                }
            }
            now += 16.7;
            phone.in_runtime(|| screen.tick());
            phone.settle(now);
            let _ = phone.pixels();
            std::thread::park_timeout(std::time::Duration::from_millis(5));
        }
        headless_window::write_png(&dir.join("869-phone.png"), &phone.pixels()).expect("a picture");
    }
}
