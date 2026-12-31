//! A kit comped as one keeps its mics in time: where a take is swiped in,
//! and where it's swapped for another, the far mic is behind the near one by
//! just what it was recorded with.

use super::render::{render_mix, samples, session, write};
use audio_item::AudioItem;
use comping::{Area, CompId, CompingAction, Lane, LaneId};
use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Preset};
use item::{Item, ItemAction, ItemId};
use project::{
    Project as _, ProjectAction,
    lanes::{LaneAction, Owner},
};
use std::path::Path;
use track::{Track, TrackAction, TrackId};

use crate::Engine;

const RATE: usize = 48_000;
const NEAR: TrackId = TrackId(11);
const FAR: TrackId = TrackId(12);
/// How far behind the near mic the far one is, frames: a room's 1.9 m.
const APART: usize = 263;
const COMP: CompId = CompId(1);

/// Noise of its own for each pass, half a second longer than the song.
fn played(pass: u64) -> Vec<f32> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(pass);
    (0..RATE * 4)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1_u64 << 24) as f32 * 0.5 - 0.25
        })
        .collect()
}

fn on(track: TrackId, action: CompingAction) -> ProjectAction {
    LaneAction {
        owner: Owner::Track(track),
        action,
    }
    .into()
}

/// Three passes on both mics, the far one's lanes in another order, playing
/// the first; one edit group.
fn kit(engine: &Engine, dir: &Path) {
    let mut actions: Vec<ProjectAction> = Vec::new();
    for (mic, name, late) in [(NEAR, "Near", 0), (FAR, "Far", APART)] {
        let track = Track::new(mic, name);
        actions.push(TrackAction::AddTrack { track }.into());
        for lane in 1..=3 {
            let lane = Lane::new(LaneId(mic.0 * 10 + lane), lane.to_string());
            actions.push(on(mic, CompingAction::AddLane { lane, at: None }));
        }
        for pass in 1..=3_u64 {
            let path = dir.join(format!("{name}-{pass}.wav"));
            let mut sound = vec![0.0; late];
            sound.extend(played(pass));
            sound.truncate(RATE * 4);
            write(&path, &sound);
            let lane = if late == 0 { pass } else { 4 - pass };
            let mut item = Item {
                lane: Some(LaneId(mic.0 * 10 + lane)),
                ..AudioItem::new(path.display().to_string()).item(ItemId(mic.0 * 10 + pass), mic, 0.0, 4.0)
            };
            recording::PassId(ItemId(NEAR.0 * 10 + pass)).stamp(&mut item);
            actions.push(ItemAction::AddItem { item }.into());
        }
        let first = LaneId(mic.0 * 10 + if late == 0 { 1 } else { 3 });
        actions.push(on(mic, CompingAction::PlayLane { lane: first }));
    }
    let mut group = EditGroup::new(EditGroupId(1), "Kit", Preset::plain());
    group.tracks = vec![GroupTrack::new(NEAR, []), GroupTrack::new(FAR, [])];
    actions.push(EditingAction::AddEditGroup { group }.into());
    engine.project.execute_all(actions).expect("a kit");
}

/// The gesture on the near mic, followed on the far one, as one step.
fn comp(engine: &Engine, actions: &[CompingAction]) {
    let spread = engine.project.state().comped_across_group(NEAR, actions).expect("fits");
    assert!(spread.iter().any(|action| action.owner == Owner::Track(FAR)), "the far mic follows");
    let actions = spread.into_iter().map(ProjectAction::from).collect();
    engine.project.execute_all(actions).expect("a comp");
}

/// Both mics as they render, their left sides.
fn heard(engine: &Engine, dir: &Path, folder: &str) -> [Vec<f32>; 2] {
    let stems = render_mix(
        engine,
        render::RenderRequest {
            source: render::Source::Stems {
                tracks: [NEAR, FAR].into(),
            },
            naming: render::Naming {
                folder: folder.into(),
                pattern: "$track".into(),
            },
            ..render::RenderRequest::default()
        },
    );
    [0, 1].map(|n: usize| {
        let both = samples(&dir.join("Song").join(&stems[n].path));
        both.chunks(2).map(|frame| frame[0]).collect()
    })
}

/// How far behind `near` `far` is in the 40 ms from `at`, frames.
fn behind([near, far]: &[Vec<f32>; 2], at: f64) -> usize {
    let from = (at * RATE as f64) as usize;
    let here = &near[from..from + RATE / 25];
    let alike = |lag: usize| -> f32 { here.iter().zip(&far[from + lag..]).map(|(a, b)| a * b).sum() };
    (0..600).max_by(|a, b| alike(*a).total_cmp(&alike(*b))).expect("some lag")
}

#[test]
fn a_grouped_swipe_and_a_quick_swap_keep_the_mics_as_far_apart_at_both_seams() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    kit(&engine, dir.path());
    let before = heard(&engine, dir.path(), "Before");
    // Just before each seam, across it, and after.
    let around = [0.955, 0.98, 1.005, 1.955, 1.98, 2.005];
    assert_eq!(around.map(|at| behind(&before, at)), [APART; 6]);

    let area = Area {
        fade_in: 0.01,
        fade_out: 0.01,
        ..Area::new(1.0, 2.0, LaneId(112))
    };
    comp(
        &engine,
        &[
            CompingAction::CreateComp {
                id: COMP,
                name: "Comp".into(),
            },
            CompingAction::SetActiveComp { id: Some(COMP) },
            CompingAction::CompWholeLane {
                comp: COMP,
                lane: LaneId(111),
                start: 0.0,
                end: 4.0,
            },
            CompingAction::AddCompArea { comp: COMP, area },
        ],
    );
    let swiped = heard(&engine, dir.path(), "Swiped");
    assert_eq!(around.map(|at| behind(&swiped, at)), [APART; 6]);
    let inside = RATE * 3 / 2;
    assert_ne!(swiped[0][inside..inside + 99], before[0][inside..inside + 99], "another take plays");
    assert_eq!(
        swiped[0][RATE / 2..RATE / 2 + 99],
        before[0][RATE / 2..RATE / 2 + 99],
        "the same before it"
    );

    let index = 1;
    comp(
        &engine,
        &[CompingAction::SetCompAreaLane {
            comp: COMP,
            index,
            lane: LaneId(113),
        }],
    );
    let swapped = heard(&engine, dir.path(), "Swapped");
    assert_eq!(around.map(|at| behind(&swapped, at)), [APART; 6]);
    assert_ne!(swapped[0][inside..inside + 99], swiped[0][inside..inside + 99], "and another");
}
