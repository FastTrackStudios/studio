use audio_editor::{AudioKey, AudioView, Camera, EditTool, Extent, Side};
use audio_editor_canvas::{Aim, HIT_ROW, Held, RULER, Standing};
use comping::{CompingAction, Lane, LaneId};
use editing::{ClassLabel, EventId};
use item::{Item, ItemAction, ItemId};
use project::{
    ProjectState,
    lanes::{LaneAction, Owner},
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use tool::{Button, Input, Out, Point, Tool as _};
use track::{Track, TrackId};

use super::hits::{self, Mark, Picked};
use super::pointer::{Act, Hand, LetGo, Row, Scene, Slice, geometry, wheeled};
use super::touch::{Fingers, Touched};
use super::{look, playing, shown, shown::turned_to, sounding};
use crate::Edit;

fn audio(id: u64, track: u64, position: f64, length: f64) -> Item {
    Item {
        data: audio_item::AudioItem::new("kick.wav").to_data(),
        ..Item::new(ItemId(id), TrackId(track), audio_item::KIND, position, length)
    }
}

fn inside(id: u64, name: &str, folder: u64) -> Track {
    Track {
        parent: Some(TrackId(folder)),
        ..Track::new(TrackId(id), name)
    }
}

/// A kit (Kick in a folder of its own, two toms, a room), and a bass.
fn song() -> ProjectState {
    ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Kick", 1),
            inside(3, "In", 2),
            inside(4, "Trig", 2),
            inside(5, "T1", 1),
            inside(6, "T2", 1),
            inside(7, "Room L", 1),
            Track::new(TrackId(8), "Bass"),
            inside(9, "Snare", 1),
            inside(10, "Bottom", 9),
        ],
        [
            audio(30, 3, 0.0, 10.0),
            audio(40, 4, 0.0, 10.0),
            audio(50, 5, 0.0, 10.0),
            audio(60, 6, 0.0, 10.0),
            audio(70, 7, 0.0, 10.0),
            audio(80, 8, 0.0, 10.0),
            audio(100, 10, 0.0, 10.0),
        ],
    )
}

#[test]
fn an_item_in_a_kit_opens_every_mic_of_it_each_with_its_drum() {
    let project = song();
    let open = shown(&project, &[ItemId(50)], &AudioView::default()).expect("the kit");
    assert_eq!((open.name.as_str(), open.folder), ("Drums", Some(TrackId(1))));
    let mics: Vec<(&str, Option<&str>, bool)> = open
        .mics
        .iter()
        .map(|mic| (mic.name.as_str(), mic.class.as_ref().map(|class| class.0.as_str()), mic.trigger))
        .collect();
    assert_eq!(
        mics,
        [
            ("Kick In", Some("Kick"), false),
            ("Kick Trig", Some("Kick"), true),
            ("T1", Some("Tom 1"), false),
            ("T2", Some("Tom 2"), false),
            ("Room L", None, false),
            ("Snare Bottom", Some("Snare"), false)
        ]
    );
}

/// Percussion under the drums' own folder, a part beside the kit's mics,
/// and one instrument's two mics.
fn played_over() -> ProjectState {
    ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Kick", 1),
            inside(3, "Tambourine", 1),
            inside(4, "Percussion", 1),
            inside(5, "Shaker", 4),
            inside(6, "Congas", 4),
            inside(7, "Close", 6),
            inside(8, "Far", 6),
        ],
        [2, 3, 5, 7, 8].map(|track| audio(track * 10, track, 0.0, 10.0)),
    )
}

#[test]
fn percussion_opens_apart_from_the_kit_whose_folder_its_in() {
    let project = played_over();
    let opens = |item| {
        let open = shown(&project, &[ItemId(item)], &AudioView::default()).expect("something");
        (open.name.clone(), open.folder.map(|folder| folder.0), open.mics.len())
    };
    assert_eq!(opens(20), ("Drums".to_owned(), Some(1), 1), "the kick, the kit");
    assert_eq!(opens(30), ("Tambourine".to_owned(), None, 1));
    assert_eq!(opens(50), ("Shaker".to_owned(), None, 1));
    assert_eq!(opens(70), ("Congas".to_owned(), Some(6), 2), "its mics together");
}

#[test]
fn a_second_kits_hit_opens_that_kit() {
    let project = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            inside(2, "Drum Kit", 1),
            inside(3, "Kick", 2),
            inside(4, "Snare", 2),
            inside(5, "Electronic Kit", 1),
            inside(6, "Kick 808", 5),
        ],
        [3, 4, 6].map(|track| audio(track * 10, track, 0.0, 10.0)),
    );
    let opens = |item| {
        let open = shown(&project, &[ItemId(item)], &AudioView::default()).expect("something");
        open.mics.iter().map(|mic| mic.track.0).collect::<Vec<_>>()
    };
    assert_eq!((opens(30), opens(60)), (vec![3, 4], vec![6]));
}

#[test]
fn a_percussion_folder_opened_shows_the_part_thats_picked() {
    let project = played_over();
    let view = AudioView {
        folder: Some(TrackId(4)),
        ..AudioView::default()
    };
    let named = |project: &ProjectState, picked: &[ItemId]| shown(project, picked, &view).expect("something").name;
    assert_eq!(named(&project, &[]), "Percussion", "recorded in one pass: one kit");
    // The shaker was played again, shorter.
    let trim = ItemAction::TrimItem {
        id: ItemId(50),
        start: 0.0,
        end: 6.0,
    };
    let project = project.apply(&trim.into()).expect("trimmed");
    assert_eq!(named(&project, &[]), "Shaker");
    assert_eq!(named(&project, &[ItemId(80)]), "Congas");
}

#[test]
fn a_percussion_track_on_its_own_is_heard_as_percussion() {
    let project = played_over();
    let open = shown(&project, &[ItemId(50)], &AudioView::default()).expect("the shaker");
    let made = hits::group(&project, &open);
    assert_eq!(made.preset.name, "percussion");
    assert_eq!(made.tracks[0].classes, [ClassLabel::new("Shaker")]);
    assert_eq!(made.settings.target, editing::Target::Planned);
}

#[test]
fn an_item_in_no_kit_opens_its_own_track_and_nothing_selected_opens_nothing() {
    let project = song();
    let open = shown(&project, &[ItemId(80)], &AudioView::default()).expect("the bass");
    assert_eq!((open.name.as_str(), open.mics.len(), open.mics[0].class.clone()), ("Bass", 1, None));
    assert_eq!(shown(&project, &[], &AudioView::default()), None);
}

/// A press on a shut folder's sound picks its tracks' items: the editor
/// showed the first track's only, an empty one where another played.
#[test]
fn clips_picked_on_several_tracks_of_one_folder_are_shown_together() {
    let project = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Mix"),
            inside(2, "Bass", 1),
            inside(3, "Clean", 2),
            inside(4, "Crunch", 2),
            inside(5, "Vocal", 1),
        ],
        [audio(30, 3, 0.0, 4.0), audio(40, 4, 4.0, 4.0), audio(50, 5, 0.0, 8.0)],
    );
    let opens = |picked: &[u64]| {
        let picked: Vec<ItemId> = picked.iter().copied().map(ItemId).collect();
        let open = shown(&project, &picked, &AudioView::default()).expect("something");
        assert!(!open.is_kit());
        (open.name.clone(), open.mics.iter().map(|mic| mic.track.0).collect::<Vec<_>>())
    };
    assert_eq!(opens(&[30, 40]), ("Bass".to_owned(), vec![3, 4]));
    assert_eq!(opens(&[40, 30]), ("Bass".to_owned(), vec![3, 4]), "in the project's order");
    assert_eq!(opens(&[40]), ("Crunch".to_owned(), vec![4]));
    assert_eq!(opens(&[30, 50]), ("Clean".to_owned(), vec![3]), "not one of another folder");
}

