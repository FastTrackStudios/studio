//! An edited kit under the song: two mics, a recording in Verse and one in
//! Chorus, four slices cut from each on the edit lanes, a hit in each.

use comping::LaneId;
use editing::{
    ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction, Event, EventId, GroupTrack, Preset, Zone, ZoneId, ZoneKind, ZoneOrigin,
};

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

/// The song with the kit, its recordings from `spans`.
fn kit(spans: [(f64, f64); 2]) -> ProjectState {
    let mut actions = Vec::new();
    for mic in [KICK, SNARE] {
        actions.push(ProjectAction::from(track::TrackAction::AddTrack {
            track: Track::new(mic, "Mic"),
        }));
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
const APART: [(f64, f64); 2] = [(0.0, 7.9), (8.0, 16.0)];

/// How much later than in `was` each recording, slice and hit is: Verse's,
/// then Chorus's, all of each the same.
fn later(was: &ProjectState, now: &ProjectState) -> [f64; 2] {
    let by = |item: ItemId| position(now, item) - position(was, item);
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
                assert_close(by(id(mic, n + 2)), want);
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
fn a_kit_recorded_through_the_section_stays_whole() {
    // One mic's recording runs over into Chorus: the slices cut from it, the
    // other mic and what follows without a break stay with it.
    let was = kit([(0.0, 8.2), (8.2, 16.0)]);
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Break".into(),
        bars: 1,
    };
    let (now, planned) = edited(&was, edit);
    assert_eq!(later(&was, &now), [0.0, 0.0]);
    assert_eq!(now.editing, was.editing);
    let of_kit: Vec<ItemId> = looked_at(&planned).into_iter().filter(|item| item.0 >= 200).collect();
    assert_eq!(of_kit, [id(KICK, 0), id(KICK, 1), id(SNARE, 0), id(SNARE, 1)]);
    assert_eq!(why(&planned, id(KICK, 0)), "crosses the start of Chorus");
    assert_eq!(
        why(&planned, id(KICK, 1)),
        "stays with what it was recorded with, which crosses the start of Chorus"
    );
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
