extern crate std;

use super::*;
use alloc::vec;

/// Items 11, 12… are on track 1, 21, 22… on track 2.
fn on(item: ItemId) -> Option<TrackId> {
    (item.0 >= 10).then_some(TrackId(item.0 / 10))
}

fn add(id: u64, at: Option<usize>) -> ClipGridAction {
    ClipGridAction::AddScene {
        id: SceneId(id),
        name: alloc::format!("Scene {id}"),
        at,
    }
}

fn clip(track: u64, scene: u64, item: u64) -> Clip {
    Clip::new(TrackId(track), SceneId(scene), ItemId(item))
}

fn made(actions: &[ClipGridAction]) -> ClipGrid {
    actions
        .iter()
        .fold(ClipGrid::default(), |grid, action| grid.apply(action, on).expect("allowed"))
}

fn set(clip: Clip) -> ClipGridAction {
    ClipGridAction::SetClip { clip }
}

fn grid() -> ClipGrid {
    made(&[
        add(1, None),
        add(2, None),
        add(3, None),
        set(clip(1, 1, 11)),
        set(clip(1, 2, 12)),
        set(clip(2, 2, 21)),
    ])
}

fn order(grid: &ClipGrid) -> Vec<u64> {
    grid.scenes().iter().map(|scene| scene.id.0).collect()
}

#[test]
fn scenes_are_added_moved_renamed_and_go_with_their_clips() {
    let grid = grid();
    assert_eq!(order(&grid), [1, 2, 3]);
    let top = grid.apply(&add(4, Some(0)), on).unwrap();
    assert_eq!(order(&top), [4, 1, 2, 3]);
    let moved = top.apply(&ClipGridAction::MoveScene { id: SceneId(4), to: 9 }, on).unwrap();
    assert_eq!(order(&moved), [1, 2, 3, 4]);
    let named = ClipGridAction::RenameScene {
        id: SceneId(1),
        name: "Verse".into(),
    };
    assert_eq!(moved.apply(&named, on).unwrap().scenes()[0].name, "Verse");
    let without = moved.apply(&ClipGridAction::RemoveScene { id: SceneId(2) }, on).unwrap();
    assert_eq!((order(&without), without.clips().count()), (vec![1, 3, 4], 1));
}

#[test]
fn a_slot_is_filled_set_going_on_and_emptied() {
    let follow = Some(Follow {
        after_bars: Some(4),
        to: FollowTo::Next,
    });
    let (track, scene) = (TrackId(1), SceneId(1));
    let grid = grid().apply(&ClipGridAction::SetClipFollow { track, scene, follow }, on).unwrap();
    assert_eq!(grid.clip(track, scene).unwrap().follow, follow);
    let empty = grid.apply(&ClipGridAction::RemoveClip { track, scene }, on).unwrap();
    assert_eq!(empty.clip(track, scene), None);
    let to = ClipGridAction::SetQuantize {
        quantize: Quantize::FourBars,
    };
    assert_eq!(empty.apply(&to, on).unwrap().quantize(), Quantize::FourBars);
}

#[test]
fn what_cant_be_is_refused() {
    let grid = grid();
    let refused = |action: ClipGridAction| grid.apply(&action, on).unwrap_err();
    let (track, scene) = (TrackId(1), SceneId(3));
    assert_eq!(refused(add(1, None)), ClipGridError::SceneExists { id: SceneId(1) });
    assert_eq!(refused(set(clip(1, 9, 11))), ClipGridError::NoSuchScene { id: SceneId(9) });
    assert_eq!(refused(set(clip(1, 1, 21))), ClipGridError::NotOnTrack { item: ItemId(21), track });
    for (start, length) in [(-1.0, None), (f64::NAN, None), (0.0, Some(0.0)), (0.0, Some(f64::INFINITY))] {
        let wrong = Clip {
            start,
            length,
            ..clip(1, 1, 11)
        };
        assert_eq!(refused(set(wrong)), ClipGridError::NotALength);
    }
    let empty = ClipGridError::EmptySlot { track, scene };
    assert_eq!(refused(ClipGridAction::RemoveClip { track, scene }), empty);
    let follow = |bars| {
        Some(Follow {
            after_bars: Some(bars),
            to: FollowTo::Stop,
        })
    };
    assert_eq!(
        refused(ClipGridAction::SetClipFollow {
            track,
            scene,
            follow: follow(1)
        }),
        empty
    );
    for bars in [0, MOST_BARS + 1] {
        let action = ClipGridAction::SetClipFollow {
            track,
            scene: SceneId(1),
            follow: follow(bars),
        };
        assert_eq!(refused(action), ClipGridError::NotABarCount { most: MOST_BARS });
    }
}