#[test]
fn a_folder_opened_shows_the_audio_in_it_until_something_outside_it_is_picked() {
    let project = song();
    let view = AudioView {
        folder: Some(TrackId(2)),
        ..AudioView::default()
    };
    assert_eq!(shown(&project, &[], &view).expect("the kick").mics.len(), 2);
    assert_eq!(
        shown(&project, &[ItemId(30)], &view).expect("the kick").mics.len(),
        2,
        "a slice of it picked"
    );
    assert_eq!(shown(&project, &[ItemId(80)], &view).expect("the bass").name, "Bass");
}

#[test]
fn a_track_in_the_folder_that_is_not_the_kits_is_edited_on_its_own() {
    let mut project = song();
    let mut kit = editing::EditGroup::new(editing::EditGroupId(1), "Kit", edit_classes_dsp::presets::drums());
    let kick = shown(&project, &[ItemId(30)], &AudioView::default()).expect("the kit").mics[0].track;
    kit.tracks = vec![editing::GroupTrack::new(kick, [ClassLabel::new("Kick")])];
    project.editing = editing::Editing::from_groups([kit]);
    let view = AudioView {
        folder: Some(TrackId(1)),
        ..AudioView::default()
    };
    let open = shown(&project, &[], &view).expect("the folder");
    assert!(open.mics.len() > 1);
    assert!(open.mics.iter().all(|mic| mic.alone == (mic.track != kick)), "{:?}", open.mics);
}

#[test]
fn an_edit_group_opens_whole_with_the_drums_it_says() {
    let mut project = song();
    let mut group = editing::EditGroup::new(editing::EditGroupId(1), "Kit", edit_classes_dsp::presets::drums());
    group.tracks = vec![
        editing::GroupTrack::new(TrackId(5), [editing::ClassLabel::new("Snare")]),
        editing::GroupTrack::new(TrackId(8), []),
    ];
    project.editing = editing::Editing::from_groups([group]);
    let open = shown(&project, &[ItemId(80)], &AudioView::default()).expect("the group");
    assert_eq!((open.name.as_str(), open.group), ("Kit", Some(editing::EditGroupId(1))));
    assert_eq!(
        open.mics
            .iter()
            .map(|mic| (mic.track.0, mic.class.as_ref().map(|class| class.0.as_str())))
            .collect::<Vec<_>>(),
        [(5, Some("Snare")), (8, None)]
    );
}

/// A kick recorded on lane 1 and edited on lane 2, `chosen` the lane it plays.
fn cut(chosen: LaneId) -> ProjectState {
    let (source, edit) = (LaneId(1), LaneId(2));
    let project = ProjectState::from_parts([Track::new(TrackId(1), "Kick")], []);
    let lane = |action| {
        project::ProjectAction::from(LaneAction {
            owner: Owner::Track(TrackId(1)),
            action,
        })
    };
    let add = |id, name| {
        lane(CompingAction::AddLane {
            lane: Lane::new(id, name),
            at: None,
        })
    };
    let on = |id, lane| {
        project::ProjectAction::Item(item::ItemAction::AddItem {
            item: Item { lane: Some(lane), ..id },
        })
    };
    let mut project = project
        .apply_all(&[
            add(source, "Take"),
            add(edit, "Edit"),
            on(audio(10, 1, 0.0, 10.0), source),
            on(audio(20, 1, 0.5, 4.0), edit),
            lane(CompingAction::PlayLane { lane: chosen }),
        ])
        .expect("builds");
    let mut group = editing::EditGroup::new(editing::EditGroupId(1), "Kit", edit_classes_dsp::presets::drums());
    group.tracks = vec![editing::GroupTrack {
        lanes: Some(editing::EditLanes { source, edit }),
        ..editing::GroupTrack::new(TrackId(1), [])
    }];
    project.editing = editing::Editing::from_groups([group]);
    project
}

#[test]
fn a_lane_draws_what_plays_and_the_recording_under_an_edit_when_asked() {
    let project = cut(LaneId(2));
    let ids = |side| playing(&project, TrackId(1), side).iter().map(|item| item.id.0).collect::<Vec<_>>();
    assert_eq!((ids(Side::Playing), ids(Side::Recorded)), (vec![20], vec![10]));
}

/// The switch is an audition: heard, no undo step, and the song is as it
/// was once switched back.
#[test]
fn switching_sides_is_no_undo_step_and_switching_back_leaves_no_trace() {
    let id = editing::EditGroupId(1);
    let turned = |project: &ProjectState, side| {
        let lanes = turned_to(project, project.editing.group(id).expect("the kit"), side);
        let actions: Vec<_> = lanes.into_iter().map(project::ProjectAction::from).collect();
        assert!(actions.iter().all(|action| action.undo() == project::Undo::Unstepped));
        project.apply_all(&actions).expect("heard")
    };
    let edited = cut(LaneId(2));
    let recorded = turned(&edited, Side::Recorded);
    assert_eq!(sounding(&recorded, Some(id)), Side::Recorded);
    assert_eq!(turned(&recorded, Side::Playing), edited);
    // The recording chosen in the song itself: the edit is heard over it.
    let chosen = cut(LaneId(1));
    let heard = turned(&chosen, Side::Playing);
    assert_eq!(
        (sounding(&chosen, Some(id)), sounding(&heard, Some(id))),
        (Side::Recorded, Side::Playing)
    );
    assert_eq!(
        playing(&heard, TrackId(1), Side::Playing)
            .iter()
            .map(|item| item.id.0)
            .collect::<Vec<_>>(),
        [20]
    );
}

// ── the pointer ─────────────────────────────────────────────────────────

const HEAD: f64 = RULER + 2.0 * HIT_ROW;
const EXTENT: Extent = Extent {
    width: 1000.0,
    height: 400.0,
    start: 0.0,
    end: 100.0,
    lanes: 4,
};

fn mark(id: &str, class: &str, at: f64) -> Mark {
    Mark {
        id: EventId::new(id),
        class: ClassLabel::new(class),
        at,
        standing: Standing::Found,
    }
}

fn ids(all: &[&str]) -> Picked {
    all.iter().map(|id| EventId::new(*id)).collect()
}

