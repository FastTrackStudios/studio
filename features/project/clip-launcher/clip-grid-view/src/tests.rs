//! What the grid shows and asks for, and the grid drawn and pressed with no
//! screen.

use std::cell::RefCell;
use std::rc::Rc;

use clip_grid::{Clip, ClipsNow, Coming, Plays, TrackNow};
use headless_window::Headless;
use item::{Item, ItemId};
use project::{Parts, ProjectAction, ProjectState};
use track::Track;

use super::*;

const DRUMS: TrackId = TrackId(1);
const BASS: TrackId = TrackId(2);
const ONE: SceneId = SceneId(1);
const TWO: SceneId = SceneId(2);

/// The drums have items 1 and 2, one after the other, the bass item 3 over
/// both; a third track has none. Scene one has a clip of the drums.
fn song() -> ProjectState {
    let item = |id, track, position, name: &str| Item {
        name: name.into(),
        ..Item::new(ItemId(id), track, "audio", position, if track == BASS { 8.0 } else { 4.0 })
    };
    let project = ProjectState::from(Parts {
        tracks: vec![
            Track::new(DRUMS, "Drums").into(),
            Track::new(BASS, "Bass").into(),
            Track::new(TrackId(3), "Empty").into(),
        ],
        items: vec![item(1, DRUMS, 0.0, "Beat"), item(2, DRUMS, 4.0, "Fill"), item(3, BASS, 0.0, "")],
        ..Parts::default()
    });
    let scene = |id, name: &str| ClipGridAction::AddScene {
        id,
        name: name.into(),
        at: None,
    };
    let clip = ClipGridAction::SetClip {
        clip: Clip::new(DRUMS, ONE, ItemId(1)),
    };
    edited(&project, &[scene(ONE, "Verse"), scene(TWO, ""), clip])
}

fn edited(project: &ProjectState, actions: &[ClipGridAction]) -> ProjectState {
    let each = |project: ProjectState, action: &ClipGridAction| project.apply(&ProjectAction::ClipGrid(action.clone())).unwrap();
    actions.iter().fold(project.clone(), each)
}

fn plays(now: Plays, next: Option<Coming>) -> ClipsNow {
    let track = TrackNow {
        track: DRUMS,
        now,
        through: 0.256,
        next,
    };
    ClipsNow {
        tracks: vec![track],
        recording: None,
    }
}

fn coming(to: Plays, by_itself: bool) -> Option<Coming> {
    Some(Coming { to, beats: 1.0, by_itself })
}

#[test]
fn a_column_is_a_track_with_something_to_launch_and_a_slot_says_what_it_does() {
    let project = song();
    let grid = shown(&project, &ClipsNow::default());
    let names: Vec<&str> = grid.columns.iter().map(|column| column.name.as_str()).collect();
    assert_eq!(names, ["Drums", "Bass"]);
    assert_eq!(grid.rows.iter().map(|row| row.slots.len()).collect::<Vec<_>>(), [2, 2]);
    assert!(!grid.is_out());
    let slot = grid.slot(DRUMS, ONE).unwrap();
    assert_eq!(slot.filled.as_ref().map(|filled| filled.name.as_str()), Some("Beat"));
    assert_eq!(
        (scene_words(0, &grid.rows[0].scene), scene_words(1, &grid.rows[1].scene)),
        ("Verse".into(), "Scene 2".into())
    );

    let clip = Plays::Clip { scene: ONE };
    let doing = |now| shown(&project, &now).slot(DRUMS, ONE).unwrap().doing;
    assert_eq!(doing(plays(clip, None)), Doing::Playing { percent: 25 });
    assert_eq!(doing(plays(Plays::Arrangement, coming(clip, false))), Doing::Queued);
    assert_eq!(
        doing(plays(clip, coming(clip, true))),
        Doing::Playing { percent: 25 },
        "what it does by itself isn't said"
    );
    let recording = ClipsNow {
        recording: Some((DRUMS, ONE)),
        ..ClipsNow::default()
    };
    assert_eq!(doing(recording), Doing::Recording);

    let column = |now| shown(&project, &now).columns[0].clone();
    let is = |column: Column| (column.is_out, column.stops, column.leaves);
    assert_eq!(is(column(plays(clip, None))), (true, true, false));
    assert_eq!(is(column(plays(Plays::Nothing, None))), (true, false, false));
    assert_eq!(is(column(plays(clip, coming(Plays::Arrangement, false)))), (true, true, true));
}

#[test]
fn a_slot_launches_records_or_stops() {
    let armed = ProjectAction::Mixer(mixer::MixerAction::SetRecordArm { id: BASS, armed: true });
    let project = song().apply(&armed).unwrap();
    let grid = shown(&project, &ClipsNow::default());
    let ask = |track, scene| pressed(grid.slot(track, scene).unwrap());
    assert_eq!(
        ask(DRUMS, ONE),
        Ask::Launch(ClipLaunchAction::LaunchClip { track: DRUMS, scene: ONE })
    );
    assert_eq!(ask(DRUMS, TWO), Ask::Launch(ClipLaunchAction::StopTrack { track: DRUMS }));
    assert_eq!(
        ask(BASS, TWO),
        Ask::Launch(ClipLaunchAction::RecordClip { track: BASS, scene: TWO })
    );
}