#[test]
fn neighbours_end_at_an_empty_slot() {
    let grid = made(&[
        add(1, None),
        add(2, None),
        add(3, None),
        add(4, None),
        set(clip(1, 1, 11)),
        set(clip(1, 2, 12)),
        set(clip(1, 4, 13)),
    ]);
    let ids = |scene| {
        grid.neighbours(TrackId(1), SceneId(scene))
            .iter()
            .map(|id| id.0)
            .collect::<Vec<_>>()
    };
    assert_eq!((ids(2), ids(4), ids(3)), (vec![1, 2], vec![4], vec![]));
}

#[test]
fn a_clip_goes_where_its_item_goes() {
    let moved = |item: ItemId| match item.0 {
        // To track 2, whose slot there is free; 12's isn't.
        11 | 12 => Some(TrackId(2)),
        _ => on(item),
    };
    let grid = grid().following(moved);
    assert_eq!(grid.clip(TrackId(2), SceneId(1)).unwrap().item, ItemId(11));
    assert_eq!(grid.clip(TrackId(2), SceneId(2)).unwrap().item, ItemId(21));
    assert_eq!(grid.clips().count(), 2);
    assert_eq!(grid.following(|_| None).clips().count(), 0);
}

#[test]
fn its_actions_make_one_grid_the_other() {
    let to = made(&[
        add(5, None),
        add(3, None),
        add(1, None),
        ClipGridAction::RenameScene {
            id: SceneId(3),
            name: "Out".into(),
        },
        set(clip(1, 1, 12)),
        set(clip(2, 5, 21)),
        ClipGridAction::SetQuantize { quantize: Quantize::Off },
    ]);
    for (from, to) in [
        (grid(), to.clone()),
        (to.clone(), grid()),
        (ClipGrid::default(), to.clone()),
        (to, ClipGrid::default()),
    ] {
        let made = from
            .actions_to(&to)
            .iter()
            .fold(from, |grid, action| grid.apply(action, on).expect("allowed"));
        assert_eq!(made, to);
    }
    assert_eq!(grid().actions_to(&grid()), []);
}

#[test]
fn it_reads_back_as_it_was_written_and_a_merge_keeps_both() {
    let text = serde_json::to_string(&grid()).unwrap();
    assert_eq!(serde_json::from_str::<ClipGrid>(&text).unwrap(), grid());
    let row = |id| Entry::Scene {
        row: 0,
        scene: Scene {
            id: SceneId(id),
            name: String::new(),
        },
    };
    let merged = ClipGrid::from(vec![row(7), row(2), Entry::Clip(clip(1, 7, 11)), Entry::Clip(clip(1, 8, 12))]);
    assert_eq!((order(&merged), merged.clips().count()), (vec![2, 7], 1));
}

#[test]
fn an_action_is_the_json_it_says() {
    let action: ClipGridAction = serde_json::from_str(r#"{"action":"set_clip","track":1,"scene":2,"item":12}"#).unwrap();
    assert_eq!(action, set(clip(1, 2, 12)));
    let action: ClipLaunchAction = serde_json::from_str(r#"{"action":"back_to_arrangement"}"#).unwrap();
    assert_eq!(action, ClipLaunchAction::BackToArrangement { track: None });
}