/// Four lanes 100 px tall, ten seconds across, two slices each meeting at
/// 5 s; the last edited alone.
fn hand() -> (Hand, Aim) {
    let aim: Aim = Held::default();
    aim.set(Some(Camera {
        from: 0.0,
        zoom: 100.0,
        top: 0.0,
        lane: 100.0,
        gain: 1.0,
    }));
    let slices = |n: u64| {
        vec![
            Slice {
                item: ItemId(n),
                from: 0.0,
                to: 5.0,
            },
            Slice {
                item: ItemId(n + 1),
                from: 5.0,
                to: 100.0,
            },
        ]
    };
    let rows = (0..4)
        .map(|n| Row {
            track: TrackId(n),
            alone: n == 3,
            class: [Some("Kick"), Some("Snare"), None, None][n as usize].map(ClassLabel::new),
            kit: None,
            take: None,
            slices: slices(n * 10),
        })
        .collect();
    let scene = Scene {
        aim: aim.clone(),
        extent: Rc::new(Cell::new(Some(EXTENT))),
        head: HEAD,
        rows,
        selected: BTreeSet::new(),
        classes: ["Kick", "Snare"].map(ClassLabel::new).into(),
        marks: [
            mark("k1", "Kick", 1.0),
            mark("s1", "Snare", 2.0),
            mark("k2", "Kick", 3.0),
            mark("s2", "Snare", 3.03),
        ]
        .into(),
        picked: Picked::new(),
        tool: EditTool::Pointer,
        audio: None,
        automation: Default::default(),
        tempo: Rc::default(),
        line: Default::default(),
        points: None,
        recorded: Vec::new(),
        struck: Vec::new(),
        lead: 0.005,
        held: false,
    };
    (Hand::new(Rc::new(RefCell::new(scene))), aim)
}

fn press(x: f64, y: f64, button: Button) -> Input {
    Input::Press {
        at: Point { x, y },
        mark: None,
        anchors: Vec::new(),
        held: tool::Held::default(),
        button,
        clicks: 1,
    }
}

fn let_go(x: f64, y: f64) -> Input {
    Input::Release {
        at: Point { x, y },
        held: tool::Held::default(),
    }
}

fn moved(x: f64, y: f64) -> Input {
    Input::Move {
        at: Point { x, y },
        held: tool::Held::default(),
    }
}

/// A press with keys held, or the second of two.
fn press_with(x: f64, y: f64, held: tool::Held, clicks: u8) -> Input {
    Input::Press {
        at: Point { x, y },
        mark: None,
        anchors: Vec::new(),
        held,
        button: Button::Left,
        clicks,
    }
}

#[test]
fn a_click_picks_the_slice_on_every_mic_edited_together_and_puts_the_playhead_there() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut click = |x: f64, y: f64| {
        assert_eq!(hand.input(&place, &press(x, y, Button::Left)), Out::Nothing);
        hand.input(&place, &let_go(x, y))
    };
    let picked = |ids: &[u64], at: f64| {
        Out::Commit(vec![
            Act::Pick(Picked::new()),
            Act::Edit(Edit::Seek(at)),
            Act::Edit(Edit::Select(ids.iter().map(|id| ItemId(*id)).collect())),
        ])
    };
    assert_eq!(click(600.0, HEAD + 10.0), picked(&[1, 11, 21], 6.0));
    assert_eq!(click(150.0, HEAD + 310.0), picked(&[30], 1.5), "the one edited alone");
}

#[test]
fn a_press_takes_the_hit_of_the_drum_its_over_and_a_drag_moves_it() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    // Between two, 3 px apart: over the kick, the kick's; over the snare, the snare's.
    assert_eq!(
        hand.input(&place, &press(301.0, HEAD + 50.0, Button::Left)),
        Out::Preview {
            actions: vec![Act::Pick(ids(&["k2"]))],
            readout: None
        }
    );
    assert_eq!(
        hand.input(&place, &let_go(301.0, HEAD + 50.0)),
        Out::Commit(vec![Act::Pick(ids(&["k2"]))]),
        "a click"
    );
    assert_eq!(
        hand.input(&place, &press(301.0, HEAD + 150.0, Button::Left)),
        Out::Preview {
            actions: vec![Act::Pick(ids(&["s2"]))],
            readout: None
        }
    );
    assert_eq!(hand.input(&place, &moved(302.0, HEAD + 150.0)), Out::Nothing, "not a drag yet");
    assert_eq!(
        hand.input(&place, &moved(321.0, HEAD + 150.0)),
        Out::Preview {
            actions: vec![Act::Carry(0.2)],
            readout: None
        }
    );
    assert_eq!(
        hand.input(&place, &let_go(321.0, HEAD + 150.0)),
        Out::Commit(vec![Act::Carried(0.2)]),
        "one step"
    );
}

#[test]
fn keys_held_add_to_the_picked_hits_or_take_one_out() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    hand.scene().borrow_mut().picked = ids(&["k1"]);
    let shift = tool::Held {
        shift: true,
        ..tool::Held::NONE
    };
    let alt = tool::Held {
        alt: true,
        ..tool::Held::NONE
    };
    assert_eq!(
        hand.input(&place, &press_with(200.0, HEAD + 150.0, shift, 1)),
        Out::Commit(vec![Act::Pick(ids(&["k1", "s1"]))])
    );
    assert_eq!(
        hand.input(&place, &press_with(100.0, HEAD + 50.0, shift, 1)),
        Out::Commit(vec![Act::Pick(ids(&[]))]),
        "picked already: let go"
    );
    assert_eq!(
        hand.input(&place, &press_with(200.0, HEAD + 150.0, alt, 1)),
        Out::Commit(vec![Act::Remove(ids(&["s1"]))])
    );
}

#[test]
fn a_double_click_adds_a_hit_of_the_drum_its_over() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut twice = |y: f64| hand.input(&place, &press_with(500.0, y, tool::Held::NONE, 2));
    assert_eq!(twice(HEAD + 150.0), Out::Commit(vec![Act::Add(ClassLabel::new("Snare"), 5.0)]));
    assert_eq!(
        twice(RULER + 5.0),
        Out::Commit(vec![Act::Add(ClassLabel::new("Kick"), 5.0)]),
        "in its row"
    );
    assert_eq!(twice(HEAD + 250.0), Out::Nothing, "a mic of no drum");
}

#[test]
fn a_band_picks_the_hits_of_the_drums_it_goes_over() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut band = |top: f64, bottom: f64| {
        hand.input(&place, &press(50.0, top, Button::Left));
        hand.input(&place, &let_go(400.0, bottom))
    };
    assert_eq!(band(HEAD + 20.0, HEAD + 80.0), Out::Commit(vec![Act::Pick(ids(&["k1", "k2"]))]));
    assert_eq!(
        band(HEAD + 20.0, HEAD + 180.0),
        Out::Commit(vec![Act::Pick(ids(&["k1", "k2", "s1", "s2"]))])
    );
    assert_eq!(
        band(HEAD + 220.0, HEAD + 280.0),
        Out::Commit(vec![Act::Pick(ids(&["k1", "k2", "s1", "s2"]))]),
        "a room hears every drum"
    );
    assert_eq!(
        band(RULER + HIT_ROW + 2.0, RULER + HIT_ROW + 12.0),
        Out::Commit(vec![Act::Pick(ids(&["s1", "s2"]))]),
        "the snare's row"
    );
}

#[test]
fn the_next_hit_is_after_the_picked_one_else_after_the_playhead() {
    let marks = [mark("a", "Kick", 1.0), mark("b", "Snare", 2.0), mark("c", "Kick", 3.0)];
    let next =
        |picked: &[&str], playhead: f64, forward: bool| hits::next(&marks, &ids(picked), playhead, forward).map(|mark| mark.id.0.clone());
    assert_eq!(next(&[], 1.5, true).as_deref(), Some("b"));
    assert_eq!(next(&["b"], 0.0, true).as_deref(), Some("c"));
    assert_eq!(next(&["b", "c"], 0.0, false).as_deref(), Some("a"));
    assert_eq!(next(&["c"], 0.0, true), None);
}