fn edits(ask: Option<Ask>) -> Vec<ClipGridAction> {
    let Some(Ask::Edit(actions)) = ask else {
        panic!("no edit: {ask:?}")
    };
    actions
}

#[test]
fn a_scene_is_made_of_what_plays_at_the_playhead() {
    let project = song();
    let made = edited(&project, &edits(scene_from(&project, 5.0)));
    let items: Vec<ItemId> = made
        .clip_grid
        .clips()
        .filter(|clip| clip.scene == SceneId(3))
        .map(|clip| clip.item)
        .collect();
    assert_eq!(items, [ItemId(2), ItemId(3)], "each track's own there");
    assert_eq!(scene_from(&project, 20.0), None, "nothing plays there");
    assert_eq!(edited(&project, &edits(Some(add_scene(&project)))).clip_grid.scenes().len(), 3);
}

#[test]
fn a_slot_takes_the_item_picked_on_its_track_and_a_scene_moves_within_the_grid() {
    let project = song();
    let grid = shown(&project, &ClipsNow::default());
    let slot = grid.slot(DRUMS, TWO).unwrap();
    let filled = edited(&project, &edits(fill(&project, slot, &[ItemId(3), ItemId(2)])));
    assert_eq!(filled.clip_grid.clip(DRUMS, TWO).map(|clip| clip.item), Some(ItemId(2)));
    assert_eq!(fill(&project, slot, &[ItemId(3)]), None, "the bass's isn't the drums'");
    assert_eq!((moved(&grid, ONE, false), moved(&grid, TWO, true)), (None, None));
    let down = edited(&project, &edits(moved(&grid, ONE, true)));
    assert_eq!(down.clip_grid.scenes()[1].id, ONE);
}

#[derive(Props, Clone)]
struct HostProps {
    shown: Shown,
    asked: Rc<RefCell<Vec<String>>>,
}

impl PartialEq for HostProps {
    fn eq(&self, other: &Self) -> bool {
        self.shown == other.shown
    }
}

fn host(props: HostProps) -> Element {
    let first = props.shown.clone();
    let shown = use_signal(move || first);
    let (asked, wished) = (props.asked.clone(), props.asked.clone());
    rsx! {
        window_parts::Parts {}
        div { style: "position:absolute; inset:0; font-family:sans-serif;",
            ClipGridView {
                shown,
                onask: move |ask: Ask| asked.borrow_mut().push(format!("{ask:?}")),
                onwish: move |wish: Wish| wished.borrow_mut().push(format!("{wish:?}")),
            }
        }
    }
}

struct Drawn {
    window: Headless,
    asked: Rc<RefCell<Vec<String>>>,
    now: f64,
}

impl Drawn {
    fn new(shown: Shown, size: (u32, u32)) -> Drawn {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let props = HostProps {
            shown,
            asked: asked.clone(),
        };
        let mut drawn = Drawn {
            window: Headless::new(VirtualDom::new_with_props(host, props), size, 0.0),
            asked,
            now: 0.0,
        };
        drawn.settle();
        drawn
    }

    fn settle(&mut self) {
        for _ in 0..5 {
            self.now += 16.0;
            self.window.settle(self.now);
        }
    }

    /// What a press in the middle of `selector` asks for.
    fn press(&mut self, selector: &str) -> String {
        let (x, y, width, height) = self.window.find(selector).unwrap_or_else(|| panic!("no {selector}"));
        let at = (x + width / 2.0, y + height / 2.0);
        self.window.down(at, self.now);
        self.window.up(at, self.now + 1.0);
        self.settle();
        self.asked.borrow_mut().drain(..).collect::<Vec<_>>().join("; ")
    }
}

#[test]
fn it_is_pressed_the_same_on_a_phone_and_a_desktop() {
    let now = plays(Plays::Clip { scene: ONE }, None);
    for size in [(402, 874), (1_280, 480)] {
        let mut drawn = Drawn::new(shown(&song(), &now), size);
        for (selector, asks) in [
            ("[data-slot-go=\"1:1\"]", "LaunchClip"),
            ("[data-scene-go=\"2\"]", "LaunchScene"),
            ("[data-track-out=\"1\"]", "StopTrack"),
            ("[data-clips-stop]", "StopClips"),
            ("[data-clips-back]", "BackToArrangement"),
            ("[data-clips-here]", "SceneFromHere"),
        ] {
            let asked = drawn.press(selector);
            assert!(asked.contains(asks), "{size:?} {selector}: {asked}");
        }
        // A name only chooses; what's chosen is set under the grid.
        assert_eq!(drawn.press("[data-slot=\"1:1\"]"), "");
        assert!(drawn.press("[data-slot-empty]").contains("RemoveClip"));
        assert_eq!(drawn.press("[data-scene=\"1\"]"), "");
        assert!(drawn.press("[data-scene-move=\"Down\"]").contains("MoveScene"));
        assert!(drawn.press("[data-scene-remove]").contains("RemoveScene"));
        let (_, _, _, row) = drawn.window.find("[data-slot=\"1:1\"]").unwrap();
        assert!((28.0..=32.0).contains(&row), "a row stays low: {row}");
    }
}
