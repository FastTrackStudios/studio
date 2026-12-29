//! Items lying over each other on one track: what's drawn on top is what
//! the pointer takes, a muted print never over the clips heard with it, and
//! a comp's playing row draws the passages it takes, not whole takes.

use comping::{Area, CompId, CompingAction, Lane, LaneId};
use item::{Item, ItemId};
use project::{ProjectAction, ProjectState, lanes::Owner};
use timeline::Timeline;
use track::{Track, TrackAction, TrackId};
use view_fixtures::built;
use view_test::Mounted;

const BASS: TrackId = TrackId(1);
/// Two clips one after the other, and the track's print, made last, muted.
const EARLY: ItemId = ItemId(2);
const LATE: ItemId = ItemId(3);
const PRINT: ItemId = ItemId(9);

fn add(item: Item) -> ProjectAction {
    item::ItemAction::AddItem { item }.into()
}

fn on_bass(action: CompingAction) -> ProjectAction {
    project::lanes::LaneAction {
        owner: Owner::Track(BASS),
        action,
    }
    .into()
}

/// The bass: its clips at 2 to 5 s and 5 to 8 s, on `lane`, under a muted
/// print from `print` to 9.5 s that's last in the song.
fn printed(lane: Option<LaneId>, print: f64) -> Vec<ProjectAction> {
    let clip = |id, start| Item {
        lane,
        ..Item::new(id, BASS, "audio", start, 3.0)
    };
    let print = Item {
        muted: true,
        ..Item::new(PRINT, BASS, "audio", print, 9.5 - print)
    };
    let mut song = vec![
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
    ];
    if let Some(lane) = lane {
        song.push(on_bass(CompingAction::AddLane {
            lane: Lane::new(lane, "Take 1"),
            at: None,
        }));
        song.push(on_bass(CompingAction::PlayLane { lane }));
    }
    song.extend([add(clip(EARLY, 2.0)), add(clip(LATE, 5.0)), add(print)]);
    song
}

/// The song's items as drawn, bottom first: which, from when, how long.
fn drawn(song: &[ProjectAction], open: &[TrackId]) -> Vec<(String, f64, f64, bool)> {
    let project = ProjectState::default().apply_all(song).expect("the song");
    let peaks: media::PeakStoreRef = std::sync::Arc::new(media::FakePeakStore::new());
    let lanes = crate::lanes_for(&project, &theme::Look::fts(), &peaks, false, (&[], open));
    lanes
        .items
        .iter()
        .map(|item| (item.id.to_string(), item.start, item.length, item.plays))
        .collect()
}

#[test]
fn a_press_takes_the_clip_heard_not_the_muted_print_over_it() {
    for lane in [None, Some(LaneId(2))] {
        for print in [0.0, 3.0] {
            let mut view = Mounted::new(
                view_shell::View::Arrangement,
                built("printed", &printed(lane, print), Timeline::default()),
            );
            for (at, clip) in [(4.0, EARLY), (7.0, LATE)] {
                view.click(view.at(at, BASS));
                assert_eq!(
                    view.timeline().presence.items,
                    [clip],
                    "on {lane:?}, the print from {print} s, at {at} s"
                );
            }
            // By its start, over the print's own (at 3 s inside the clip).
            view.click(view.at(3.0, BASS));
            assert_eq!(view.timeline().presence.items, [EARLY], "on {lane:?}, the print from {print} s");
            // Where only the print is, the print.
            view.click(view.at(9.0, BASS));
            assert_eq!(view.timeline().presence.items, [PRINT], "on {lane:?}, the print from {print} s");
        }
    }
}

#[test]
fn a_muted_print_is_drawn_under_the_clips_heard_with_it() {
    for print in [0.0, 3.0] {
        let order: Vec<String> = drawn(&printed(None, print), &[]).into_iter().map(|(id, ..)| id).collect();
        let guid = timeline_view_model::item_guid;
        assert_eq!(order, [guid(PRINT), guid(EARLY), guid(LATE)], "the print from {print} s");
    }
}