#[test]
fn the_ruler_puts_the_playhead_where_its_let_go() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    assert_eq!(
        hand.input(&place, &press(200.0, 10.0, Button::Left)),
        Out::Preview {
            actions: vec![Act::Line(2.0, None)],
            readout: None
        }
    );
    let _ = hand.input(
        &place,
        &Input::Move {
            at: Point { x: 300.0, y: 10.0 },
            held: tool::Held::default(),
        },
    );
    assert_eq!(
        hand.input(
            &place,
            &Input::Release {
                at: Point { x: 400.0, y: 10.0 },
                held: tool::Held::default()
            }
        ),
        Out::Commit(vec![Act::Edit(Edit::Seek(4.0))])
    );
}

#[test]
fn the_middle_button_carries_the_lanes() {
    let (mut hand, _) = hand();
    let place = geometry(HEAD, (1000.0, 450.0));
    let _ = hand.input(&place, &press(500.0, 200.0, Button::Middle));
    let Out::Preview { actions, .. } = hand.input(
        &place,
        &Input::Move {
            at: Point { x: 300.0, y: 200.0 },
            held: tool::Held::default(),
        },
    ) else {
        panic!("it moves as it's dragged")
    };
    let [Act::Look(camera)] = &actions[..] else { panic!("{actions:?}") };
    assert!((camera.from - 2.0).abs() < 1e-9, "{camera:?}");
}

#[test]
fn the_wheel_zooms_scrolls_and_stretches_by_the_keys_held() {
    let camera = Camera {
        from: 10.0,
        zoom: 100.0,
        top: 0.0,
        lane: 200.0,
        gain: 1.0,
    };
    let turn = |ctrl, shift, alt, lines| {
        wheeled(
            camera,
            &EXTENT,
            (500.0, 100.0),
            (lines, 0.0),
            tool::Held {
                ctrl,
                shift,
                alt,
                meta: false,
            },
        )
    };
    assert!(turn(false, false, false, 1.0).top > 0.0, "down the lanes");
    assert!(turn(false, true, false, 1.0).from > 10.0, "along");
    let zoomed = turn(true, false, false, -1.0);
    assert!(
        zoomed.zoom > 100.0 && (zoomed.time_at(500.0) - 15.0).abs() < 1e-9,
        "in, about the pointer: {zoomed:?}"
    );
    assert!(turn(false, false, true, -1.0).lane > 200.0);
    assert!(turn(true, true, false, -1.0).gain > 1.0);
    let short = Camera { lane: 50.0, ..camera };
    assert!(
        wheeled(short, &EXTENT, (500.0, 100.0), (-1.0, 0.0), tool::Held::default()).zoom > 100.0,
        "nothing to scroll down to: it zooms"
    );
}

// ── keys and fingers ────────────────────────────────────────────────────

#[test]
fn it_opens_over_the_selection_and_a_key_shows_everything_again() {
    let open = look::opening(Some((20.0, 30.0)), &EXTENT);
    assert!(open.x_of(20.0) >= 0.0 && open.x_of(30.0) <= 1000.0 && open.zoom > 90.0, "{open:?}");
    let all = look::key(AudioKey::FitAll, open, &EXTENT, 0.0, None).expect("a look");
    assert!(all.x_of(0.0) >= 0.0 && all.x_of(100.0) <= 1000.0, "{all:?}");
    assert_eq!(
        look::key(AudioKey::FitSelection, open, &EXTENT, 0.0, None),
        None,
        "nothing selected"
    );
    let nearer = look::key(AudioKey::ZoomIn, open, &EXTENT, 25.0, None).expect("a look");
    assert!(
        (nearer.x_of(25.0) - open.x_of(25.0)).abs() < 1e-6,
        "the playhead stays where it was"
    );
}

#[test]
fn one_finger_pans_two_pinch_and_a_touch_is_a_tap() {
    let mut fingers = Fingers::default();
    fingers.press(1, (100.0, 100.0), 0.0, false);
    assert_eq!(fingers.slide(1, (103.0, 100.0)), Touched::Nothing, "a tap's wander");
    assert_eq!(fingers.lift(1, (103.0, 100.0), 100.0), Touched::Tap((100.0, 100.0)));
    fingers.press(1, (100.0, 100.0), 0.0, false);
    assert_eq!(fingers.slide(1, (140.0, 100.0)), Touched::Pan(40.0, 0.0));
    fingers.press(2, (240.0, 100.0), 50.0, false);
    let Touched::Pinch { across, down, .. } = fingers.slide(2, (260.0, 100.0)) else {
        panic!("two fingers pinch")
    };
    assert!((across - 1.2).abs() < 1e-9 && (down - 1.0).abs() < 1e-9);
    assert_eq!(
        (fingers.lift(2, (260.0, 100.0), 90.0), fingers.lift(1, (140.0, 100.0), 95.0)),
        (Touched::Nothing, Touched::Nothing),
        "no tap after a pinch"
    );
}

/// The playhead carried along the ruler, checked against the tool contract's
/// promises.
struct SeekRig(Hand);

impl tool_conformance::Rig for SeekRig {
    type Tool = Hand;
    fn tool(&mut self) -> &mut Hand {
        &mut self.0
    }
    fn geometry(&self) -> tool::Geometry {
        geometry(34.0, (1000.0, 334.0))
    }
    fn start(&self) -> Vec<Input> {
        vec![
            press(100.0, 5.0, Button::Left),
            Input::Move {
                at: Point { x: 300.0, y: 5.0 },
                held: tool::Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 300.0, y: 5.0 },
            held: tool::Held::NONE,
        }
    }
}

fn seek_rig() -> SeekRig {
    SeekRig(hand().0)
}

tool_conformance::suite!(seek_rig);

// ── the tools ───────────────────────────────────────────────────────────

/// [`hand`] with `tool` in hand and the slices' audio under it.
fn cutter(tool: EditTool) -> Hand {
    let (hand, _) = hand();
    {
        let scene = hand.scene();
        let mut scene = scene.borrow_mut();
        let on = |row: &Row| -> Vec<Item> {
            row.slices
                .iter()
                .map(|slice| Item {
                    offset: slice.from + 1.0,
                    ..Item::new(slice.item, row.track, audio_item::KIND, slice.from, slice.to - slice.from)
                })
                .collect()
        };
        let plays: Vec<Rc<Vec<Item>>> = scene.rows.iter().map(|row| Rc::new(on(row))).collect();
        let items = item::Items::from_items(plays.iter().flat_map(|items| items.iter().cloned()));
        (scene.tool, scene.audio) = (tool, Some((plays, items)));
    }
    hand
}

/// The item actions `out` commits, by item.
fn cuts(out: Out<Act>) -> Vec<ItemAction> {
    match out {
        Out::Commit(acts) => match &acts[..] {
            [Act::Edit(Edit::Items(actions) | Edit::Slipped(actions))] => actions.clone(),
            other => panic!("no edit of the audio: {other:?}"),
        },
        other => panic!("nothing done: {other:?}"),
    }
}

