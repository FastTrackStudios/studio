//! An edited kit under the song: two mics, a recording in Verse and one in
//! Chorus, four slices cut from each on the edit lanes, a hit in each.

use comping::{CompingAction, Lane, LaneId};
use editing::{
    ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction, Event, EventId, GroupTrack, Preset, Zone, ZoneId, ZoneKind, ZoneOrigin,
};

use project::lanes::{LaneAction, Owner};

use super::*;

const KIT: EditGroupId = EditGroupId(1);
const KICK: TrackId = TrackId(2);
const SNARE: TrackId = TrackId(3);
const RECORDED: LaneId = LaneId(1);
const EDITED: LaneId = LaneId(2);

/// Where each hit is to play: every two beats of a section.
const PLACED: [f64; 8] = [0.5, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0];
/// How far from there it was played.
const OFF: [f64; 8] = [0.02, -0.01, 0.03, -0.02, 0.02, -0.03, 0.01, 0.02];
/// How long before its hit a slice starts: the first of Chorus starts in
/// Verse.
const LEAD: f64 = 0.03;

/// The id of `mic`'s item `n`: recordings 0 and 1, then the slices.
fn id(mic: TrackId, n: usize) -> ItemId {
    ItemId(mic.0 * 100 + n as u64)
}

/// The song with the kit, each mic's recordings from its `spans`.
fn kit(spans: [[(f64, f64); 2]; 2]) -> ProjectState {
    let mut actions = Vec::new();
    for (mic, spans) in [KICK, SNARE].into_iter().zip(spans) {
        actions.push(ProjectAction::from(track::TrackAction::AddTrack {
            track: Track::new(mic, "Mic"),
        }));
        for lane in [RECORDED, EDITED] {
            let action = CompingAction::AddLane {
                lane: Lane::new(lane, "Lane"),
                at: None,
            };
            let owner = Owner::Track(mic);
            actions.push(LaneAction { owner, action }.into());
        }
        let mut add = |n, lane, position, length, offset| {
            let item = Item {
                lane: Some(lane),
                offset,
                ..Item::new(id(mic, n), mic, "audio", position, length)
            };
            actions.push(ItemAction::AddItem { item }.into());
        };
        for (n, (from, until)) in spans.into_iter().enumerate() {
            add(n, RECORDED, from, until - from, from);
        }
        for (n, (placed, off)) in PLACED.into_iter().zip(OFF).enumerate() {
            add(n + 2, EDITED, placed - LEAD, 1.0, placed + off - LEAD);
        }
    }
    let class = || ClassLabel::new("Hit");
    let mut group = EditGroup::new(KIT, "Kit", Preset::plain());
    let lanes = EditLanes {
        source: RECORDED,
        edit: EDITED,
    };
    group.tracks = [KICK, SNARE]
        .map(|mic| GroupTrack {
            lanes: Some(lanes),
            ..GroupTrack::new(mic, [class()])
        })
        .to_vec();
    group.events = (0..8)
        .map(|n| Event {
            placed: Some(PLACED[n]),
            ..Event::new(EventId::new(format!("e{n}")), class(), PLACED[n] + OFF[n])
        })
        .collect();
    group.zones = vec![Zone {
        id: ZoneId(1),
        start: 0.0,
        end: 7.9,
        kind: ZoneKind::Protect,
        origin: ZoneOrigin::Manual,
        note: String::new(),
        grid: None,
    }];
    actions.push(EditingAction::AddEditGroup { group }.into());
    song().apply_all(&actions).expect("the kit is added")
}

/// Verse's recording and Chorus's, no one crossing.
const APART: [[(f64, f64); 2]; 2] = [[(0.0, 7.9), (8.0, 16.0)]; 2];

/// How much later than in `was` each recording, slice and hit is: Verse's,
/// then Chorus's, all of each the same.
fn later(was: &ProjectState, now: &ProjectState) -> [f64; 2] {
    let by = |item: ItemId| position(now, item) - position(was, item);
    let end = |project: &ProjectState, id: ItemId| project.items.get(id).expect("the item is there").end();
    let events = |project: &ProjectState| {
        let mut events = project.editing.group(KIT).expect("the kit is there").events.clone();
        events.sort_by(|a, b| a.id.cmp(&b.id));
        events
    };
    let (before, after) = (events(was), events(now));
    assert_eq!(after.len(), 8, "every hit is there");
    [0, 1].map(|section| {
        let want = by(id(KICK, section));
        assert_close(by(id(SNARE, section)), want);
        for n in section * 4..section * 4 + 4 {
            for mic in [KICK, SNARE] {
                // By its end: one at the song's start loses what was before it.
                assert_close(end(now, id(mic, n + 2)) - end(was, id(mic, n + 2)), want);
            }
            assert_close(after[n].at - before[n].at, want);
            assert_close(after[n].placed.expect("placed") - before[n].placed.expect("placed"), want);
        }
        want
    })
}

fn zone(project: &ProjectState) -> (f64, f64) {
    let zones = &project.editing.group(KIT).expect("the kit is there").zones;
    assert_eq!(zones.len(), 1);
    (zones[0].start, zones[0].end)
}

#[test]
fn a_moved_section_takes_the_kit_s_recording_slices_and_hits_along() {
    let was = kit(APART);
    let edit = StructureEdit::Move {
        region: VERSE,
        before: Some(BRIDGE),
    };
    let (now, planned) = edited(&was, edit);
    assert_eq!(later(&was, &now), [8.0, -8.0]);
    let (start, end) = zone(&now);
    assert_close(start, 8.0);
    assert_close(end, 15.9);
    assert!(!looked_at(&planned).iter().any(|item| item.0 >= 200));
}