/// A muted print's name isn't written through that of the clip that's heard
/// over its start; where nothing is, it's there to read.
#[test]
fn a_print_has_no_name_under_a_clip_thats_heard_at_its_start() {
    let clip = add(Item::new(EARLY, BASS, "audio", 30.0, 8.0));
    let track = || TrackAction::AddTrack {
        track: Track::new(BASS, "Bass"),
    };
    // As long as the song in both: its name is where it starts.
    for (from, named) in [(0.0, true), (29.0, false)] {
        let print = Item {
            muted: true,
            ..Item::new(PRINT, BASS, "audio", from, 200.0)
        };
        let song = [track().into(), clip.clone(), add(print)];
        let project = ProjectState::default().apply_all(&song).expect("the song");
        let peaks: media::PeakStoreRef = std::sync::Arc::new(media::FakePeakStore::new());
        let lanes = crate::lanes_for(&project, &theme::Look::fts(), &peaks, false, (&[], &[]));
        let name_of = |id| {
            let guid = timeline_view_model::item_guid(id);
            let item = lanes.items.iter().find(|item| *item.id == *guid).expect("it's drawn");
            let name = item.values.text_of("item.name").unwrap_or_default();
            assert_eq!(name, &*item.name);
            !name.is_empty()
        };
        assert_eq!(name_of(PRINT), named, "from {from} s");
        assert!(name_of(EARLY), "a clip that's heard keeps its name");
    }
}

#[test]
fn a_print_on_no_lane_stays_over_the_open_lanes() {
    let project = ProjectState::default().apply_all(&printed(Some(LaneId(2)), 0.0)).expect("the song");
    let peaks: media::PeakStoreRef = std::sync::Arc::new(media::FakePeakStore::new());
    let lanes = crate::lanes_for(&project, &theme::Look::fts(), &peaks, false, (&[], &[BASS]));
    let lane_top = lanes.rows[0].layers[0].top;
    let print = timeline_view_model::item_guid(PRINT);
    let (top, height) = lanes
        .items
        .iter()
        .find(|item| *item.id == *print)
        .and_then(|item| item.band)
        .expect("the print's band");
    assert!(top + height <= lane_top, "the print to {}, the lanes from {lane_top}", top + height);
}

/// Two takes of twelve seconds, the comp taking the first, the second from
/// 4 to 8 s, and the first again.
fn comped() -> Vec<ProjectAction> {
    let (first, second, comp) = (LaneId(1), LaneId(2), CompId(5));
    let mut song = vec![
        TrackAction::AddTrack {
            track: Track::new(BASS, "Bass"),
        }
        .into(),
    ];
    for (lane, item) in [(first, EARLY), (second, LATE)] {
        song.push(on_bass(CompingAction::AddLane {
            lane: Lane::new(lane, format!("Take {}", lane.0)),
            at: None,
        }));
        song.push(add(Item {
            lane: Some(lane),
            ..Item::new(item, BASS, "audio", 0.0, 12.0)
        }));
    }
    song.push(on_bass(CompingAction::CreateComp {
        id: comp,
        name: "Comp".into(),
    }));
    for (start, end, lane) in [(0.0, 4.0, first), (4.0, 8.0, second), (8.0, 12.0, first)] {
        song.push(on_bass(CompingAction::AddCompArea {
            comp,
            area: Area::new(start, end, lane),
        }));
    }
    song
}

#[test]
fn a_comps_playing_row_draws_its_passages_not_every_take_over_the_others() {
    let guid = timeline_view_model::item_guid;
    let passages = [
        (guid(EARLY), 0.0, 4.0, true),
        (guid(LATE), 4.0, 4.0, true),
        (guid(EARLY), 8.0, 4.0, true),
    ];
    assert_eq!(drawn(&comped(), &[]), passages, "the lanes put away");
    let open = drawn(&comped(), &[BASS]);
    let (playing, takes): (Vec<_>, Vec<_>) = open.into_iter().partition(|(.., plays)| *plays);
    assert_eq!(playing, passages, "the row over the lanes");
    assert_eq!(
        takes,
        [(guid(EARLY), 0.0, 12.0, false), (guid(LATE), 0.0, 12.0, false)],
        "each take whole in its lane"
    );
}

/// A take the comp takes nothing from is faint in its lane, though its lane
/// plays elsewhere in the song: what's heard stands out.
#[test]
fn a_take_the_comp_takes_nothing_from_is_faint_though_its_lane_plays_elsewhere() {
    let later = ItemId(7);
    let mut song = comped();
    song.push(add(Item {
        lane: Some(LaneId(2)),
        ..Item::new(later, BASS, "audio", 14.0, 4.0)
    }));
    let project = ProjectState::default().apply_all(&song).expect("the song");
    let peaks: media::PeakStoreRef = std::sync::Arc::new(media::FakePeakStore::new());
    let lanes = crate::lanes_for(&project, &theme::Look::fts(), &peaks, false, (&[], &[BASS]));
    let faint = |id: ItemId| {
        let guid = timeline_view_model::item_guid(id);
        let mut in_lane = lanes.items.iter().filter(|item| *item.id == *guid && !item.plays);
        in_lane.next().expect("it's in its lane").values.flag_of("item.muted")
    };
    assert!(!faint(EARLY) && !faint(LATE), "both are heard");
    assert!(faint(later), "nothing is taken from it");
}