#[test]
fn the_slice_tool_cuts_every_mic_a_little_before_the_hit_its_near() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let split = |id: u64, at: f64, new: u64| ItemAction::SplitItem {
        id: ItemId(id),
        at,
        new_id: ItemId(new),
    };
    let mut hand = cutter(EditTool::Slice);
    assert_eq!(
        cuts(hand.input(&place, &press(700.0, HEAD + 50.0, Button::Left))),
        [split(1, 7.0, 32), split(11, 7.0, 33), split(21, 7.0, 34)]
    );
    // On a hit, or beside it, the cut goes before its attack; its row still
    // takes hold of the hit.
    assert_eq!(
        cuts(hand.input(&place, &press(200.0, HEAD + 250.0, Button::Left)))[0],
        split(0, 1.995, 32)
    );
    assert!(
        matches!(hand.input(&place, &press(200.0, RULER + HIT_ROW + 4.0, Button::Left)), Out::Preview { actions, .. } if matches!(actions[..], [Act::Pick(_)]))
    );
    hand.input(&place, &let_go(200.0, RULER + HIT_ROW + 4.0));
    assert_eq!(
        cuts(hand.input(&place, &press(206.0, HEAD + 250.0, Button::Left)))[0],
        split(0, 1.995, 32)
    );
    assert_eq!(
        cuts(hand.input(&place, &press(700.0, HEAD + 350.0, Button::Left))),
        [split(31, 7.0, 32)],
        "the one edited alone"
    );
}

#[test]
fn a_tool_dragged_is_drawn_as_it_goes_and_done_once() {
    let place = geometry(HEAD, (1000.0, 450.0));
    for (tool, x) in [
        (EditTool::Slip, 700.0),
        (EditTool::Trim, 520.0),
        (EditTool::Fade, 520.0),
        (EditTool::Pointer, 502.0),
    ] {
        let mut hand = cutter(tool);
        assert_eq!(
            hand.input(&place, &press(x, HEAD + 50.0, Button::Left)),
            Out::Nothing,
            "{tool:?} held"
        );
        let Out::Preview { actions, .. } = hand.input(&place, &moved(x + 40.0, HEAD + 50.0)) else {
            panic!("{tool:?} draws nothing")
        };
        let [Act::Cut(drawn)] = &actions[..] else {
            panic!("{tool:?}: {actions:?}")
        };
        let done = cuts(hand.input(&place, &let_go(x + 40.0, HEAD + 50.0)));
        assert_eq!(&done, drawn, "{tool:?}: what's drawn is what's done");
        let of: BTreeSet<u64> = done.iter().filter_map(ItemAction::moves_or_reshapes).map(|id| id.0 / 10).collect();
        assert_eq!(
            of,
            BTreeSet::from([0, 1, 2]),
            "{tool:?}: every mic of the kit, and not the one edited alone"
        );
    }
}

#[test]
fn a_slice_slid_by_hand_holds_the_hits_that_went_with_it_until_theyre_let_go() {
    use editing::{EditGroupId, EditingAction, Event};
    let mut project = cut(LaneId(2));
    let mut kit = project.editing.group(EditGroupId(1)).expect("the kit").clone();
    kit.tracks[0].classes = [ClassLabel::new("Kick")].into();
    kit.events = [0.1, 2.0, 7.0]
        .map(|at| Event::new(EventId(format!("k{at}")), ClassLabel::new("Kick"), at))
        .to_vec();
    project.editing = editing::Editing::from_groups([kit]);
    // The edit plays its first 4 s from 0.5 s on; now heard 0.2 s earlier.
    let slip = ItemAction::SlipItem { id: ItemId(20), by: 0.2 };
    let slid = project.apply_all(&[slip.into()]).expect("slid");
    let held = hits::placed(&project, &slid);
    let [EditingAction::SetPlaced { placed, .. }] = &held[..] else {
        panic!("{held:?}")
    };
    // The one at 7 s plays nowhere, and the one at 0.1 went past the start.
    assert_eq!(placed.keys().collect::<Vec<_>>(), [&EventId::new("k2")]);
    assert!((placed[&EventId::new("k2")].expect("a place") - 2.3).abs() < 1e-6, "{placed:?}");
    assert!(hits::placed(&project, &project).is_empty());
    // Before the first cut they're where the recording is, held nowhere.
    let uncut = |project: &ProjectState| {
        let mut project = project.clone();
        let mut kit = project.editing.group(EditGroupId(1)).expect("the kit").clone();
        kit.tracks.iter_mut().for_each(|mic| mic.lanes = None);
        project.editing = editing::Editing::from_groups([kit]);
        project
    };
    assert!(hits::placed(&uncut(&project), &uncut(&slid)).is_empty());

    let done = slid.apply_all(&held.into_iter().map(Into::into).collect::<Vec<_>>()).expect("held");
    let kit = done.editing.group(EditGroupId(1)).expect("the kit");
    let picked = ids(&["k2"]);
    assert!(hits::all_locked(kit, &picked), "drawn as held");
    let free = done
        .apply_all(&hits::locked(kit, &picked).into_iter().map(Into::into).collect::<Vec<_>>())
        .expect("let go");
    let event = free
        .editing
        .group(EditGroupId(1))
        .and_then(|kit| kit.event(&EventId::new("k2")).cloned());
    assert_eq!(event.expect("it").placed, None);
}

#[test]
fn the_recording_on_show_is_never_cut() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = cutter(EditTool::Slice);
    hand.scene().borrow_mut().audio = None;
    assert_eq!(hand.input(&place, &press(700.0, HEAD + 50.0, Button::Left)), Out::Nothing);
    assert!(
        matches!(hand.input(&place, &let_go(700.0, HEAD + 50.0)), Out::Commit(acts) if acts.contains(&Act::Edit(Edit::Seek(7.0)))),
        "a click, as with the pointer"
    );
}

/// A comp plays a stretch of an item: its join is no edge of the item's, and
/// the take under it is never cut to it, nor any other mic without it.
#[test]
fn a_piece_of_a_comp_is_never_slipped_trimmed_or_faded() {
    let place = geometry(HEAD, (1000.0, 450.0));
    for (tool, x) in [
        (EditTool::Slip, 250.0),
        (EditTool::Trim, 520.0),
        (EditTool::Fade, 520.0),
        (EditTool::Pointer, 502.0),
    ] {
        let mut hand = cutter(tool);
        {
            // What's played to 5 s was recorded to 8.
            let scene = hand.scene();
            let mut scene = scene.borrow_mut();
            let (_, items) = scene.audio.as_mut().expect("the audio");
            let longer = ItemAction::TrimItem {
                id: ItemId(0),
                start: 0.0,
                end: 8.0,
            };
            items.apply_in_place(&longer).expect("a longer take");
        }
        hand.input(&place, &press(x, HEAD + 50.0, Button::Left));
        hand.input(&place, &moved(x + 40.0, HEAD + 50.0));
        let out = hand.input(&place, &let_go(x + 40.0, HEAD + 50.0));
        let cut = |acts: &[Act]| acts.iter().any(|act| matches!(act, Act::Edit(Edit::Items(_) | Edit::Slipped(_))));
        assert!(matches!(&out, Out::Commit(acts) if !cut(acts)), "{tool:?}: {out:?}");
        assert!(hand.scene().borrow().taken_out(0, 2.5).is_empty(), "nor taken out");
    }
}