#[test]
fn a_section_put_in_takes_the_slice_played_ahead_of_it_along() {
    let was = kit(APART);
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Break".into(),
        bars: 1,
    };
    let (now, _) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 2.0]);
    let (start, end) = zone(&now);
    assert_close(start, 0.0);
    assert_close(end, 7.9);
}

#[test]
fn a_kit_one_of_whose_mics_crosses_the_line_stays_whole() {
    // The snare's mic was let in a moment before the kick's.
    let was = kit([APART[0], [(0.0, 7.8), (7.9, 16.0)]]);
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Break".into(),
        bars: 1,
    };
    let (now, planned) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 0.0]);
    assert_eq!(now.editing, was.editing);
    let of_kit: Vec<ItemId> = looked_at(&planned).into_iter().filter(|item| item.0 >= 200).collect();
    assert_eq!(of_kit, [id(KICK, 1), id(SNARE, 1)]);
    assert_eq!(why(&planned, id(SNARE, 1)), "crosses the start of Chorus");
    assert_eq!(
        why(&planned, id(KICK, 1)),
        "stays with what it was recorded with, which crosses the start of Chorus"
    );
}

#[test]
fn a_fill_pasted_into_another_section_goes_with_that_section() {
    // Verse's third hit, again in Bridge.
    let was = kit(APART);
    let copies = [KICK, SNARE].map(|mic| {
        let item = Item {
            id: id(mic, 50),
            position: 18.0 - LEAD,
            ..was.items.get(id(mic, 4)).expect("the slice is there").clone()
        };
        ProjectAction::from(ItemAction::AddItem { item })
    });
    let was = was.apply_all(&copies).expect("the copies are added");
    let edit = StructureEdit::Insert {
        before: Some(BRIDGE),
        name: "Break".into(),
        bars: 1,
    };
    let (now, _) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 0.0]);
    for mic in [KICK, SNARE] {
        assert_close(position(&now, id(mic, 50)), 20.0 - LEAD);
    }

    // Locked on one mic, it stays on both.
    let lock = ItemAction::SetItemLock {
        id: id(SNARE, 50),
        locked: true,
    };
    let locked = was.apply(&lock.into()).expect("the copy locks");
    let edit = StructureEdit::Insert {
        before: Some(BRIDGE),
        name: "Break".into(),
        bars: 1,
    };
    let (now, _) = edited(&locked, edit);
    for mic in [KICK, SNARE] {
        assert_close(position(&now, id(mic, 50)), 18.0 - LEAD);
    }
}

#[test]
fn a_hidden_take_across_the_line_holds_nothing_that_plays() {
    let was = kit(APART);
    let take = LaneId(3);
    let lane = LaneAction {
        owner: Owner::Track(KICK),
        action: CompingAction::AddLane {
            lane: Lane::new(take, "Takes"),
            at: None,
        },
    };
    let item = Item {
        lane: Some(take),
        ..Item::new(id(KICK, 60), KICK, "audio", 0.0, 16.0)
    };
    let was = was
        .apply_all(&[lane.into(), ItemAction::AddItem { item }.into()])
        .expect("the take is added");
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Break".into(),
        bars: 1,
    };
    let (now, planned) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 2.0]);
    assert!(looked_at(&planned).contains(&id(KICK, 60)));
}

#[test]
fn a_slice_at_the_song_s_start_loses_its_lead_and_that_much_of_its_fade() {
    let fades = ItemAction::SetFades {
        id: id(KICK, 6),
        fade_in: 0.04,
        fade_out: 0.95,
    };
    let was = kit(APART).apply(&fades.into()).expect("the fades fit");
    let (now, _) = edited(&was, StructureEdit::Remove { region: VERSE });
    let slice = now.items.get(id(KICK, 6)).expect("the slice is there");
    assert_close(slice.position, 0.0);
    assert_close(slice.length, 1.0 - LEAD);
    assert_close(slice.fade_in.seconds, 0.04 - LEAD);
    assert_close(slice.content_time(0.0), 8.0 + OFF[4]);
}

#[test]
fn a_zone_over_what_went_two_ways_is_over_all_of_it() {
    let was = kit(APART);
    let zone_over = |project: &ProjectState, start, end| {
        let group = project.editing.group(KIT).expect("the kit is there").clone();
        let zones = vec![Zone {
            start,
            end,
            ..group.zones[0].clone()
        }];
        let actions = [
            EditingAction::RemoveEditGroup { id: KIT },
            EditingAction::AddEditGroup {
                group: EditGroup { zones, ..group },
            },
        ];
        project.apply_all(&actions.map(ProjectAction::from)).expect("the zone is set")
    };
    let edit = StructureEdit::Move {
        region: VERSE,
        before: Some(BRIDGE),
    };
    let (now, _) = edited(&zone_over(&was, 0.0, 16.0), edit);
    let (start, end) = zone(&now);
    assert_close(start, 0.0);
    assert_close(end, 15.9);
}

#[test]
fn a_locked_slice_keeps_its_recording() {
    let was = kit(APART);
    let lock = ProjectAction::from(ItemAction::SetItemLock {
        id: id(SNARE, 7),
        locked: true,
    });
    let was = was.apply(&lock).expect("the slice locks");
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Break".into(),
        bars: 1,
    };
    let (now, planned) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 0.0]);
    assert_eq!(why(&planned, id(SNARE, 1)), "has a locked slice, so it stays where it was");
}
