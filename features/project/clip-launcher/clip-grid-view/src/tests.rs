//! What the grid shows and asks for, and the grid drawn and pressed with no
//! screen.

use std::cell::RefCell;
use std::rc::Rc;

use clip_grid::{Clip, ClipsNow, Coming, Plays, TrackNow};
use headless_window::Headless;
use item::{Item, ItemId};
use project::{Parts, ProjectAction, ProjectState};
use track::{Track, TrackId};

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

/// The grid with every folder open.
fn shown(project: &ProjectState, now: &ClipsNow) -> Shown {
    laid(project, &Arranged::plain()).playing(now)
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
    assert_eq!(doing(plays(Plays::Arrangement, coming(clip, false))), Doing::Queued { lit: false });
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

    let over = |now| shown(&project, &now).columns[0].over;
    assert_eq!(over(plays(clip, None)), Over::Stop { plays: true });
    assert_eq!(
        over(plays(Plays::Arrangement, coming(clip, false))),
        Over::Stop { plays: false },
        "it only waits"
    );
    assert_eq!(over(plays(Plays::Nothing, None)), Over::Back);
    assert_eq!(over(plays(clip, coming(Plays::Arrangement, false))), Over::Back);
}

/// On and off a beat each until it plays.
#[test]
fn a_waiting_clip_blinks_with_the_beat() {
    let lit = |beats| {
        let next = Coming {
            to: Plays::Clip { scene: ONE },
            beats,
            by_itself: false,
        };
        shown(&song(), &plays(Plays::Arrangement, Some(next)))
            .slot(DRUMS, ONE)
            .unwrap()
            .doing
    };
    let is = [3.5, 2.5, 1.5, 0.5].map(|beats| lit(beats) == Doing::Queued { lit: true });
    assert_eq!(is, [false, true, false, true]);
}

const GUIDE: TrackId = TrackId(9);
const CLICK: TrackId = TrackId(10);
const BAND: TrackId = TrackId(20);
const KICK: TrackId = TrackId(21);
const SNARE: TrackId = TrackId(22);
const VOICE: TrackId = TrackId(30);

/// A guide folder with the click first; a band folder, red, with a kick and
/// a snare (blue) in it; a voice. Each has one item, all in scene one.
fn with_folders() -> ProjectState {
    let under = |id, parent, name: &str| Track {
        parent,
        ..Track::new(id, name)
    };
    let named = |id, name: &str| (TrackId(id), name.to_owned());
    let items = [named(10, "midi"), named(21, ""), named(22, "Fill"), named(30, "AUDIO")];
    let item = |(track, name): &(TrackId, String)| Item {
        name: name.clone(),
        // An item's own colour isn't its column's.
        color: Some(0x0000_ff00),
        ..Item::new(ItemId(track.0), *track, if *track == CLICK { "midi" } else { "audio" }, 0.0, 4.0)
    };
    let project = ProjectState::from(Parts {
        tracks: vec![
            under(GUIDE, None, "Guide").into(),
            under(CLICK, Some(GUIDE), "Woodblock").into(),
            under(BAND, None, "Band").into(),
            under(KICK, Some(BAND), "Kick").into(),
            under(SNARE, Some(BAND), "Snare").into(),
            under(VOICE, None, "Voice").into(),
        ],
        items: items.iter().map(item).collect(),
        ..Parts::default()
    });
    let colour = |id, color| ProjectAction::Mixer(mixer::MixerAction::SetColor { id, color: Some(color) });
    let project = project.apply(&colour(BAND, 0x00ff_0000)).unwrap();
    let project = project.apply(&colour(SNARE, 0x0000_00ff)).unwrap();
    edited(&project, &edits(scene_from(&project, 1.0)))
}

fn columns(shown: &Shown) -> Vec<(&str, usize)> {
    shown
        .columns
        .iter()
        .map(|column| (column.name.as_str(), column.tracks.len()))
        .collect()
}

#[test]
fn columns_stand_as_in_the_arrangement_with_a_shut_folder_as_one_and_guides_last() {
    let project = with_folders();
    let open = laid(&project, &Arranged::plain());
    assert_eq!(
        columns(&open),
        [("Band", 0), ("Kick", 1), ("Snare", 1), ("Voice", 1), ("Guide", 0), ("Woodblock", 1)]
    );
    assert_eq!(
        open.columns.iter().filter(|column| column.is_guide).count(),
        2,
        "the guide and all in it"
    );
    let arranged = Arranged {
        folded: &[BAND],
        hidden: &[VOICE],
        ..Arranged::plain()
    };
    let shut = laid(&project, &arranged);
    assert_eq!(columns(&shut), [("Band", 2), ("Guide", 0), ("Woodblock", 1)]);
    assert_eq!(
        (shut.columns[0].shut, open.columns[0].shut, open.columns[1].shut),
        (Some(true), Some(false), None)
    );

    // The shut folder's slot is all of its clips together.
    let slot = shut.slot(BAND, ONE).unwrap();
    assert_eq!(slot.filled.as_ref().unwrap().name, "Band");
    let launch = |track| ClipLaunchAction::LaunchClip { track, scene: ONE };
    assert_eq!(pressed(slot), Ask::Launch(vec![launch(KICK), launch(SNARE)]));
    assert_eq!(edited(&project, &edits(Some(empty(slot)))).clip_grid.clips().count(), 2);
    let now = ClipsNow {
        tracks: vec![TrackNow {
            track: SNARE,
            now: Plays::Clip { scene: ONE },
            through: 0.5,
            next: None,
        }],
        recording: None,
    };
    let plays = shut.playing(&now);
    assert_eq!(plays.slot(BAND, ONE).unwrap().doing, Doing::Playing { percent: 50 });
    assert_eq!(plays.columns[0].over, Over::Stop { plays: true });
}