#[test]
fn a_slice_is_taken_out_of_every_mic_edited_with_it() {
    let hand = cutter(EditTool::Pointer);
    let scene = hand.scene();
    // Whatever else is selected in the song.
    scene.borrow_mut().selected = BTreeSet::from([ItemId(77)]);
    let gone = |row: usize| -> Vec<ItemAction> { scene.borrow().taken_out(row, 7.0) };
    let removed = |ids: &[u64]| -> Vec<ItemAction> { ids.iter().map(|id| ItemAction::RemoveItem { id: ItemId(*id) }).collect() };
    assert_eq!(gone(1), removed(&[1, 11, 21]));
    assert_eq!(gone(3), removed(&[31]), "the one edited alone");
}

#[test]
fn deleting_with_no_hit_picked_takes_nothing_away() {
    let kit = Some(editing::EditGroupId(1));
    assert_eq!(hits::deleted(kit, &Picked::new()), None);
    assert_eq!(hits::deleted(None, &ids(&["k1"])), None);
    let Some(Edit::Editing(actions)) = hits::deleted(kit, &ids(&["k1"])) else {
        panic!("a hit picked")
    };
    assert!(
        matches!(&actions[..], [editing::EditingAction::RemoveEditEvents { ids, .. }] if ids[..] == [EventId::new("k1")]),
        "{actions:?}"
    );
}

#[test]
fn escape_lets_go_of_the_drag_first_and_keeps_the_picked_hits() {
    let place = geometry(HEAD, (1000.0, 450.0));
    for (tool, x) in [
        (EditTool::Slip, 700.0),
        (EditTool::Trim, 520.0),
        (EditTool::Fade, 520.0),
        (EditTool::Pointer, 502.0),
    ] {
        let mut hand = cutter(tool);
        let scene = hand.scene();
        scene.borrow_mut().picked = ids(&["k1"]);
        hand.input(&place, &press(x, HEAD + 50.0, Button::Left));
        hand.input(&place, &moved(x + 40.0, HEAD + 50.0));
        assert_eq!(scene.borrow().lets_go(), LetGo::Drag, "{tool:?}");
        assert_eq!(hand.input(&place, &Input::Cancel), Out::Cancel);
        assert_eq!(
            hand.input(&place, &let_go(x + 40.0, HEAD + 50.0)),
            Out::Nothing,
            "{tool:?}: nothing's done"
        );
        assert_eq!(scene.borrow().picked, ids(&["k1"]));
        assert_eq!(scene.borrow().lets_go(), LetGo::Hits, "the next one");
        scene.borrow_mut().picked.clear();
        assert_eq!(scene.borrow().lets_go(), LetGo::Slices);
    }
}

#[test]
fn the_wheel_in_a_drag_moves_the_lanes_and_the_drag_goes_on() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let y = HEAD + 50.0;
    let mut hand = cutter(EditTool::Slip);
    let scene = hand.scene();
    hand.input(&place, &press(700.0, y, Button::Left));
    hand.input(&place, &moved(740.0, y));
    let along = Input::Wheel {
        at: Point { x: 740.0, y },
        lines: 1.0,
        across: 0.0,
        held: tool::Held {
            shift: true,
            ..tool::Held::NONE
        },
    };
    let Out::Preview { actions, .. } = hand.input(&place, &along) else {
        panic!("the drag's let go of")
    };
    let [Act::Look(camera), Act::Cut(drawn)] = &actions[..] else {
        panic!("{actions:?}")
    };
    assert!(camera.from > 0.5, "along: {camera:?}");
    // The window looks there at once.
    scene.borrow().aim.set(Some(*camera));
    assert_eq!(
        hand.input(&place, &press(740.0, y, Button::Right)),
        Out::Nothing,
        "no menu in the middle of it"
    );
    let done = cuts(hand.input(&place, &let_go(740.0, y)));
    assert_eq!(&done, drawn, "what's drawn is what's done");
    let Some(ItemAction::SlipItem { by, .. }) = done.first() else {
        panic!("{done:?}")
    };
    // From the second pressed on to the one now under the pointer.
    assert!((-by - (camera.time_at(740.0) - 7.0)).abs() < 1e-6, "{by}");
}

#[test]
fn a_band_and_the_lanes_held_go_on_through_the_wheel() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let (mut hand, aim) = hand();
    let nearer = |x: f64, y: f64| Input::Wheel {
        at: Point { x, y },
        lines: -1.0,
        across: 0.0,
        held: tool::Held {
            ctrl: true,
            ..tool::Held::NONE
        },
    };
    let look = |out: Out<Act>| match out {
        Out::Preview { actions, .. } => match actions[..] {
            [Act::Look(camera), ..] => camera,
            _ => panic!("{actions:?}"),
        },
        other => panic!("let go of: {other:?}"),
    };
    // From before the first kick, to between the kicks: zoomed about there.
    hand.input(&place, &press(50.0, HEAD + 20.0, Button::Left));
    hand.input(&place, &moved(250.0, HEAD + 80.0));
    aim.set(Some(look(hand.input(&place, &nearer(250.0, HEAD + 80.0)))));
    assert_eq!(
        hand.input(&place, &let_go(250.0, HEAD + 80.0)),
        Out::Commit(vec![Act::Pick(ids(&["k1"]))]),
        "from where it was begun"
    );
    // The middle button's: carried on from the camera as it is now.
    hand.input(&place, &press(500.0, 200.0, Button::Middle));
    let now = look(hand.input(&place, &nearer(500.0, 200.0)));
    aim.set(Some(now));
    let moved = look(hand.input(&place, &moved(400.0, 200.0)));
    assert!((moved.from - now.from - 100.0 / now.zoom).abs() < 1e-9 && moved.zoom == now.zoom);
}

#[test]
fn filling_the_gaps_leaves_the_recordings_own_stops_silent() {
    let hand = cutter(EditTool::Pointer);
    let scene = hand.scene();
    // One mic of its own, its second half 20 ms late.
    let half = |id: u64, position: f64, length: f64, offset: f64| Item {
        offset,
        ..audio(id, 3, position, length)
    };
    let edit = Rc::new(vec![half(1, 0.0, 5.0, 0.0), half(2, 5.02, 5.0, 5.0)]);
    let filled = |recorded: Vec<Item>| {
        let mut scene = scene.borrow_mut();
        scene.audio = Some((vec![edit.clone(); 4], item::Items::from_items(edit.iter().cloned())));
        scene.recorded = vec![Rc::new(recorded); 4];
        scene.filled(3, (f64::NEG_INFINITY, f64::INFINITY))
    };
    assert!(!filled(vec![half(3, 0.0, 10.0, 0.0)]).is_empty(), "it sounded there");
    // Recorded in two, silent between them.
    let edit_of_two = vec![half(3, 0.0, 5.0, 0.0), half(4, 5.02, 5.0, 5.0)];
    assert!(filled(edit_of_two).is_empty(), "it stopped there itself");
    assert!(filled(Vec::new()).is_empty(), "cut from nothing known");
}

