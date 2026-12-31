//! Lighting in the arrangement, through the engine to the bytes: a clip that
//! goes with another item moves with it, a cue list is stepped by clips, and
//! of a lighting track's takes only what is chosen plays.

use comping::{Area, CompId, CompingAction, Lane as TakeLane, LaneId as TakeLaneId};
use item::{Item, ItemAction, ItemId};
use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem, ListStep, Pin};
use project::{Project as _, ProjectAction, lanes};
use show::{CueId, CueListId};
use track::{Track, TrackAction, TrackId};
use transport::TransportAction;

use super::lighting::{par_one, project_of};
use super::studio_parts;
use crate::{Config, EngineAction, Output};

const RED: [u8; 4] = [255, 255, 0, 0];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const DARK: [u8; 4] = [0, 0, 0, 0];

fn cue(id: u64) -> ClipContent {
    ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(id),
    }
}

/// One lane on the Left pars, with `clips` on it.
fn lane_of(clips: impl IntoIterator<Item = Clip>) -> LightingItem {
    LightingItem {
        lanes: vec![Lane {
            target: Some(palette::Target::Group("Left".into())),
            ..Lane::new(LaneId(1), "Left")
        }],
        clips: clips.into_iter().map(|clip| (clip.id, clip)).collect(),
    }
}

/// The engine playing `lights` from 1 s for 8 s, `more` done first. A beat
/// is half a second.
fn playing(lights: &LightingItem, more: Vec<ProjectAction>) -> crate::Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.project.execute_all(project_of(lights).building_actions()).unwrap();
    engine.project.execute_all(more).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    engine
}

/// [`par_one`]; dark while nothing has lit yet and no universe is sent.
fn par_or_dark(engine: &crate::Engine, seconds: f64) -> [u8; 4] {
    engine.render_into((48_000.0 * seconds) as u64, &mut Vec::new()).unwrap();
    let lights = engine.lights().expect("a project with lighting has lights");
    lights.universe(1).map_or(DARK, |sent| [sent[0], sent[1], sent[2], sent[3]])
}

#[test]
fn a_clip_that_goes_with_a_recording_moves_with_it() {
    // From 4 s to 5 s, on an item from 3.5 s to 5.5 s.
    let source = Item::new(ItemId(2), TrackId(2), "audio", 3.5, 2.0);
    let clip = Clip::new(ClipId(1), LaneId(1), 6.0, 2.0, cue(1));
    let lit = project_of(&lane_of([clip.clone()]));
    let pin = Pin::of(&clip, lit.items.get(ItemId(1)).unwrap(), &source, &lit.tempo).unwrap();
    assert_eq!((pin.at, pin.length), (0.5, 1.0));
    let add = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Vocal"),
        }
        .into(),
        ItemAction::AddItem { item: source }.into(),
    ];
    let engine = playing(&lane_of([Clip { pin: Some(pin), ..clip }]), add);
    assert_eq!(par_or_dark(&engine, 3.8), DARK);
    assert_eq!(par_one(&engine, 0.7), RED, "at 4.5 s, on the recording");
    let moved = ItemAction::MoveItem {
        id: ItemId(2),
        track: TrackId(2),
        position: 5.5,
    };
    engine.project.execute(moved.into()).unwrap();
    assert_eq!(par_or_dark(&engine, 0.2), DARK, "at 4.7 s: it has moved two seconds on");
    assert_eq!(par_one(&engine, 1.8), RED, "at 6.5 s");
    assert_eq!(par_or_dark(&engine, 0.7), DARK, "at 7.2 s: past its second");
}

#[test]
fn a_cue_list_is_stepped_by_clips() {
    let step = |id, start, step| {
        let list = CueListId(1);
        Clip::new(ClipId(id), LaneId(1), start, 0.5, ClipContent::Step { list, step })
    };
    let engine = playing(
        &lane_of([
            step(1, 0.0, ListStep::Go),
            step(2, 2.0, ListStep::Go),
            step(3, 4.0, ListStep::GoTo { cue: CueId(1) }),
            step(4, 6.0, ListStep::Release),
        ]),
        Vec::new(),
    );
    assert_eq!(par_one(&engine, 1.8), RED, "GO: the first cue, on past the clip's own end");
    assert_eq!(par_one(&engine, 1.0), BLUE, "GO: the next");
    assert_eq!(par_one(&engine, 1.0), RED, "back to the first by name");
    assert_eq!(par_one(&engine, 1.0), DARK, "let go");
}

#[test]
fn of_a_lighting_tracks_takes_only_what_is_chosen_plays() {
    let on = |action| {
        ProjectAction::Lanes(lanes::LaneAction {
            owner: lanes::Owner::Track(TrackId(1)),
            action,
        })
    };
    let lane = |id, name| {
        on(CompingAction::AddLane {
            lane: TakeLane::new(TakeLaneId(id), name),
            at: None,
        })
    };
    let take = |id: u64, content| {
        let lights = lane_of([Clip::new(ClipId(1), LaneId(1), 0.0, 16.0, content)]);
        let item = Item {
            lane: Some(TakeLaneId(id)),
            ..lights.item(ItemId(10 + id), TrackId(1), 1.0, 8.0)
        };
        ItemAction::AddItem { item }.into()
    };
    let id = CompId(1);
    let area = |start, end, lane| {
        let area = Area {
            fade_in: 0.0,
            fade_out: 0.0,
            ..Area::new(start, end, TakeLaneId(lane))
        };
        on(CompingAction::AddCompArea { comp: id, area })
    };
    let engine = playing(
        &LightingItem::default(),
        vec![
            lane(1, "1"),
            lane(2, "2"),
            take(1, cue(1)),
            take(2, cue(2)),
            on(CompingAction::PlayLane { lane: TakeLaneId(2) }),
        ],
    );
    assert_eq!(par_one(&engine, 1.5), BLUE, "the second take alone");
    engine
        .project
        .execute_all(vec![
            on(CompingAction::CreateComp { id, name: "Best".into() }),
            area(1.0, 4.0, 1),
            area(4.0, 9.0, 2),
        ])
        .unwrap();
    assert_eq!(par_one(&engine, 1.0), RED, "at 2.5 s: the comp's first area");
    assert_eq!(par_one(&engine, 2.0), BLUE, "at 4.5 s: its second");
}