#[test]
fn a_clip_has_its_tracks_colour_and_a_name_of_its_own() {
    let project = with_folders();
    let grid = laid(&project, &Arranged::plain());
    let is = |track| {
        let filled = grid.slot(track, ONE).unwrap().filled.clone().unwrap();
        (filled.name.clone(), filled.colour)
    };
    assert_eq!(
        is(KICK),
        ("Kick".into(), 0x00ff_0000),
        "no name: its track's; no colour: its folder's"
    );
    assert_eq!(is(SNARE), ("Fill".into(), 0x0000_00ff));
    assert_eq!(is(VOICE).0, "Voice", "only its kind is no name");
    assert_eq!(is(CLICK).0, "Woodblock");
}

#[test]
fn a_picture_fills_its_box_however_quiet_or_few_its_notes() {
    let loud = picture::wave(&[0.5, 1.0]).unwrap();
    assert_eq!(loud, "M0 8V4.0H32.0V0.0H64.0V16.0H32.0V12.0H0.0Z");
    assert_eq!(picture::wave(&[0.05, 0.1]), Some(loud), "a quiet one the same");
    assert_eq!(picture::wave(&[0.0; 8]), None);
    let bar = |start, pitch| picture::Bar {
        start,
        length: 0.25,
        pitch,
    };
    assert_eq!(
        picture::notes([bar(0.5, 60), bar(1.5, 62)].into_iter())
            .unwrap()
            .matches('M')
            .count(),
        1
    );
    assert_eq!(
        picture::notes([bar(0.0, 60)].into_iter()).unwrap(),
        "M0.0 7.3H16.0V8.7H0.0Z",
        "one in the middle"
    );
    assert_eq!(picture::notes(std::iter::empty()), None);
}

#[test]
fn a_slot_launches_records_or_stops() {
    let armed = ProjectAction::Mixer(mixer::MixerAction::SetRecordArm { id: BASS, armed: true });
    let project = song().apply(&armed).unwrap();
    let grid = shown(&project, &ClipsNow::default());
    let ask = |track, scene| pressed(grid.slot(track, scene).unwrap());
    assert_eq!(
        ask(DRUMS, ONE),
        Ask::Launch(vec![ClipLaunchAction::LaunchClip { track: DRUMS, scene: ONE }])
    );
    assert_eq!(ask(DRUMS, TWO), Ask::Launch(vec![ClipLaunchAction::StopTrack { track: DRUMS }]));
    assert_eq!(
        ask(BASS, TWO),
        Ask::Launch(vec![ClipLaunchAction::RecordClip { track: BASS, scene: TWO }])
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
                icon: move |_: TrackId| rsx! { "i" },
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
        let fits = if size.0 < 600 { 44.0..=48.0 } else { 28.0..=34.0 };
        assert!(fits.contains(&row), "{size:?}: a finger's row on a phone, low on a desktop: {row}");
    }
}

/// Guides only when asked for; a folder opens and shuts from its head; the
/// scenes stay where they are while the tracks go sideways.
#[test]
fn guides_folders_and_the_scenes_column() {
    let arranged = Arranged {
        folded: &[BAND],
        picture: &|_| Some("M0 0H64V16H0Z".into()),
        ..Arranged::plain()
    };
    for size in [(402, 874), (1_280, 480)] {
        let mut drawn = Drawn::new(laid(&with_folders(), &arranged), size);
        assert!(drawn.window.find("[data-column=\"9\"]").is_none(), "put away");
        assert!(drawn.press("[data-column-fold=\"20\"]").contains("Fold(TrackId(20), false)"));
        drawn.press("[data-clips-guides]");
        assert!(drawn.window.find("[data-column=\"9\"]").is_some());
        let (_, _, wide, tall) = drawn.window.find(".clip-picture").expect("a picture");
        assert!(wide > 100.0 && tall > 20.0, "behind the whole clip: {wide} x {tall}");
        let scenes = drawn.window.find("[data-scene=\"1\"]").unwrap();
        let tracks = drawn.window.find("[data-column=\"20\"]").unwrap();
        assert!(scenes.0 + scenes.2 <= tracks.0, "{size:?}: beside each other");
        if size.0 > 600 {
            continue;
        }
        // A finger along the clips.
        let at = |x| (x, tracks.1 + tracks.3 * 1.5);
        drawn.window.finger_down(1, at(360.0), drawn.now);
        for step in 1..=10 {
            drawn.now += 16.0;
            drawn.window.finger_moved(1, at(360.0 - 15.0 * step as f32), drawn.now);
            drawn.window.settle(drawn.now);
        }
        drawn.window.finger_up(1, drawn.now);
        drawn.settle();
        assert_eq!(drawn.window.find("[data-scene=\"1\"]"), Some(scenes), "the scenes stay");
        let moved = drawn.window.find("[data-column=\"9\"]").expect("the last is nearer");
        assert!(moved.0 < 372.0 - 30.0, "the tracks went along: {moved:?}");
    }
}