/// An edit made while the recording is heard would be missing once the edit
/// is again.
#[test]
fn a_recording_heard_to_compare_is_not_for_editing() {
    let edited = cut(LaneId(2));
    let kit = edited.editing.group(editing::EditGroupId(1)).expect("the kit").clone();
    let turned: Vec<_> = turned_to(&edited, &kit, Side::Recorded).into_iter().map(Into::into).collect();
    let compared = edited.apply_all(&turned).expect("heard");
    let split = |id| {
        project::ProjectAction::from(ItemAction::SplitItem {
            id: ItemId(id),
            at: 2.0,
            new_id: ItemId(99),
        })
    };
    let remove = project::ProjectAction::from(ItemAction::RemoveItem { id: ItemId(10) });
    assert!(compared.changes_compared(&split(10)) && compared.changes_compared(&remove));
    assert!(!compared.changes_compared(&split(20)), "the edit, on its own lane");
    assert!(!edited.changes_compared(&split(10)), "nothing is compared");
    // The recording chosen in the song itself is what's being edited.
    assert!(!cut(LaneId(1)).changes_compared(&split(10)));
}

// ── an item's line, its pins and its takes ──────────────────────────────

/// Where a lane's line at `height` of `row` is, at `second`.
fn on_line(row: usize, second: f64, height: f64) -> (f64, f64) {
    (
        second * 100.0,
        HEAD + row as f64 * 100.0 + audio_editor_canvas::line_y(height, 99.0),
    )
}

/// The slices of [`hand`], every one from the middle of its recording and
/// played at double speed, with `envelope` on item 1 (5 s to 100 s).
fn liner(tool: EditTool, line: audio_editor::Line, points: &[(f64, f64)]) -> Hand {
    use automation::{Automation, Envelope, EnvelopeId};
    let hand = cutter(tool);
    {
        let scene = hand.scene();
        let mut scene = scene.borrow_mut();
        let (plays, _) = scene.audio.take().expect("its audio");
        let plays: Vec<Rc<Vec<Item>>> = plays
            .iter()
            .map(|items| {
                let on = items.iter().map(|item| Item {
                    offset: 3.0,
                    rate: 2.0,
                    ..audio(item.id.0, item.track.0, item.position, item.length)
                });
                Rc::new(on.collect())
            })
            .collect();
        let items = item::Items::from_items(plays.iter().flat_map(|items| items.iter().cloned()));
        scene.audio = Some((plays, items));
        scene.line = line;
        if !points.is_empty() {
            let mut own = Envelope::new(EnvelopeId(7), super::lines::target(line, ItemId(1)));
            own.points = points.iter().map(|&(at, value)| curve::Point::new(at, value)).collect();
            scene.automation = Automation::from_envelopes([own]);
        }
    }
    hand
}

/// The envelope of `line` on item 1 once `out` is done.
fn after(hand: &Hand, out: Out<Act>, line: audio_editor::Line) -> automation::Envelope {
    let Out::Commit(acts) = out else { panic!("nothing done: {out:?}") };
    let scene = hand.scene();
    let mut scene = scene.borrow_mut();
    for act in acts {
        match act {
            Act::Edit(Edit::Envelope(action)) => scene.automation = scene.automation.apply(&action).expect("the song takes it"),
            Act::Points(points) => scene.points = points,
            other => panic!("not of the line: {other:?}"),
        }
    }
    let (own, new) = super::lines::envelope(&scene.automation, line, ItemId(1));
    assert!(!new, "it's in the song");
    own
}

fn height_of(line: audio_editor::Line, value: f64) -> f64 {
    automation_lane::Scale::of(&super::lines::target(line, ItemId(1)).address()).height(value)
}

fn close(points: &[curve::Point], want: &[(f64, f64)]) -> bool {
    points.len() == want.len()
        && points
            .iter()
            .zip(want)
            .all(|(is, want)| (is.at - want.0).abs() < 1e-6 && (is.value - want.1).abs() < 0.01)
}

/// Item 1 starts at 5 s, 3 s into its recording, at double speed: its
/// envelope counts from 5 s, whatever it plays.
#[test]
fn a_point_is_added_dragged_put_back_and_taken_away_where_its_heard() {
    use audio_editor::Line;
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = liner(EditTool::Level, Line::Pan, &[]);
    let (x, y) = on_line(0, 7.0, height_of(Line::Pan, 0.5));
    let out = hand.input(&place, &press_with(x, y, tool::Held::default(), 2));
    let own = after(&hand, out, Line::Pan);
    assert!(close(&own.points, &[(2.0, 0.5)]), "a double-click: {:?}", own.points);

    // Dragged a second later and to the left; what's drawn is what's done.
    let (to_x, to_y) = on_line(0, 8.0, height_of(Line::Pan, -0.5));
    hand.input(&place, &press(x, y, Button::Left));
    let Out::Preview { actions, .. } = hand.input(&place, &moved(to_x, to_y)) else {
        panic!("drawn")
    };
    let drawn = actions
        .iter()
        .find_map(|act| if let Act::Ride(action) = act { Some(action.clone()) } else { None });
    let done = hand.input(&place, &let_go(to_x, to_y));
    assert_eq!(done, Out::Commit(vec![Act::Edit(Edit::Envelope(drawn.expect("its line")))]));
    assert!(
        actions
            .iter()
            .any(|act| matches!(act, Act::Said(_, _, words) if words == "50 % left")),
        "{actions:?}"
    );
    let own = after(&hand, done, Line::Pan);
    assert!(close(&own.points, &[(3.0, -0.5)]), "{:?}", own.points);

    // Double-clicked, it's back in the middle; with Alt it goes.
    let out = hand.input(&place, &press_with(to_x, to_y, tool::Held::default(), 2));
    assert!(close(&after(&hand, out, Line::Pan).points, &[(3.0, 0.0)]));
    let (x, y) = on_line(0, 8.0, height_of(Line::Pan, 0.0));
    let alt = tool::Held {
        alt: true,
        ..tool::Held::default()
    };
    let out = hand.input(&place, &press_with(x, y, alt, 1));
    assert!(after(&hand, out, Line::Pan).points.is_empty());
}

#[test]
fn points_picked_with_a_band_move_as_one_and_stay_in_the_item() {
    use audio_editor::Line;
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = liner(EditTool::Level, Line::Pan, &[(1.0, 0.0), (2.0, 0.5), (4.0, 0.0)]);
    let ((x, y), (to_x, to_y)) = (on_line(0, 5.5, 1.0), on_line(0, 7.5, 0.2));
    hand.input(&place, &press(x, y, Button::Left));
    assert!(
        matches!(hand.input(&place, &moved(to_x, to_y)), Out::Preview { actions, .. } if actions.iter().any(|act| matches!(act, Act::Band(_)))),
        "the band's drawn"
    );
    let out = hand.input(&place, &let_go(to_x, to_y));
    after(&hand, out, Line::Pan);
    assert_eq!(hand.scene().borrow().points.as_ref().map(|set| set.ids.len()), Some(2));

    let mut drag = |by: f64| {
        let ((x, y), (to_x, to_y)) = (
            on_line(0, 7.0, height_of(Line::Pan, 0.5)),
            on_line(0, 7.0 + by, height_of(Line::Pan, 0.25)),
        );
        hand.input(&place, &press(x, y, Button::Left));
        hand.input(&place, &moved(to_x, to_y));
        let out = hand.input(&place, &let_go(to_x, to_y));
        let Out::Commit(acts) = out else { panic!("{out:?}") };
        let [Act::Edit(Edit::Envelope(action))] = &acts[..] else {
            panic!("one step: {acts:?}")
        };
        let scene = hand.scene();
        let moved = scene.borrow().automation.apply(action).expect("it moves");
        moved.envelopes()[0].points.clone()
    };
    assert!(close(&drag(0.5), &[(1.5, -0.25), (2.5, 0.25), (4.0, 0.0)]));
    let early = drag(-3.0);
    assert!(
        early.iter().any(|point| point.at == 0.0) && early.iter().all(|point| point.at >= 0.0),
        "{early:?}"
    );
}

#[test]
fn the_pencil_writes_the_path_drawn_from_the_items_own_start() {
    use audio_editor::Line;
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = liner(EditTool::Draw, Line::Pan, &[(0.5, 1.0), (2.0, 1.0), (4.5, 1.0)]);
    let at = |second: f64| on_line(0, second, height_of(Line::Pan, (second - 7.0) / 2.0));
    let (x, y) = at(6.0);
    hand.input(&place, &press(x, y, Button::Left));
    for step in 1..=20 {
        let (x, y) = at(6.0 + f64::from(step) / 10.0);
        hand.input(&place, &moved(x, y));
    }
    let (x, y) = at(8.0);
    let out = hand.input(&place, &let_go(x, y));
    let own = after(&hand, out, Line::Pan);
    let value = |at: f64| own.value_at(at).expect("a line");
    assert!(
        (value(1.05) + 0.475).abs() < 0.1 && value(2.0).abs() < 0.1 && (value(2.95) - 0.475).abs() < 0.1,
        "{:?}",
        own.points
    );
    assert!(
        (value(0.5) - 1.0).abs() < 1e-9 && (value(4.5) - 1.0).abs() < 1e-9,
        "the rest is as it was"
    );
    assert!(own.points.len() < 12, "thinned: {}", own.points.len());
}

#[test]
fn a_volume_with_no_points_is_the_gain_of_every_mic_edited_together() {
    use audio_editor::Line;
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = liner(EditTool::Level, Line::Volume, &[]);
    let (x, y) = on_line(0, 7.0, height_of(Line::Volume, 1.0));
    let (_, to_y) = on_line(0, 7.0, height_of(Line::Volume, 0.5));
    hand.input(&place, &press(x, y, Button::Left));
    assert!(matches!(hand.input(&place, &moved(x, to_y)), Out::Preview { actions, .. } if matches!(actions[0], Act::Cut(_))));
    let done = cuts(hand.input(&place, &let_go(x, to_y)));
    let gains: Vec<(u64, f64)> = done
        .iter()
        .map(|action| match action {
            ItemAction::SetItemData { id, data } => (id.0, audio_item::AudioItem::from_data(data).expect("audio").gain),
            other => panic!("not a gain: {other:?}"),
        })
        .collect();
    assert_eq!(
        gains.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [1, 11, 21],
        "not the one edited alone"
    );
    assert!(gains.iter().all(|(_, gain)| (gain - 0.5).abs() < 0.01), "{gains:?}");
}

/// The same place on the line whatever the envelope counts in.
#[test]
fn an_envelope_in_beats_is_drawn_and_edited_where_its_heard() {
    use super::lines::Clock;
    use automation::{Envelope, EnvelopeId, EnvelopeTime, Target};
    let tempo = tempo_map::TempoMap::default();
    let item = audio(1, 1, 5.0, 10.0);
    let own = Envelope {
        time: EnvelopeTime::Beats,
        ..Envelope::new(EnvelopeId(1), Target::ItemPan(ItemId(1)))
    };
    let clock = Clock::of(&item, &own, &tempo);
    assert!((clock.own(6.0) - 2.0).abs() < 1e-9, "two beats into it at 120: {}", clock.own(6.0));
    assert!((clock.song(clock.own(7.3)) - 7.3).abs() < 1e-9);
}

#[test]
fn the_sound_is_pinned_and_dragged_on_every_mic_and_a_pin_taken_out() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = liner(EditTool::Stretch, audio_editor::Line::Volume, &[]);
    let y = HEAD + 50.0;
    hand.input(&place, &press(700.0, y, Button::Left));
    let pinned = cuts(hand.input(&place, &let_go(700.0, y)));
    let pins: Vec<(u64, f64)> = pinned
        .iter()
        .map(|action| match action {
            ItemAction::AddStretchMarker { id, marker } => (id.0, marker.position),
            other => panic!("not a pin: {other:?}"),
        })
        .collect();
    // 2 s in, at double speed.
    assert_eq!(
        pins,
        [(1, 4.0), (11, 4.0), (21, 4.0)],
        "nothing moves, on every mic but the one alone"
    );
    {
        let scene = hand.scene();
        let mut scene = scene.borrow_mut();
        let (plays, items) = scene.audio.take().expect("its audio");
        let mut items = items;
        items.apply_each(&pinned).expect("pinned");
        let plays = plays
            .iter()
            .map(|on| Rc::new(on.iter().map(|item| items.get(item.id).expect("kept").clone()).collect()))
            .collect();
        scene.audio = Some((plays, items));
    }
    // That pin a tenth of a second later: what's drawn is what's done.
    hand.input(&place, &press(701.0, y, Button::Left));
    let Out::Preview { actions, .. } = hand.input(&place, &moved(711.0, y)) else {
        panic!("drawn")
    };
    let done = cuts(hand.input(&place, &let_go(711.0, y)));
    assert_eq!(actions, [Act::Cut(done.clone())]);
    let mut items = hand.scene().borrow().audio.as_ref().expect("audio").1.clone();
    items.apply_each(&done).expect("moved");
    for id in [1, 11, 21] {
        let item = items.get(ItemId(id)).expect("kept");
        let places: Vec<f64> = super::pins::places(std::slice::from_ref(item)).collect();
        assert!(places.iter().any(|at| (at - 7.1).abs() < 0.011), "{id}: {places:?}");
    }
    let alt = tool::Held {
        alt: true,
        ..tool::Held::default()
    };
    let out = cuts(hand.input(&place, &press_with(700.0, y, alt, 1)));
    assert_eq!(out.len(), 3, "taken out of each: {out:?}");
}

#[test]
fn a_drag_over_a_take_swipes_it_into_the_comp() {
    let place = geometry(HEAD, (1000.0, 450.0));
    let mut hand = cutter(EditTool::Slice);
    hand.scene().borrow_mut().rows[2].take = Some(LaneId(4));
    let y = HEAD + 250.0;
    assert_eq!(
        hand.input(&place, &press(200.0, y, Button::Left)),
        Out::Nothing,
        "a take's never cut"
    );
    assert_eq!(
        hand.input(&place, &moved(450.0, y)),
        Out::Preview {
            actions: vec![Act::Swipe(2, 2.0, 4.5)],
            readout: None
        }
    );
    assert_eq!(
        hand.input(&place, &let_go(450.0, y)),
        Out::Commit(vec![Act::Edit(Edit::Swipe {
            track: TrackId(2),
            lane: LaneId(4),
            from: 2.0,
            to: 4.5
        })])
    );
}
