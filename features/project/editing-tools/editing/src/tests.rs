//! The rules with plain values: every action and every refusal; the old
//! wire's JSON (`daw-edit/src/lib.rs` tests at `6985ad98f`), the old
//! settings tests (`editing/src/settings.rs` at `b79cf3475^`) and scope
//! tests (`editing/src/scope.rs` at `b79cf3475^`), expectations unchanged.

use alloc::{
    borrow::ToOwned,
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

use comping::LaneId;
use track::TrackId;

use super::*;
use crate::request::{ChangeList, Decisions, Fix, FixTo, LIST_FORMATS};

fn ev(id: &str, class: &str, at: f64) -> Event {
    Event::new(EventId::new(id), ClassLabel::new(class), at)
}

fn id(s: &str) -> EventId {
    EventId::new(s)
}

const G: EditGroupId = EditGroupId(1);

fn group() -> EditGroup {
    let mut g = EditGroup::new(G, "Kit", Preset::plain());
    g.tracks = vec![
        GroupTrack::new(TrackId(10), [ClassLabel::new("A")]),
        GroupTrack::new(TrackId(11), [ClassLabel::new("B")]),
    ];
    g
}

fn editing() -> Editing {
    Editing::default()
        .apply(&EditingAction::AddEditGroup { group: group() })
        .expect("a group")
}

fn with_events(events: Vec<Event>) -> Editing {
    let mut g = group();
    g.events = events;
    Editing::default()
        .apply(&EditingAction::AddEditGroup { group: g })
        .expect("a group")
}

fn g(e: &Editing) -> &EditGroup {
    e.group(G).expect("the group")
}

fn zone(n: u64, start: f64, end: f64, kind: ZoneKind) -> Zone {
    Zone {
        id: ZoneId(n),
        start,
        end,
        kind,
        origin: ZoneOrigin::Manual,
        note: String::new(),
        grid: None,
    }
}

// ── groups ──────────────────────────────────────────────────────────────

#[test]
fn a_group_is_added_once_with_its_events_in_time_order() {
    let e = with_events(vec![ev("b", "A", 2.0), ev("a", "A", 1.0)]);
    assert_eq!(g(&e).events.iter().map(|e| e.id.0.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(
        e.apply(&EditingAction::AddEditGroup { group: group() }),
        Err(EditingError::GroupExists { id: G })
    );
}

#[test]
fn a_group_with_a_repeated_event_or_zone_is_refused() {
    let mut twice = group();
    twice.events = vec![ev("a", "A", 1.0), ev("a", "A", 2.0)];
    assert_eq!(
        Editing::default().apply(&EditingAction::AddEditGroup { group: twice }),
        Err(EditingError::EventExists { id: id("a") })
    );
    let mut zones = group();
    zones.zones = vec![zone(1, 0.0, 1.0, ZoneKind::Fill), zone(1, 2.0, 3.0, ZoneKind::Fill)];
    assert_eq!(
        Editing::default().apply(&EditingAction::AddEditGroup { group: zones }),
        Err(EditingError::ZoneExists { id: ZoneId(1) })
    );
}

#[test]
fn a_track_is_in_one_group_only() {
    let e = editing();
    let mut other = EditGroup::new(EditGroupId(2), "Bass", Preset::plain());
    other.tracks = vec![GroupTrack::new(TrackId(10), [])];
    assert_eq!(
        e.apply(&EditingAction::AddEditGroup { group: other }),
        Err(EditingError::TrackInAnotherGroup {
            track: TrackId(10),
            group: G
        })
    );
    assert_eq!(e.group_of(TrackId(11)).map(|g| g.id), Some(G));
}

#[test]
fn a_group_is_removed_and_renamed() {
    let e = editing();
    let renamed = e
        .apply(&EditingAction::RenameEditGroup {
            id: G,
            name: "Bass".into(),
        })
        .expect("renamed");
    assert_eq!(g(&renamed).name, "Bass");
    let gone = e.apply(&EditingAction::RemoveEditGroup { id: G }).expect("removed");
    assert!(gone.groups().is_empty());
    assert_eq!(
        gone.apply(&EditingAction::RemoveEditGroup { id: G }),
        Err(EditingError::NoSuchGroup { id: G })
    );
    assert_eq!(
        gone.apply(&EditingAction::RenameEditGroup { id: G, name: "x".into() }),
        Err(EditingError::NoSuchGroup { id: G })
    );
}

#[test]
fn a_groups_tracks_are_set_with_their_parts_and_refused_when_doubled_or_badly_weighed() {
    let e = editing();
    let mut reference = GroupTrack::new(TrackId(12), [ClassLabel::new("A")]);
    reference.reference = true;
    reference.weight = 0.5;
    let set = e
        .apply(&EditingAction::SetGroupTracks {
            id: G,
            tracks: vec![reference.clone()],
        })
        .expect("set");
    assert_eq!(g(&set).tracks, [reference.clone()]);
    assert_eq!(
        e.apply(&EditingAction::SetGroupTracks {
            id: G,
            tracks: vec![reference.clone(), reference.clone()]
        }),
        Err(EditingError::TrackTwice { track: TrackId(12) })
    );
    let heavy = GroupTrack { weight: 1.5, ..reference };
    assert_eq!(
        e.apply(&EditingAction::SetGroupTracks {
            id: G,
            tracks: vec![heavy]
        }),
        Err(EditingError::BadWeight { weight: 1.5 })
    );
}

#[test]
fn a_tracks_lanes_are_recorded_and_only_for_its_own_tracks() {
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    let e = editing()
        .apply(&EditingAction::SetTrackLanes {
            id: G,
            track: TrackId(10),
            lanes: Some(lanes),
        })
        .expect("set");
    assert_eq!(g(&e).tracks[0].lanes, Some(lanes));
    assert_eq!(
        e.apply(&EditingAction::SetTrackLanes {
            id: G,
            track: TrackId(99),
            lanes: None
        }),
        Err(EditingError::NotInGroup { track: TrackId(99) })
    );
}

#[test]
fn a_group_links_a_track_group_and_takes_a_preset() {
    let e = editing().apply(&EditingAction::LinkGroup { id: G, slot: Some(3) }).expect("linked");
    assert_eq!(g(&e).linked, Some(3));
    let preset = Preset {
        name: "bass".into(),
        ..Preset::plain()
    };
    let e = e
        .apply(&EditingAction::SetPreset {
            id: G,
            preset: preset.clone(),
        })
        .expect("preset");
    assert_eq!(g(&e).preset, preset);
}

// ── settings ────────────────────────────────────────────────────────────

#[test]
fn settings_are_patched_and_reset_to_the_presets() {
    let mut preset = Preset::plain();
    preset.settings.grid = Some(16);
    let e = editing().apply(&EditingAction::SetPreset { id: G, preset }).expect("preset");
    let e = e
        .apply(&EditingAction::SetSettings {
            id: G,
            patch: Patch {
                strength: Some(0.5),
                ..Patch::default()
            },
            reset: false,
        })
        .expect("patched");
    assert!((g(&e).settings.strength - 0.5).abs() < 1e-12);
    assert_eq!(g(&e).settings.grid, 8, "a patch changes only what it names");
    let e = e
        .apply(&EditingAction::SetSettings {
            id: G,
            patch: Patch::default(),
            reset: true,
        })
        .expect("reset");
    assert_eq!(g(&e).settings.grid, 16);
    assert!((g(&e).settings.strength - 1.0).abs() < 1e-12);
}

#[test]
fn detector_settings_are_patched() {
    let e = editing()
        .apply(&EditingAction::SetDetectSettings {
            id: G,
            patch: DetectPatch {
                trust: Some(Trust::Key),
                threshold_db: Some(-30.0),
                ..DetectPatch::default()
            },
            classes: vec![],
            reset: false,
        })
        .expect("patched");
    assert_eq!(g(&e).detect.trust, Trust::Key);
    assert_eq!(g(&e).detect.threshold_db, Some(-30.0));
    // 0 or above goes back to fitting.
    let e = e
        .apply(&EditingAction::SetDetectSettings {
            id: G,
            patch: DetectPatch {
                threshold_db: Some(0.0),
                ..DetectPatch::default()
            },
            classes: vec![],
            reset: false,
        })
        .expect("fitted");
    assert_eq!(g(&e).detect.threshold_db, None);
    assert!((g(&e).detect.retrig_ms - 40.0).abs() < 1e-12);
}

#[test]
fn a_hand_set_note_wins_and_zero_takes_it_out() {
    let a = ClassLabel::new("A");
    let mut preset = Preset::plain();
    preset.classes.push(ClassSpec {
        note: Some(36),
        ..ClassSpec::new("A")
    });
    let e = editing().apply(&EditingAction::SetPreset { id: G, preset }).expect("preset");
    assert_eq!(g(&e).note_of(&a), Some(36));
    let set = e
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::from([(a.clone(), 24)]),
            clear: false,
        })
        .expect("set");
    assert_eq!(g(&set).note_of(&a), Some(24));
    let out = set
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::from([(a.clone(), 0)]),
            clear: false,
        })
        .expect("out");
    assert_eq!(g(&out).note_of(&a), Some(36));
    let cleared = set
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::new(),
            clear: true,
        })
        .expect("cleared");
    assert!(g(&cleared).note_map.is_empty());
    assert_eq!(
        e.apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::from([(a, 200)]),
            clear: false
        }),
        Err(EditingError::BadNote { note: 200 })
    );
    let b = ClassLabel::new("B");
    let moved = set
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::from([(b.clone(), 24)]),
            clear: false,
        })
        .expect("moved");
    assert_eq!(g(&moved).note_map, BTreeMap::from([(b, 24)]), "a note is one class's");
}

#[test]
fn a_plan_is_kept_and_a_bad_step_refused() {
    let step = PlanStep {
        place: Where::span(1.0, 2.0),
        settings: Patch {
            grid: Some(12),
            ..Patch::default()
        },
        lock: None,
    };
    let e = editing()
        .apply(&EditingAction::SetPlan {
            id: G,
            steps: vec![step.clone()],
        })
        .expect("kept");
    assert_eq!(g(&e).plan, [step]);
    let empty = PlanStep {
        place: Where::span(2.0, 2.0),
        ..PlanStep::default()
    };
    assert_eq!(
        e.apply(&EditingAction::SetPlan { id: G, steps: vec![empty] }),
        Err(EditingError::EmptySpan { from: 2.0, to: 2.0 })
    );
    let zero = PlanStep {
        settings: Patch {
            grid: Some(0),
            ..Patch::default()
        },
        ..PlanStep::default()
    };
    assert_eq!(
        e.apply(&EditingAction::SetPlan { id: G, steps: vec![zero] }),
        Err(EditingError::BadGrid { grid: 0 })
    );
}

// ── events ──────────────────────────────────────────────────────────────

#[test]
fn an_event_is_added_and_refused_when_it_exists_rides_nothing_or_isnt_a_time() {
    let e = editing()
        .apply(&EditingAction::AddEvent {
            id: G,
            event: ev("a", "A", 1.0),
        })
        .expect("added");
    assert_eq!(g(&e).events.len(), 1);
    assert_eq!(
        e.apply(&EditingAction::AddEvent {
            id: G,
            event: ev("a", "A", 2.0)
        }),
        Err(EditingError::EventExists { id: id("a") })
    );
    let rider = Event {
        ride: Some(Ride {
            leader: id("zz"),
            kind: RideKind::Grace,
        }),
        ..ev("b", "A", 1.0)
    };
    assert_eq!(
        e.apply(&EditingAction::AddEvent { id: G, event: rider }),
        Err(EditingError::NoSuchEvent { id: id("zz") })
    );
    let itself = Event {
        ride: Some(Ride {
            leader: id("c"),
            kind: RideKind::Grace,
        }),
        ..ev("c", "A", 1.0)
    };
    assert_eq!(
        e.apply(&EditingAction::AddEvent { id: G, event: itself }),
        Err(EditingError::RidesItself { id: id("c") })
    );
    assert!(matches!(
        e.apply(&EditingAction::AddEvent {
            id: G,
            event: ev("d", "A", f64::NAN)
        }),
        Err(EditingError::NotATime { .. })
    ));
    let unsure = Event {
        confidence: 2.0,
        ..ev("e", "A", 1.0)
    };
    assert_eq!(
        e.apply(&EditingAction::AddEvent { id: G, event: unsure }),
        Err(EditingError::BadConfidence { confidence: 2.0 })
    );
}

#[test]
fn removing_an_event_frees_what_rode_it() {
    let rider = Event {
        ride: Some(Ride {
            leader: id("a"),
            kind: RideKind::Pair,
        }),
        ..ev("b", "A", 1.01)
    };
    let e = with_events(vec![ev("a", "A", 1.0), rider]);
    let e = e
        .apply(&EditingAction::RemoveEditEvents { id: G, ids: vec![id("a")] })
        .expect("removed");
    assert_eq!(g(&e).events.len(), 1);
    assert_eq!(g(&e).events[0].ride, None);
    assert_eq!(
        e.apply(&EditingAction::RemoveEditEvents { id: G, ids: vec![id("a")] }),
        Err(EditingError::NoSuchEvent { id: id("a") })
    );
}

#[test]
fn a_moved_event_is_hand_placed_and_kept_in_order() {
    let e = with_events(vec![ev("a", "A", 1.0), ev("b", "A", 2.0)]);
    let moved = e
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("a"),
            to: Shift::To { seconds: 3.0 },
        })
        .expect("moved");
    let a = g(&moved).event(&id("a")).expect("a");
    assert_eq!((a.at, a.origin), (3.0, Origin::Manual));
    // One approved is still held once it's nudged.
    let held = e
        .apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("a")],
            mark: EventMark {
                approve: Some(true),
                ..EventMark::default()
            },
        })
        .expect("approved")
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("a"),
            to: Shift::To { seconds: 1.001 },
        })
        .expect("nudged");
    assert_eq!(g(&held).event(&id("a")).expect("a").origin, Origin::Approved);
    assert_eq!(g(&moved).events[0].id, id("b"));
    let by = e
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("b"),
            to: Shift::By { ms: -500.0 },
        })
        .expect("by");
    assert!((g(&by).event(&id("b")).expect("b").at - 1.5).abs() < 1e-12);
    assert_eq!(
        e.apply(&EditingAction::MoveEvent {
            id: G,
            event: id("x"),
            to: Shift::By { ms: 1.0 }
        }),
        Err(EditingError::NoSuchEvent { id: id("x") })
    );
    assert!(matches!(
        e.apply(&EditingAction::MoveEvent {
            id: G,
            event: id("a"),
            to: Shift::By { ms: f64::INFINITY }
        }),
        Err(EditingError::NotATime { .. })
    ));
}

#[test]
fn marking_sets_what_it_names() {
    let e = with_events(vec![ev("a", "A", 1.0), ev("b", "A", 1.02), ev("c", "A", 2.0)]);
    let mark = EventMark {
        approve: Some(true),
        ghost: Some(true),
        note: Some("check".into()),
        ..EventMark::default()
    };
    let e2 = e
        .apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("c")],
            mark,
        })
        .expect("marked");
    let c = g(&e2).event(&id("c")).expect("c");
    assert_eq!(c.origin, Origin::Approved);
    assert!(c.has(Flag::Ghost));
    assert_eq!(c.note, "check");
    // A pair: the quieter rides the louder.
    let pair = EventMark {
        ride: Some(Ride {
            leader: id("a"),
            kind: RideKind::Pair,
        }),
        ..EventMark::default()
    };
    let e3 = e2
        .apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("b")],
            mark: pair,
        })
        .expect("pair");
    let b = g(&e3).event(&id("b")).expect("b");
    assert!(b.has(Flag::Pair) && b.ride.is_some());
    let cleared = e3
        .apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("b")],
            mark: EventMark {
                no_ride: true,
                ..EventMark::default()
            },
        })
        .expect("cleared");
    let b = g(&cleared).event(&id("b")).expect("b");
    assert!(!b.has(Flag::Pair) && b.ride.is_none());
    let back = e2
        .apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("c")],
            mark: EventMark {
                approve: Some(false),
                ghost: Some(false),
                ..EventMark::default()
            },
        })
        .expect("back");
    assert_eq!(g(&back).event(&id("c")).expect("c").origin, Origin::Auto);
    assert!(!g(&back).event(&id("c")).expect("c").has(Flag::Ghost));
}

/// Locked and unlocked, a hit added or moved by hand is still the hand's: the
/// next detection hears neither there and keeps both.
#[test]
fn a_hit_of_a_hands_is_the_hands_again_when_its_unlocked() {
    let added = Event {
        origin: Origin::Manual,
        ..ev("added", "A", 1.0)
    };
    let marked = |e: &Editing, approve| {
        let mark = EventMark {
            approve: Some(approve),
            ..EventMark::default()
        };
        let ids = ["added", "moved", "found"].map(id).to_vec();
        e.apply(&EditingAction::MarkEvents { id: G, ids, mark }).expect("marked")
    };
    let moved = with_events(vec![added, ev("moved", "A", 2.0), ev("found", "A", 3.0)])
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("moved"),
            to: Shift::To { seconds: 2.1 },
        })
        .expect("moved");
    for unlocked in [marked(&moved, false), marked(&marked(&moved, true), false)] {
        let origins = ["added", "moved", "found"].map(|hit| g(&unlocked).event(&id(hit)).expect("there").origin);
        assert_eq!(origins, [Origin::Manual, Origin::Manual, Origin::Auto]);
        let heard = unlocked
            .apply(&EditingAction::ReplaceFound {
                passes: None,
                id: G,
                span: None,
                classes: Vec::new(),
                events: Vec::new(),
            })
            .expect("heard");
        let left: Vec<EventId> = g(&heard).events.iter().map(|event| event.id.clone()).collect();
        assert_eq!(left, [id("added"), id("moved")]);
    }
}

#[test]
fn marking_refuses_a_ride_on_itself_or_on_nothing() {
    let e = with_events(vec![ev("a", "A", 1.0)]);
    let on_itself = EventMark {
        ride: Some(Ride {
            leader: id("a"),
            kind: RideKind::Grace,
        }),
        ..EventMark::default()
    };
    assert_eq!(
        e.apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("a")],
            mark: on_itself
        }),
        Err(EditingError::RidesItself { id: id("a") })
    );
    let on_nothing = EventMark {
        ride: Some(Ride {
            leader: id("x"),
            kind: RideKind::Grace,
        }),
        ..EventMark::default()
    };
    assert_eq!(
        e.apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("a")],
            mark: on_nothing
        }),
        Err(EditingError::NoSuchEvent { id: id("x") })
    );
    assert_eq!(
        e.apply(&EditingAction::MarkEvents {
            id: G,
            ids: vec![id("y")],
            mark: EventMark::default()
        }),
        Err(EditingError::NoSuchEvent { id: id("y") })
    );
}

/// A checked hit moved away keeps its id, which says where it was: what is
/// found there now has one of its own, and what rides it rides that.
#[test]
fn what_is_found_where_a_moved_hit_was_has_an_id_of_its_own() {
    let moved = Event {
        origin: Origin::Approved,
        ..ev("a~t1", "A", 5.0)
    };
    let e = with_events(vec![moved.clone()]);
    let rider = Event {
        ride: Some(Ride {
            leader: id("a~t1"),
            kind: RideKind::Grace,
        }),
        ..ev("r", "A", 1.02)
    };
    let found = EditingAction::ReplaceFound {
        passes: None,
        id: G,
        span: None,
        classes: vec![],
        events: vec![ev("a~t1", "A", 1.0), rider],
    };
    let e = e.apply(&found).expect("found");
    let new = g(&e).event(&id("a+1~t1")).expect("under its own id");
    assert_eq!((new.at, new.id.take()), (1.0, Some("t1")));
    assert_eq!(g(&e).event(&id("a~t1")), Some(&moved));
    let rider = g(&e).event(&id("r")).expect("the rider");
    assert_eq!(rider.ride.as_ref().map(|ride| &ride.leader), Some(&id("a+1~t1")));
}

#[test]
fn renaming_keeps_everything_but_the_id_and_follows_rides() {
    let rider = Event {
        ride: Some(Ride {
            leader: id("a"),
            kind: RideKind::Grace,
        }),
        origin: Origin::Approved,
        ..ev("b", "A", 1.01)
    };
    let e = with_events(vec![ev("a", "A", 1.0), rider]);
    let renames = BTreeMap::from([(id("a"), id("a~t1")), (id("b"), id("b~t1"))]);
    let e2 = e.apply(&EditingAction::RenameEvents { id: G, renames }).expect("renamed");
    let b = g(&e2).event(&id("b~t1")).expect("b");
    assert_eq!(b.origin, Origin::Approved);
    assert_eq!(b.ride.as_ref().map(|r| &r.leader), Some(&id("a~t1")));
    assert_eq!(b.id.take(), Some("t1"));
    assert_eq!(
        e.apply(&EditingAction::RenameEvents {
            id: G,
            renames: BTreeMap::from([(id("a"), id("b"))])
        }),
        Err(EditingError::EventExists { id: id("b") })
    );
    assert_eq!(
        e.apply(&EditingAction::RenameEvents {
            id: G,
            renames: BTreeMap::from([(id("q"), id("r"))])
        }),
        Err(EditingError::NoSuchEvent { id: id("q") })
    );
}

#[test]
fn a_detection_replaces_only_found_events_of_its_classes_inside_its_span() {
    let manual = Event {
        origin: Origin::Manual,
        ..ev("m", "A", 1.5)
    };
    let e = with_events(vec![ev("a1", "A", 1.0), manual, ev("b1", "B", 1.2), ev("a9", "A", 9.0)]);
    let found = vec![ev("n1", "A", 1.1), ev("n2", "A", 1.5004), ev("n3", "A", 5.0)];
    let e2 = e
        .apply(&EditingAction::ReplaceFound {
            passes: None,
            id: G,
            span: Some(Span { from: 0.0, to: 4.0 }),
            classes: vec![ClassLabel::new("A")],
            events: found,
        })
        .expect("replaced");
    let ids: Vec<&str> = g(&e2).events.iter().map(|e| e.id.0.as_str()).collect();
    // a1 replaced by n1; the hand's m kept and n2 (on it) dropped; B kept;
    // n3 outside the span left out; a9 outside kept.
    assert_eq!(ids, ["n1", "b1", "m", "a9"]);
    assert!(matches!(
        e.apply(&EditingAction::ReplaceFound {
            passes: None,
            id: G,
            span: Some(Span { from: 2.0, to: 1.0 }),
            classes: vec![],
            events: vec![]
        }),
        Err(EditingError::EmptySpan { .. })
    ));
    assert_eq!(
        e.apply(&EditingAction::ReplaceFound {
            passes: None,
            id: G,
            span: None,
            classes: vec![],
            events: vec![ev("z", "A", 1.0), ev("z", "A", 2.0)]
        }),
        Err(EditingError::EventExists { id: id("z") })
    );
}

#[test]
fn a_class_is_detected_with_its_own_settings_over_the_groups() {
    let (a, b) = (ClassLabel::new("A"), ClassLabel::new("B"));
    let more = |db: f64| DetectPatch {
        sensitivity_db: Some(db),
        ..DetectPatch::default()
    };
    let set = |e: &Editing, patch: DetectPatch, classes: Vec<ClassLabel>, reset: bool| {
        e.apply(&EditingAction::SetDetectSettings {
            id: G,
            patch,
            classes,
            reset,
        })
        .expect("set")
    };
    let e = set(&set(&editing(), more(-3.0), vec![], false), more(6.0), vec![a.clone()], false);
    let sensitivity = |e: &Editing, class: &ClassLabel| g(e).detect_for(class, &DetectPatch::default()).sensitivity_db;
    assert_eq!((sensitivity(&e, &a), sensitivity(&e, &b)), (6.0, -3.0));
    let back = set(&e, DetectPatch::default(), vec![a.clone()], true);
    assert_eq!(sensitivity(&back, &a), -3.0);
}

#[test]
fn a_stroke_moved_or_taken_out_by_hand_is_not_found_again() {
    let e = with_events(vec![ev("a@1000.0", "A", 1.0), ev("a@2000.0", "A", 2.0)]);
    let e = e
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("a@1000.0"),
            to: Shift::By { ms: 30.0 },
        })
        .and_then(|e| {
            e.apply(&EditingAction::RemoveEditEvents {
                id: G,
                ids: vec![id("a@2000.0")],
            })
        })
        .expect("moved and taken out");
    // The detector hears both where it did, the second 2 ms off.
    let again = EditingAction::ReplaceFound {
        passes: None,
        id: G,
        span: None,
        classes: vec![],
        events: vec![ev("a@1000.0", "A", 1.0), ev("a@2002.0", "A", 2.002), ev("a@3000.0", "A", 3.0)],
    };
    let found = e.apply(&again).expect("found again");
    let ids: Vec<&str> = g(&found).events.iter().map(|e| e.id.0.as_str()).collect();
    assert_eq!(ids, ["a@1000.0", "a@3000.0"]);
    assert!((g(&found).events[0].at - 1.03).abs() < 1e-9, "where the hand put it");
    // Put back by hand, it is found from then on.
    let hand = Event {
        origin: Origin::Manual,
        ..ev("h", "A", 2.0)
    };
    let back = found.apply(&EditingAction::AddEvent { id: G, event: hand }).expect("put back");
    assert!(g(&back).refused.is_empty());
}

#[test]
fn a_stroke_placed_by_hand_is_not_replaced_by_finding_it_again() {
    let e = with_events(vec![ev("a@1000.0", "A", 1.0), ev("a@2000.0", "A", 2.0)]);
    let place = |at| EditingAction::SetPlaced {
        id: G,
        placed: BTreeMap::from([(id("a@1000.0"), at)]),
    };
    let e = e.apply(&place(Some(1.25))).expect("placed");
    let again = EditingAction::ReplaceFound {
        passes: None,
        id: G,
        span: None,
        classes: vec![],
        events: vec![ev("a@1000.0", "A", 1.0), ev("a@2003.0", "A", 2.003)],
    };
    let found = e.apply(&again).expect("found again");
    let ids: Vec<&str> = g(&found).events.iter().map(|e| e.id.0.as_str()).collect();
    assert_eq!(ids, ["a@1000.0", "a@2003.0"], "the other is replaced");
    assert_eq!(g(&found).events[0].placed, Some(1.25));
    // Its place forgotten, it is any found stroke.
    let gone = EditingAction::ReplaceFound {
        passes: None,
        id: G,
        span: None,
        classes: vec![],
        events: vec![],
    };
    let forgot = found.apply(&place(None)).and_then(|e| e.apply(&gone)).expect("forgotten");
    assert!(g(&forgot).events.is_empty());
}

#[test]
fn a_kit_is_set_up_only_under_a_free_id() {
    let kit = |id| EditRequest::SetUpKit { group: id, folder: None };
    assert_eq!(kit(EditGroupId(99)).check(&editing()), Ok(()));
    assert_eq!(kit(G).check(&editing()), Err(EditingError::GroupExists { id: G }.into()));
}

#[test]
fn a_timing_is_read_off_the_distances() {
    let t = Timing::of(&[1.0, -2.0, 12.0, -4.0]);
    assert_eq!((t.events, t.on_line, t.near_line), (4, 2, 3));
    assert_eq!((t.worst_ms, t.average_ms), (12.0, 4.75));
    assert_eq!(Timing::of(&[]), Timing::default());
}

#[test]
fn a_hand_placement_is_remembered_and_forgotten() {
    let e = with_events(vec![ev("a", "A", 1.0)]);
    let placed = e
        .apply(&EditingAction::SetPlaced {
            id: G,
            placed: BTreeMap::from([(id("a"), Some(1.25))]),
        })
        .expect("placed");
    assert_eq!(g(&placed).event(&id("a")).expect("a").placed, Some(1.25));
    let forgot = placed
        .apply(&EditingAction::SetPlaced {
            id: G,
            placed: BTreeMap::from([(id("a"), None)]),
        })
        .expect("forgot");
    assert_eq!(g(&forgot).event(&id("a")).expect("a").placed, None);
    assert_eq!(
        e.apply(&EditingAction::SetPlaced {
            id: G,
            placed: BTreeMap::from([(id("x"), None)])
        }),
        Err(EditingError::NoSuchEvent { id: id("x") })
    );
}

// ── zones ───────────────────────────────────────────────────────────────

#[test]
fn a_zone_is_added_edited_and_removed() {
    let e = editing()
        .apply(&EditingAction::AddZone {
            id: G,
            zone: zone(1, 1.0, 2.0, ZoneKind::Fill),
        })
        .expect("added");
    assert_eq!(
        e.apply(&EditingAction::AddZone {
            id: G,
            zone: zone(1, 3.0, 4.0, ZoneKind::Fill)
        }),
        Err(EditingError::ZoneExists { id: ZoneId(1) })
    );
    assert!(matches!(
        e.apply(&EditingAction::AddZone {
            id: G,
            zone: zone(2, 3.0, 3.0, ZoneKind::Fill)
        }),
        Err(EditingError::EmptySpan { .. })
    ));
    let change = ZoneChange {
        origin: Some(ZoneOrigin::Rejected),
        grid: Some(Some(24)),
        end: Some(2.5),
        ..ZoneChange::default()
    };
    let edited = e
        .apply(&EditingAction::EditZone {
            id: G,
            zone: ZoneId(1),
            change,
        })
        .expect("edited");
    let z = g(&edited).zone(ZoneId(1)).expect("zone");
    assert_eq!((z.origin, z.grid, z.end), (ZoneOrigin::Rejected, Some(24), 2.5));
    assert!(!z.holds());
    let bad = ZoneChange {
        end: Some(0.5),
        ..ZoneChange::default()
    };
    assert!(matches!(
        e.apply(&EditingAction::EditZone {
            id: G,
            zone: ZoneId(1),
            change: bad
        }),
        Err(EditingError::EmptySpan { .. })
    ));
    let zero = ZoneChange {
        grid: Some(Some(0)),
        ..ZoneChange::default()
    };
    assert_eq!(
        e.apply(&EditingAction::EditZone {
            id: G,
            zone: ZoneId(1),
            change: zero
        }),
        Err(EditingError::BadGrid { grid: 0 })
    );
    let gone = e.apply(&EditingAction::RemoveZone { id: G, zone: ZoneId(1) }).expect("removed");
    assert!(g(&gone).zones.is_empty());
    assert_eq!(
        gone.apply(&EditingAction::RemoveZone { id: G, zone: ZoneId(1) }),
        Err(EditingError::NoSuchZone { id: ZoneId(1) })
    );
    assert_eq!(
        gone.apply(&EditingAction::EditZone {
            id: G,
            zone: ZoneId(1),
            change: ZoneChange::default()
        }),
        Err(EditingError::NoSuchZone { id: ZoneId(1) })
    );
}

#[test]
fn finding_replaces_found_zones_and_never_lays_one_over_a_decided_one() {
    let found = Zone {
        origin: ZoneOrigin::Auto,
        ..zone(1, 1.0, 2.0, ZoneKind::Fill)
    };
    let decided = Zone {
        origin: ZoneOrigin::Approved,
        ..zone(2, 5.0, 6.0, ZoneKind::Fill)
    };
    let e = editing()
        .apply(&EditingAction::AddZone { id: G, zone: found })
        .and_then(|e| e.apply(&EditingAction::AddZone { id: G, zone: decided }))
        .expect("zones");
    let new = vec![
        zone(3, 1.5, 2.5, ZoneKind::Fill),
        zone(4, 5.5, 6.5, ZoneKind::Fill),
        zone(5, 8.0, 9.0, ZoneKind::Grid),
    ];
    let e2 = e
        .apply(&EditingAction::ReplaceFoundZones {
            id: G,
            kind: ZoneKind::Fill,
            span: None,
            zones: new,
        })
        .expect("found");
    let ids: Vec<u64> = g(&e2).zones.iter().map(|z| z.id.0).collect();
    assert_eq!(
        ids,
        [3, 2],
        "the old found one replaced, none over the approved one, another kind left out"
    );
    assert_eq!(g(&e2).zone(ZoneId(3)).expect("3").origin, ZoneOrigin::Auto);
}

// ── the requests' document rules ────────────────────────────────────────

fn laned() -> Editing {
    let e = with_events(vec![ev("a", "A", 1.0), ev("b", "B", 1.0), ev("c", "A", 2.0)]);
    let lanes = EditLanes {
        source: LaneId(1),
        edit: LaneId(2),
    };
    e.apply(&EditingAction::SetTrackLanes {
        id: G,
        track: TrackId(10),
        lanes: Some(lanes),
    })
    .and_then(|e| {
        e.apply(&EditingAction::SetTrackLanes {
            id: G,
            track: TrackId(11),
            lanes: Some(lanes),
        })
    })
    .expect("laned")
}

#[test]
fn a_cut_needs_every_track_set_up_and_a_group() {
    let bare = with_events(vec![ev("a", "A", 1.0)]);
    let quantize = EditRequest::QuantizeEvents {
        group: G,
        place: Where::everywhere(),
        settings: Patch::default(),
        lock: None,
        plan: vec![],
    };
    assert_eq!(quantize.check(&bare), Err(RequestError::NoLanes { track: TrackId(10) }));
    assert_eq!(quantize.check(&laned()), Ok(()));
    // Tried only, it is given its lanes.
    let tried = EditQuery::Preview {
        request: alloc::boxed::Box::new(quantize),
        items: false,
        limit: None,
        moves: None,
    };
    assert_eq!(tried.check(&bare), Ok(()));
    let other = EditRequest::SetUpLanes {
        group: EditGroupId(9),
        reset: false,
    };
    assert_eq!(other.check(&bare), Err(EditingError::NoSuchGroup { id: EditGroupId(9) }.into()));
    assert_eq!(EditRequest::SetUpLanes { group: G, reset: true }.check(&bare), Ok(()));
}

#[test]
fn an_apply_names_only_events_there_and_reads_both_list_formats() {
    let e = laned();
    let ok = Decisions {
        targets: BTreeMap::from([(id("a"), 1.01)]),
        rides: BTreeMap::from([(id("b"), id("a"))]),
        ..Decisions::default()
    };
    assert_eq!(
        EditRequest::Apply {
            group: G,
            decisions: ok,
            list: None
        }
        .check(&e),
        Ok(())
    );
    let unknown = Decisions {
        delete: vec![id("x")],
        ..Decisions::default()
    };
    assert_eq!(
        EditRequest::Apply {
            group: G,
            decisions: unknown,
            list: None
        }
        .check(&e),
        Err(EditingError::NoSuchEvent { id: id("x") }.into())
    );
    let itself = Decisions {
        rides: BTreeMap::from([(id("a"), id("a"))]),
        ..Decisions::default()
    };
    assert_eq!(
        EditRequest::Apply {
            group: G,
            decisions: itself,
            list: None
        }
        .check(&e),
        Err(EditingError::RidesItself { id: id("a") }.into())
    );
    for format in LIST_FORMATS {
        let list = ChangeList {
            format: format.to_owned(),
            events: vec![],
        };
        assert_eq!(
            EditRequest::Apply {
                group: G,
                decisions: Decisions::default(),
                list: Some(list)
            }
            .check(&e),
            Ok(())
        );
    }
    let wrong = ChangeList {
        format: "x/9".into(),
        events: vec![],
    };
    assert_eq!(
        EditRequest::Apply {
            group: G,
            decisions: Decisions::default(),
            list: Some(wrong)
        }
        .check(&e),
        Err(RequestError::BadListFormat { format: "x/9".into() })
    );
    let not_a_time = Decisions {
        targets: BTreeMap::from([(id("a"), f64::NAN)]),
        ..Decisions::default()
    };
    assert!(matches!(
        EditRequest::Apply {
            group: G,
            decisions: not_a_time,
            list: None
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::NotATime { .. }))
    ));
}

#[test]
fn a_revert_needs_a_stretch() {
    let e = laned();
    let all = EditRequest::Revert {
        group: G,
        place: Where::everywhere(),
        hold: false,
        keep_manual: false,
    };
    assert_eq!(all.check(&e), Err(RequestError::NeedsAStretch));
    let some = EditRequest::Revert {
        group: G,
        place: Where::span(1.0, 2.0),
        hold: true,
        keep_manual: true,
    };
    assert_eq!(some.check(&e), Ok(()));
    let sections = EditRequest::Revert {
        group: G,
        place: Where {
            spans: vec![],
            sections: vec!["Verse 1".into()],
        },
        hold: false,
        keep_manual: false,
    };
    assert_eq!(sections.check(&e), Ok(()));
}

#[test]
fn place_stretch_and_delete_need_events_that_are_there() {
    let e = laned();
    let place = |ids: Vec<EventId>| EditRequest::Place {
        group: G,
        ids,
        to: Shift::By { ms: 5.0 },
        snap: true,
    };
    assert_eq!(place(vec![id("a")]).check(&e), Ok(()));
    assert_eq!(place(vec![]).check(&e), Err(RequestError::NothingNamed));
    assert_eq!(
        place(vec![id("x")]).check(&e),
        Err(EditingError::NoSuchEvent { id: id("x") }.into())
    );
    assert_eq!(
        EditRequest::Stretch {
            group: G,
            id: id("c"),
            to: Shift::To { seconds: 2.01 }
        }
        .check(&e),
        Ok(())
    );
    assert!(matches!(
        EditRequest::Stretch {
            group: G,
            id: id("c"),
            to: Shift::To { seconds: f64::NAN }
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::NotATime { .. }))
    ));
    assert_eq!(
        EditRequest::Delete { group: G, ids: vec![] }.check(&e),
        Err(RequestError::NothingNamed)
    );
    assert_eq!(
        EditRequest::Delete {
            group: G,
            ids: vec![id("c")]
        }
        .check(&e),
        Ok(())
    );
}

#[test]
fn a_removal_is_a_stretch_of_the_groups_own_tracks() {
    let e = laned();
    assert_eq!(
        EditRequest::RemoveSpan {
            group: G,
            span: Span { from: 1.0, to: 1.1 },
            tracks: vec![TrackId(10)]
        }
        .check(&e),
        Ok(())
    );
    assert_eq!(
        EditRequest::RemoveSpan {
            group: G,
            span: Span { from: 1.0, to: 1.1 },
            tracks: vec![TrackId(99)]
        }
        .check(&e),
        Err(EditingError::NotInGroup { track: TrackId(99) }.into())
    );
    assert!(matches!(
        EditRequest::RemoveSpan {
            group: G,
            span: Span { from: 1.1, to: 1.0 },
            tracks: vec![]
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::EmptySpan { .. }))
    ));
}

#[test]
fn a_leveling_is_in_range() {
    let e = editing();
    let level = |consistency, range_db| EditRequest::Level {
        group: G,
        place: Where::everywhere(),
        classes: vec![],
        consistency,
        range_db,
        whole_song: false,
    };
    assert_eq!(level(Some(75.0), 6.0).check(&e), Ok(()));
    assert_eq!(level(None, 6.0).check(&e), Ok(()));
    assert_eq!(
        level(Some(120.0), 6.0).check(&e),
        Err(RequestError::BadConsistency { percent: 120.0 })
    );
    assert_eq!(level(Some(50.0), 0.0).check(&e), Err(RequestError::BadRange { db: 0.0 }));
}

#[test]
fn notes_need_a_note_for_every_class() {
    let e = editing();
    let notes = |class: &str| EditRequest::EventsToNotes {
        group: G,
        track: TrackId(20),
        classes: vec![ClassLabel::new(class)],
    };
    assert_eq!(
        notes("A").check(&e),
        Err(RequestError::NoNote {
            class: ClassLabel::new("A")
        })
    );
    let mapped = e
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: BTreeMap::from([(ClassLabel::new("A"), 60)]),
            clear: false,
        })
        .expect("mapped");
    assert_eq!(notes("A").check(&mapped), Ok(()));
}

#[test]
fn the_other_requests_check_what_they_name() {
    let e = laned();
    let ok: Vec<EditRequest> = vec![
        EditRequest::Detect {
            group: G,
            span: Some(Span { from: 0.0, to: 9.0 }),
            classes: vec![],
            all_takes: true,
            settings: DetectPatch::default(),
        },
        EditRequest::AddSnappedEvent {
            group: G,
            class: ClassLabel::new("A"),
            at: 1.0,
            now: false,
            snap: true,
            note: String::new(),
        },
        EditRequest::Plan {
            group: G,
            place: Where::everywhere(),
            settings: plan::Settings::default(),
            apply: true,
        },
        EditRequest::Requantize {
            group: G,
            plan: None,
            keep_manual: true,
        },
        EditRequest::FindZones { group: G, span: None },
        EditRequest::GridFromNotes {
            group: G,
            span: Some(Span { from: 0.0, to: 4.0 }),
        },
        EditRequest::KeyFromEvents { group: G, classes: vec![] },
        EditRequest::RenewIds { group: G },
        EditRequest::Bench {
            group: G,
            from: request::BenchFrom::Events,
            list: None,
            repeat: 3,
            keep: false,
        },
        EditRequest::Fix {
            group: G,
            fixes: vec![Fix::Move {
                at: "118.4.25".into(),
                to: FixTo::Address("118.4.5".into()),
                class: None,
            }],
        },
    ];
    for request in ok {
        assert_eq!(request.check(&e), Ok(()), "{request:?}");
    }
    assert_eq!(
        EditRequest::Fix { group: G, fixes: vec![] }.check(&e),
        Err(RequestError::NothingNamed)
    );
    assert_eq!(
        EditRequest::Bench {
            group: G,
            from: request::BenchFrom::Nothing,
            list: None,
            repeat: 0,
            keep: true
        }
        .check(&e),
        Err(RequestError::NoRepeat)
    );
    assert!(matches!(
        EditRequest::Detect {
            group: G,
            span: Some(Span { from: 1.0, to: 1.0 }),
            classes: vec![],
            all_takes: false,
            settings: DetectPatch::default()
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::EmptySpan { .. }))
    ));
    assert!(matches!(
        EditRequest::AddSnappedEvent {
            group: G,
            class: ClassLabel::new("A"),
            at: f64::NAN,
            now: true,
            snap: false,
            note: String::new()
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::NotATime { .. }))
    ));
    let bad_step = PlanStep {
        place: Where::span(3.0, 1.0),
        ..PlanStep::default()
    };
    assert!(matches!(
        EditRequest::QuantizeEvents {
            group: G,
            place: Where::everywhere(),
            settings: Patch::default(),
            lock: None,
            plan: vec![bad_step]
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::EmptySpan { .. }))
    ));
}

#[test]
fn reads_check_their_group_events_and_bands() {
    let e = laned();
    let fundamental = |band| EditQuery::Fundamental {
        group: G,
        class: ClassLabel::new("A"),
        key: TrackId(10),
        sources: vec![TrackId(11)],
        band_hz: band,
    };
    assert_eq!(
        fundamental(None).check(&e),
        Err(RequestError::NoBand {
            class: ClassLabel::new("A")
        })
    );
    assert_eq!(fundamental(Some((35.0, 110.0))).check(&e), Ok(()));
    assert_eq!(
        fundamental(Some((110.0, 35.0))).check(&e),
        Err(RequestError::BadBand { low: 110.0, high: 35.0 })
    );
    let explain = |event: &str| EditQuery::Explain {
        group: G,
        id: Some(id(event)),
        at: None,
        class: None,
        window_ms: None,
        points: None,
    };
    assert_eq!(explain("a").check(&e), Ok(()));
    assert_eq!(explain("x").check(&e), Err(EditingError::NoSuchEvent { id: id("x") }.into()));
    assert_eq!(
        EditQuery::Zones { group: EditGroupId(5) }.check(&e),
        Err(EditingError::NoSuchGroup { id: EditGroupId(5) }.into())
    );
    assert_eq!(EditQuery::Scope { scope: Scope::default() }.check(&Editing::default()), Ok(()));
    assert!(matches!(
        EditQuery::Audit {
            group: G,
            span: Some(Span { from: 2.0, to: 1.0 })
        }
        .check(&e),
        Err(RequestError::Editing(EditingError::EmptySpan { .. }))
    ));
    for read in [
        EditQuery::Events {
            group: G,
            filter: request::EventFilter::default(),
        },
        EditQuery::Bars {
            group: G,
            from_bar: 1,
            to_bar: Some(8),
        },
        EditQuery::Slices {
            group: G,
            span: None,
            track: None,
            flagged: true,
        },
        EditQuery::Review {
            group: G,
            place: Where::everywhere(),
            fills: true,
            limit: Some(40),
        },
        EditQuery::Compare {
            group: G,
            class: ClassLabel::new("A"),
            span: None,
            window_ms: Some(60.0),
            limit: None,
        },
        EditQuery::Groove {
            group: G,
            place: Where::everywhere(),
            triplets: true,
        },
        EditQuery::NotesInStep {
            group: G,
            track: TrackId(1),
            span: None,
        },
        EditQuery::NoteMap { group: G },
        EditQuery::Settings { group: G },
        EditQuery::DetectSettings { group: G },
        EditQuery::ChangeList { group: G },
        EditQuery::WrittenNotes {
            group: G,
            written: crate::Written::Note(36),
            span: None,
            page: 0,
        },
    ] {
        assert_eq!(read.check(&e), Ok(()), "{read:?}");
    }
}

#[test]
fn the_written_part_is_read_through_the_note_map() {
    let e = editing();
    let read = |written| EditQuery::WrittenNotes {
        group: G,
        written,
        span: None,
        page: 0,
    };
    let unmapped = ClassLabel::new("Cowbell");
    assert_eq!(
        read(crate::Written::Class(unmapped.clone())).check(&e),
        Err(RequestError::NotMapped { class: unmapped })
    );
    assert_eq!(read(crate::Written::Note(200)).check(&e), Err(RequestError::NotANote { note: 200 }));
    let mapped = e
        .apply(&EditingAction::SetNoteMap {
            id: G,
            set: [(ClassLabel::new("Kick"), 36)].into(),
            clear: false,
        })
        .unwrap();
    assert_eq!(read(crate::Written::Class(ClassLabel::new("Kick"))).check(&mapped), Ok(()));
    let backwards = EditQuery::WrittenNotes {
        group: G,
        written: crate::Written::Note(36),
        span: Some(Span { from: 4.0, to: 1.0 }),
        page: 0,
    };
    assert!(backwards.check(&mapped).is_err());
    let json = serde_json::to_value(read(crate::Written::Class(ClassLabel::new("Kick")))).unwrap();
    assert_eq!(json["action"], "written_notes");
}

#[test]
fn an_outcome_is_ordinary_actions_and_serialises() {
    let outcome = EditOutcome {
        editing: vec![EditingAction::RemoveEditEvents { id: G, ids: vec![id("a")] }],
        items: vec![item::ItemAction::RemoveItem { id: item::ItemId(4) }],
        notes: vec![GeneratedNote {
            track: TrackId(3),
            at: 1.0,
            length: 0.05,
            pitch: 36,
            velocity: 100,
        }],
        ..EditOutcome::default()
    };
    assert!(!outcome.is_empty() && EditOutcome::default().is_empty());
    let text = serde_json::to_string(&outcome).expect("json");
    assert_eq!(serde_json::from_str::<EditOutcome>(&text).expect("back"), outcome);
}

#[test]
fn every_action_request_and_read_has_a_schema() {
    for schema in [action_schema(), request::request_schema(), request::query_schema()] {
        let text = serde_json::to_string(&schema).expect("json");
        assert!(text.len() > 100);
    }
    let action = EditingAction::MoveEvent {
        id: G,
        event: id("a"),
        to: Shift::By { ms: 2.0 },
    };
    let text = serde_json::to_string(&action).expect("json");
    assert!(text.contains("\"action\":\"move_event\""), "{text}");
    assert_eq!(serde_json::from_str::<EditingAction>(&text).expect("back"), action);
}

#[test]
fn a_group_round_trips_and_old_words_still_read() {
    let mut e = with_events(vec![ev("a", "A", 1.0)]);
    e = e
        .apply(&EditingAction::AddZone {
            id: G,
            zone: zone(1, 1.0, 2.0, ZoneKind::Protect),
        })
        .expect("zone");
    let text = serde_json::to_string(&e).expect("json");
    assert_eq!(serde_json::from_str::<Editing>(&text).expect("back"), e);
    // The old zone kind, flag and trust words.
    assert_eq!(serde_json::from_str::<ZoneKind>("\"Exception\"").expect("old"), ZoneKind::Protect);
    assert_eq!(serde_json::from_str::<Flag>("\"flam\"").expect("old"), Flag::Pair);
    assert_eq!(serde_json::from_str::<Trust>("\"Trigger\"").expect("old"), Trust::Key);
    assert_eq!(serde_json::from_str::<Heard>("\"mic\"").expect("old"), Heard::Signal);
    let listed: request::ListedEvent = serde_json::from_str(r#"{"piece":"Kick","take":"t","recorded":1.0,"to":1.01}"#).expect("old list");
    assert_eq!(listed.class, ClassLabel::new("Kick"));
}

// ── settings: `editing/src/settings.rs` tests at `b79cf3475^` ─────────────

#[test]
fn a_patch_changes_what_it_names_and_nothing_else() {
    let was = Settings::default();
    let now = was.with(&Patch {
        lead_ms: Some(8.0),
        grid_scan: Some(true),
        ..Patch::default()
    });
    assert!((now.lead_ms - 8.0).abs() < f64::EPSILON);
    assert!(now.grid_scan);
    assert_eq!(
        Settings {
            lead_ms: was.lead_ms,
            grid_scan: was.grid_scan,
            ..now
        },
        was
    );
}

/// A call's arguments, its settings written in among them.
#[derive(serde::Deserialize)]
struct Call {
    #[serde(flatten, default)]
    with: Patch,
    from: Option<f64>,
}

/// A call that gives no settings still parses — and one that does gives them.
#[test]
fn a_call_carries_its_settings_or_none() {
    let none: Call = serde_json::from_slice(b"{}").expect("no settings");
    assert_eq!(none.with, Patch::default());
    let some: Call = serde_json::from_slice(br#"{"lead_ms":3.0,"from":1.5}"#).expect("some settings");
    assert_eq!(some.with.lead_ms, Some(3.0));
    assert_eq!(some.from, Some(1.5));
}

/// What is saved reads back the same, and a file missing settings added
/// since reads with their defaults.
#[test]
fn saved_settings_read_back() {
    let tuned = Settings::default().with(&Patch {
        grid_tolerance_ms: Some(25.0),
        fills: Some(Fills::Only),
        ..Patch::default()
    });
    let bytes = serde_json::to_vec(&tuned.as_patch()).expect("serializes");
    let patch: Patch = serde_json::from_slice(&bytes).expect("reads as a patch");
    assert_eq!(Settings::default().with(&patch), tuned);
    let old: Patch = serde_json::from_slice(br#"{"lead_ms":7.0}"#).expect("an older file");
    // A file from when the events were found here too: its detector's
    // settings, gone since, are passed over.
    let older: Patch = serde_json::from_slice(br#"{"detector":"Level","under_db":24.0,"retrig_ms":40.0,"lead_ms":6.0}"#)
        .expect("a file with the old detector's settings");
    assert_eq!(older.lead_ms, Some(6.0));
    assert_eq!(Settings::default().with(&old).xfade_ms.to_bits(), 5.0_f64.to_bits());
}

// ── scope: `editing/src/scope.rs` tests at `b79cf3475^` ───────────────────

const D: TrackId = TrackId(1);
const K: TrackId = TrackId(2);
const KI: TrackId = TrackId(3);
const KO: TrackId = TrackId(4);
const S: TrackId = TrackId(5);
const ST: TrackId = TrackId(6);
const B: TrackId = TrackId(7);
const BDI: TrackId = TrackId(8);

fn tree() -> Vec<scope::Node<'static>> {
    let node = |id, name, parent| scope::Node { id, name, parent };
    vec![
        node(D, "Drums", None),
        node(K, "Kick", Some(D)),
        node(KI, "Kick In", Some(K)),
        node(KO, "Kick Out", Some(K)),
        node(S, "Snare", Some(D)),
        node(ST, "Snare Top", Some(S)),
        node(B, "Bass", None),
        node(BDI, "Bass DI", Some(B)),
    ]
}

#[test]
fn a_folder_stands_for_everything_under_it() {
    let tree = tree();
    assert_eq!(scope::expand(&tree, &[K]), [K, KI, KO]);
    assert_eq!(scope::expand(&tree, &[ST]), [ST]);
    assert_eq!(scope::expand(&tree, &[D]).len(), 6);
    assert!(scope::expand(&tree, &[]).is_empty());
}

/// Old: the tracks picked the drums *profile* by their top folder; here
/// the edit group they're in. One group, the kit's: the same answers.
#[test]
fn the_tracks_pick_the_group() {
    let tree = tree();
    let mut kit = EditGroup::new(G, "Drums", Preset::plain());
    kit.tracks = [KI, KO, ST].into_iter().map(|t| GroupTrack::new(t, [])).collect();
    let groups = [kit];
    let scope = |tracks: &[TrackId]| Scope {
        tracks: tracks.to_vec(),
        spans: Vec::new(),
    };
    assert_eq!(scope::group_of(&tree, &groups, &scope(&[KI, S])), Ok(G));
    assert_eq!(scope::group_of(&tree, &groups, &scope(&[])), Ok(G));
    let refused = scope::group_of(&tree, &groups, &scope(&[KI, BDI])).expect_err("bass has none");
    assert!(refused.to_string().contains("Bass DI"), "{refused}");
}

#[test]
fn tracks_of_two_groups_or_time_among_several_are_refused() {
    let tree = tree();
    let mut kit = EditGroup::new(G, "Drums", Preset::plain());
    kit.tracks = vec![GroupTrack::new(KI, [])];
    let mut bass = EditGroup::new(EditGroupId(2), "Bass", Preset::plain());
    bass.tracks = vec![GroupTrack::new(BDI, [])];
    let groups = [kit, bass];
    let both = Scope {
        tracks: vec![KI, BDI],
        spans: vec![],
    };
    assert_eq!(
        scope::group_of(&tree, &groups, &both),
        Err(ScopeError::TwoGroups {
            first: "Drums".into(),
            second: "Bass".into()
        })
    );
    assert_eq!(
        scope::group_of(&tree, &groups, &Scope::default()),
        Err(ScopeError::WhichGroup { count: 2 })
    );
    assert_eq!(
        scope::group_of(
            &tree,
            &groups,
            &Scope {
                tracks: vec![B],
                spans: vec![]
            }
        ),
        Ok(EditGroupId(2))
    );
}

#[test]
fn stretches_are_merged_in_order() {
    let scope = Scope {
        tracks: Vec::new(),
        spans: vec![
            Span::between(5.0, 4.0),
            Span::between(1.0, 2.0),
            Span::between(1.5, 3.0),
            Span::between(6.0, 6.0),
        ],
    };
    assert_eq!(scope.merged(), [Span::between(1.0, 3.0), Span::between(4.0, 5.0)]);
    assert_eq!(scope.hull(), Some(Span::between(1.0, 5.0)));
    assert_eq!(Scope::default().hull(), None);
}

// ── the wire: `daw-edit/src/lib.rs` tests at `6985ad98f` ─────────────────

#[test]
fn a_request_and_its_answer_cross_as_json() {
    let request = PlaceRequest {
        hits: vec![placement::Hit { at: 1.0, shift: 0.0 }, placement::Hit { at: 2.0, shift: 0.01 }],
        span: (0.0, 3.0),
        cut: placement::Cut::default(),
        bounds: (None, Some(4.0)),
        takes: vec![placement::Take { from: 0.0, to: 3.0 }],
        fill: placement::Fill::default(),
    };
    let text = serde_json::to_string(&request).unwrap();
    assert_eq!(serde_json::from_str::<PlaceRequest>(&text).unwrap(), request);
    let answer = PlaceAnswer {
        pieces: vec![placement::Piece {
            start: 0.0,
            end: 3.0,
            shift: 0.0,
            drawn_to: None,
            drawn_from: None,
            crossfade: Some(0.004),
        }],
        fills: vec![placement::Filled {
            at: 2.01,
            recorded: 2.0,
            gap: 0.01,
            stretched: Some(placement::Stretched {
                from: 1.9,
                over: 0.05,
                rate: 0.8,
            }),
            ..placement::Filled::default()
        }],
    };
    let text = serde_json::to_string(&answer).unwrap();
    assert_eq!(serde_json::from_str::<PlaceAnswer>(&text).unwrap(), answer);
}

#[test]
fn a_02_request_and_answer_still_read() {
    let request: PlaceRequest = serde_json::from_str(r#"{"hits":[{"at":1.0,"shift":0.0}],"span":[0.0,2.0]}"#).unwrap();
    assert!(request.takes.is_empty());
    assert!((request.fill.least_rate - 0.8).abs() < 1e-12);
    let answer: PlaceAnswer = serde_json::from_str(r#"{"pieces":[{"start":0.0,"end":2.0,"shift":0.0,"drawn_to":null}]}"#).unwrap();
    assert!(answer.fills.is_empty());
    assert_eq!(answer.pieces[0].crossfade, None);
}

#[test]
fn a_030_fill_and_its_report_still_read() {
    let request: PlaceRequest = serde_json::from_str(
        r#"{"hits":[],"span":[0.0,1.0],"fill":{"least_rate":0.8,"crossfade":0.004,"most_crossfade":0.01,"keep":0.03}}"#,
    )
    .unwrap();
    assert!((request.fill.least_rate_leftover - 0.5).abs() < 1e-12);
    let answer: PlaceAnswer = serde_json::from_str(
        r#"{"pieces":[],"fills":[{"at":1.0,"recorded":1.0,"gap":0.01,"extended":0.0,"reached_back":0.0,"crossfade":0.0,"left":0.01}]}"#,
    )
    .unwrap();
    assert!(answer.fills[0].replayed_decay.abs() < 1e-12);
    assert!((request.fill.keep_min - 0.010).abs() < 1e-12);
    assert_eq!(answer.fills[0].replay_from_attack, None);
    assert!(!answer.fills[0].forced_rate);
}

#[test]
fn a_plan_request_needs_only_hits_and_bars() {
    let text = r#"{"hits":[{"id":"k1","piece":"Kick","time":1.5}],
        "bars":[{"bar":1,"at":1.5,"beats":4,"unit":4,"beat":0.375}]}"#;
    let request: PlanRequest = serde_json::from_str(text).unwrap();
    assert!(request.settings.lock_runs);
    assert_eq!(request.hits[0].heard, plan::Heard::Unknown);
    let back = serde_json::to_string(&request).unwrap();
    assert_eq!(serde_json::from_str::<PlanRequest>(&back).unwrap(), request);
}

#[test]
fn reasons_cross_as_their_words() {
    use plan::Reason;
    for (reason, word) in [
        (Reason::Midi, "midi"),
        (Reason::DoubleRun, "double-run"),
        (Reason::Rides("s1".into()), "rides s1"),
        (Reason::Grace("s2".into()), "flam-grace s2"),
        (Reason::FillGrid(24), "fill-grid 24"),
        (Reason::FalseDouble, "false-double"),
        (Reason::SeamDouble, "seam-double"),
    ] {
        let text = serde_json::to_string(&reason).unwrap();
        assert_eq!(text, format!("\"{word}\""));
        assert_eq!(serde_json::from_str::<Reason>(&text).unwrap(), reason);
    }
    assert!(serde_json::from_str::<Reason>("\"rides\"").is_err());
}

// ── nothing knows a drum ────────────────────────────────────────────────

/// Two tracks of a plain click, named for nothing, one class: every rule
/// above works the same.
#[test]
fn a_click_on_two_plain_tracks_is_edited_like_any_material() {
    let click = ClassLabel::new("Click");
    let mut group = EditGroup::new(EditGroupId(7), "Clicks", Preset::plain());
    group.tracks = vec![
        GroupTrack::new(TrackId(1), [click.clone()]),
        GroupTrack {
            reference: true,
            ..GroupTrack::new(TrackId(2), [click.clone()])
        },
    ];
    let e = Editing::default().apply(&EditingAction::AddEditGroup { group }).expect("group");
    let found: Vec<Event> = (0..4).map(|n| ev(&format!("c{n}"), "Click", 0.5 * f64::from(n))).collect();
    let e = e
        .apply(&EditingAction::ReplaceFound {
            passes: None,
            id: EditGroupId(7),
            span: None,
            classes: vec![],
            events: found,
        })
        .expect("found");
    let clicks = e.group(EditGroupId(7)).expect("group");
    assert_eq!(clicks.sources(&click).count(), 2);
    assert_eq!(clicks.events.len(), 4);
    let ids: BTreeSet<&str> = clicks.events.iter().map(|e| e.id.0.as_str()).collect();
    assert!(ids.contains("c3"));
    let _ = "no drum words needed".to_owned();
}

#[test]
fn shift_goes_to_or_by() {
    assert!((Shift::To { seconds: 2.0 }.from(1.0) - 2.0).abs() < 1e-12);
    assert!((Shift::By { ms: 250.0 }.from(1.0) - 1.25).abs() < 1e-12);
}

#[test]
fn a_warp_draws_only_past_its_start() {
    let piece = Piece {
        start: 1.0,
        end: 2.0,
        shift: 0.0,
        drawn_to: Some(2.25),
        drawn_from: Some(1.0),
        crossfade: None,
    };
    let warp = render::Warp::of(&piece).expect("drawn");
    assert!((warp.rate - 0.8).abs() < 1e-12);
    assert!((warp.at(0.5) - 0.5).abs() < 1e-12);
    assert!((warp.at(2.0) - 2.25).abs() < 1e-12);
    assert!(render::Warp::of(&Piece { drawn_to: None, ..piece }).is_none());
}

// ── made from parts, and the project's removals ─────────────────────────

#[test]
fn from_groups_keeps_what_the_actions_would_and_sorts() {
    let mut first = group();
    first.events = vec![ev("b", "A", 2.0), ev("a", "A", 1.0), ev("a", "B", 3.0), ev("bad", "A", f64::NAN)];
    first.zones = vec![
        zone(2, 5.0, 6.0, ZoneKind::Fill),
        zone(1, 1.0, 2.0, ZoneKind::Fill),
        zone(1, 3.0, 4.0, ZoneKind::Grid),
    ];
    let mut second = EditGroup::new(EditGroupId(2), "Bass", Preset::plain());
    second.tracks = vec![
        GroupTrack::new(TrackId(10), [ClassLabel::new("A")]), // in the first group
        GroupTrack::new(TrackId(12), [ClassLabel::new("A")]),
        GroupTrack::new(TrackId(12), [ClassLabel::new("B")]), // twice
    ];
    let again = EditGroup::new(G, "Again", Preset::plain());
    let made = Editing::from_groups([first, second, again]);
    assert_eq!(made.groups().len(), 2, "a repeated group id is dropped");
    let events: Vec<&str> = g(&made).events.iter().map(|e| e.id.0.as_str()).collect();
    assert_eq!(events, ["a", "b"], "sorted; a repeated id and a bad time dropped");
    let zones: Vec<u64> = g(&made).zones.iter().map(|z| z.id.0).collect();
    assert_eq!(zones, [1, 2]);
    let tracks: Vec<u64> = made.group(EditGroupId(2)).unwrap().tracks.iter().map(|t| t.track.0).collect();
    assert_eq!(tracks, [12]);
    // What the actions make is kept as it is.
    assert_eq!(Editing::from_groups(editing().groups().to_vec()), editing());
}

#[test]
fn a_removed_track_leaves_its_group_and_a_removed_lane_its_track() {
    let laned = editing()
        .apply(&EditingAction::SetTrackLanes {
            id: G,
            track: TrackId(11),
            lanes: Some(EditLanes {
                source: LaneId(1),
                edit: LaneId(2),
            }),
        })
        .unwrap();
    let without = laned.without_track(TrackId(10));
    let tracks: Vec<u64> = g(&without).tracks.iter().map(|t| t.track.0).collect();
    assert_eq!(tracks, [11]);
    let kept = laned.retain_lanes(|_, lanes| lanes.edit != LaneId(2));
    assert_eq!(g(&kept).tracks[1].lanes, None);
    assert_eq!(laned.retain_lanes(|_, _| true), laned);
}

#[test]
fn a_kit_tracks_kind_is_set_and_named_by_the_template() {
    use crate::{KitKind, kit_kind_of};
    let e = editing();
    let track = e.group(G).unwrap().tracks[0].track;
    let marked = e
        .apply(&EditingAction::SetTrackKind {
            id: G,
            track,
            kind: Some(KitKind::Mic),
        })
        .unwrap();
    assert_eq!(marked.group(G).unwrap().tracks[0].kind, Some(KitKind::Mic));
    assert_eq!(
        e.apply(&EditingAction::SetTrackKind {
            id: G,
            track: TrackId(99),
            kind: None
        }),
        Err(EditingError::NotInGroup { track: TrackId(99) })
    );
    let named = [
        ("Kick", true),
        ("Kick Sum", false),
        ("Kick In", false),
        ("Snare Trig", false),
        ("Kick Sub", false),
        ("Tom 1 Smp", false),
        ("Room Verb", false),
    ]
    .map(|(name, folder)| kit_kind_of(name, folder));
    assert_eq!(
        named,
        [
            KitKind::Piece,
            KitKind::Sum,
            KitKind::Mic,
            KitKind::Trigger,
            KitKind::Sub,
            KitKind::Sample,
            KitKind::Reverb
        ]
    );
    assert_eq!(serde_json::to_value(KitKind::Trigger).unwrap(), "trigger");
}

#[test]
fn a_place_accepted_stays_accepted_until_its_listed_again() {
    let place = |at| crate::Accepted {
        kind: crate::SpotKind::Gap,
        at,
    };
    let accept = |places: Vec<crate::Accepted>, again| EditingAction::AcceptPlaces { id: G, places, again };
    let e = editing().apply(&accept(vec![place(4.0), place(2.0)], false)).expect("kept");
    // The same place again is the one place.
    let e = e.apply(&accept(vec![place(2.001)], false)).expect("kept");
    assert_eq!(e.group(G).unwrap().accepted, [place(2.001), place(4.0)]);
    let e = e.apply(&accept(vec![place(4.0)], true)).expect("listed again");
    assert_eq!(e.group(G).unwrap().accepted, [place(2.001)]);
    assert!(matches!(
        e.apply(&accept(vec![place(f64::NAN)], false)),
        Err(EditingError::NotATime { .. })
    ));
}

/// Another recording is there now: nothing known of the one before is left,
/// a hand's word neither, and its strokes can be found.
#[test]
fn a_stretch_recorded_again_forgets_what_was_marked_there() {
    let mut kept = group();
    kept.events = vec![ev("e1", "A", 1.0), ev("e2", "A", 3.0), ev("e3", "B", 6.0)];
    kept.events[1].origin = Origin::Manual;
    kept.events[2].ride = Some(Ride {
        leader: id("e2"),
        kind: RideKind::Pair,
    });
    let refused = |at| Refused {
        take: Default::default(),
        class: ClassLabel::new("A"),
        at,
    };
    kept.refused = vec![refused(2.5), refused(8.0)];
    let place = |at| Accepted { kind: SpotKind::Gap, at };
    kept.accepted = vec![place(3.0), place(5.0)];
    let song = Editing::default().apply(&EditingAction::AddEditGroup { group: kept }).unwrap();
    let forget = |from, to| EditingAction::ForgetEvents {
        id: G,
        spans: vec![Span { from, to }],
        classes: Vec::new(),
    };
    let of_b = EditingAction::ForgetEvents {
        id: G,
        spans: vec![Span { from: 2.0, to: 7.0 }],
        classes: vec![ClassLabel::new("B")],
    };
    let of_b = song.apply(&of_b).unwrap();
    assert_eq!((g(&of_b).events.len(), g(&of_b).refused.len(), g(&of_b).accepted.len()), (2, 2, 2));
    let after = song.apply(&forget(2.0, 4.0)).unwrap();
    let left: Vec<&str> = g(&after).events.iter().map(|event| event.id.0.as_str()).collect();
    assert_eq!(left, ["e1", "e3"]);
    assert_eq!(g(&after).events[1].ride, None);
    assert_eq!(g(&after).refused, [refused(8.0)]);
    assert_eq!(g(&after).accepted, [place(5.0)]);
    assert!(matches!(song.apply(&forget(4.0, 4.0)), Err(EditingError::EmptySpan { .. })));
}

#[test]
fn what_a_group_keeps_goes_with_the_songs_time() {
    let mut kept = group();
    kept.events = vec![ev("e1", "A", 1.0), ev("e2", "A", 3.0), ev("e3", "B", 6.0)];
    kept.events[1].placed = Some(3.1);
    kept.events[2].placed = Some(6.1);
    kept.events[2].found_at = Some(6.02);
    kept.events[2].ride = Some(Ride {
        leader: id("e2"),
        kind: RideKind::Pair,
    });
    let zone = |id, start, end| Zone {
        id: ZoneId(id),
        start,
        end,
        kind: ZoneKind::Fill,
        origin: ZoneOrigin::Approved,
        note: String::new(),
        grid: None,
    };
    kept.zones = vec![zone(1, 1.5, 3.0), zone(2, 2.5, 3.5), zone(3, 3.0, 7.0)];
    let refused = |at| Refused {
        take: Default::default(),
        class: ClassLabel::new("A"),
        at,
    };
    kept.refused = vec![refused(2.5), refused(8.0)];
    kept.accepted = vec![
        Accepted {
            kind: SpotKind::Gap,
            at: 3.0,
        },
        Accepted {
            kind: SpotKind::Gap,
            at: 5.0,
        },
    ];
    let step = |spans: &[(f64, f64)]| PlanStep {
        place: Where {
            spans: spans.iter().map(|(from, to)| Span { from: *from, to: *to }).collect(),
            sections: Vec::new(),
        },
        ..PlanStep::default()
    };
    kept.plan = vec![step(&[(2.5, 3.5)]), step(&[]), step(&[(0.0, 2.5), (5.0, 6.0)])];
    // 2 s to 4 s goes.
    let to = |at: f64| {
        if at < 2.0 {
            Moment::At(at)
        } else if at < 4.0 {
            Moment::Gone(2.0)
        } else {
            Moment::At(at - 2.0)
        }
    };
    let now = kept.retimed(to, to);
    let events: Vec<_> = now.events.iter().map(|e| (e.id.0.as_str(), e.at, e.placed, e.found_at)).collect();
    assert_eq!(events, [("e1", 1.0, None, None), ("e3", 4.0, Some(6.1 - 2.0), Some(6.02 - 2.0))]);
    assert_eq!(now.events[1].ride, None, "what it rode is gone");
    let zones: Vec<_> = now.zones.iter().map(|z| (z.id.0, z.start, z.end)).collect();
    assert_eq!(zones, [(1, 1.5, 2.0), (3, 2.0, 5.0)]);
    assert_eq!(now.refused, [refused(6.0)]);
    assert_eq!(
        now.accepted,
        [Accepted {
            kind: SpotKind::Gap,
            at: 3.0
        }]
    );
    // The step whose stretch went goes: with none it would be everywhere.
    assert_eq!(now.plan, [step(&[]), step(&[(0.0, 2.0), (3.0, 4.0)])]);
    assert_eq!(kept.retimed(Moment::At, Moment::At), kept);
}

#[test]
fn what_a_hand_did_to_a_found_event_or_zone_outlives_the_next_search() {
    let mut e = with_events(vec![ev("a@1000.0", "A", 1.0)]);
    let group = &mut Arc::make_mut(&mut e.groups)[0];
    group.events[0].velocity = Some(90);
    group.events[0].note = "rim".into();
    group.zones = vec![Zone {
        origin: ZoneOrigin::Auto,
        ..zone(1, 2.0, 3.0, ZoneKind::Fill)
    }];
    let found = e
        .apply(&EditingAction::ReplaceFound {
            passes: None,
            id: G,
            span: None,
            classes: Vec::new(),
            events: vec![ev("a@1001.0", "A", 1.001), ev("a@5000.0", "A", 5.0)],
        })
        .expect("found");
    let of = |id: usize| (g(&found).events[id].velocity, g(&found).events[id].note.as_str());
    assert_eq!((of(0), of(1)), ((Some(90), "rim"), (None, "")));
    let longer = ZoneChange {
        end: Some(3.5),
        ..ZoneChange::default()
    };
    let searched = found
        .apply(&EditingAction::EditZone {
            id: G,
            zone: ZoneId(1),
            change: longer,
        })
        .and_then(|e| {
            e.apply(&EditingAction::ReplaceFoundZones {
                id: G,
                kind: ZoneKind::Fill,
                span: None,
                zones: vec![zone(2, 2.0, 3.0, ZoneKind::Fill)],
            })
        })
        .expect("searched");
    let zones: Vec<(u64, f64)> = g(&searched).zones.iter().map(|z| (z.id.0, z.end)).collect();
    assert_eq!(zones, [(1, 3.5)], "the one a hand drew out");
}

#[test]
fn a_hand_s_own_event_moved_is_found_there_once() {
    let mine = Event {
        origin: Origin::Manual,
        ..ev("a@1000.0", "A", 1.0)
    };
    let e = with_events(vec![mine])
        .apply(&EditingAction::MoveEvent {
            id: G,
            event: id("a@1000.0"),
            to: Shift::By { ms: 40.0 },
        })
        .expect("moved");
    let found = e
        .apply(&EditingAction::ReplaceFound {
            passes: None,
            id: G,
            span: None,
            classes: Vec::new(),
            events: vec![ev("a@1000.0", "A", 1.0)],
        })
        .expect("found again");
    assert_eq!(g(&found).events.iter().map(|e| e.at).collect::<Vec<_>>(), [1.04]);
}

#[test]
fn snapshots_share_detections_until_a_group_changes_and_keep_the_same_wire_format() {
    let before = with_events(vec![ev("kick", "A", 1.)]);
    let snapshot = before.clone();
    assert!(Arc::ptr_eq(&before.groups, &snapshot.groups));
    let old = serde_json::json!({"groups": before.groups()});
    assert_eq!(serde_json::to_value(&snapshot).unwrap(), old);
    assert_eq!(serde_json::from_value::<Editing>(old.clone()).unwrap(), before);
    let renamed = snapshot
        .apply(&EditingAction::RenameEditGroup {
            id: G,
            name: "Drums".into(),
        })
        .unwrap();
    assert_eq!(g(&renamed).name, "Drums");
    assert_eq!(g(&before).name, "Kit");
    assert_eq!(g(&before).events, g(&renamed).events);
    assert_eq!(serde_json::to_value(&before).unwrap(), old);
    assert!(Arc::ptr_eq(&before.groups, &snapshot.groups));
    assert!(!Arc::ptr_eq(&before.groups, &renamed.groups));
}

// ── moving a marker ─────────────────────────────────────────────────────

/// `event`, riding `leader` as one of a pair.
fn paired(event: Event, leader: &str) -> Event {
    let ride = Ride {
        leader: id(leader),
        kind: RideKind::Pair,
    };
    Event {
        ride: Some(ride),
        flags: BTreeSet::from([Flag::Pair]),
        ..event
    }
}

#[test]
fn a_marker_takes_those_that_ride_it_along() {
    let e = with_events(vec![
        paired(ev("grace", "A", 0.95), "main"),
        paired(ev("before", "A", 0.90), "grace"),
        paired(ev("main", "A", 1.0), "far"),
        ev("far", "A", 3.0),
        ev("other", "B", 1.0),
    ]);
    let moved = g(&e).marker_moved(&id("main"), 1.25).expect("nothing in the way");
    let there: Vec<(&str, f64)> = moved.iter().map(|event| (event.id.0.as_str(), event.at)).collect();
    assert_eq!(there.len(), 3, "{there:?}");
    for ((name, at), (want, place)) in there.iter().zip([("main", 1.25), ("grace", 1.20), ("before", 1.15)]) {
        assert!(*name == want && (at - place).abs() < 1e-9, "{there:?}");
    }
    for event in &moved {
        let was = g(&e).event(&event.id).expect("it was there");
        assert_eq!((&event.ride, &event.flags), (&was.ride, &was.flags), "a pair as it was");
        assert_eq!((event.origin, event.found_at), (Origin::Manual, Some(was.at)));
    }
}

#[test]
fn a_marker_is_not_put_on_another_of_its_class() {
    let e = with_events(vec![
        paired(ev("grace", "A", 0.95), "main"),
        ev("main", "A", 1.0),
        ev("next", "A", 1.5),
        ev("other", "B", 2.0),
    ]);
    let moved = |to| g(&e).marker_moved(&id("main"), to);
    let next = Err(EditingError::EventExists { id: id("next") });
    assert_eq!(moved(1.505), next);
    assert_eq!(moved(1.552), next, "what rides it would be on it");
    assert!(moved(2.0).is_ok(), "another class's");
    assert!(moved(0.955).is_ok(), "where what rides it was");
    assert!(matches!(moved(f64::NAN), Err(EditingError::NotATime { .. })));
    assert_eq!(
        g(&e).marker_moved(&id("gone"), 1.0),
        Err(EditingError::NoSuchEvent { id: id("gone") })
    );
}

#[test]
fn of_two_that_ride_each_other_the_one_moved_leads() {
    let e = with_events(vec![paired(ev("a", "A", 1.0), "b"), paired(ev("b", "A", 1.05), "a")]);
    let moved = g(&e).marker_moved(&id("a"), 1.2).expect("nothing in the way");
    assert_eq!(moved.iter().map(|event| event.ride.is_some()).collect::<Vec<_>>(), [false, true]);
}

#[test]
fn a_marker_moved_is_called_so() {
    let request = EditRequest::MoveMarker {
        group: G,
        id: id("a"),
        to: Shift::By { ms: 5.0 },
        snap: false,
    };
    assert_eq!(request.called_on("Drums"), "Move marker, Drums");
}

#[test]
fn hits_in_each_others_way_are_refused_with_where_and_why() {
    let clash = |at: &str| format!("order at {at} s (e4, e5): sent past each other (12.0 ms apart): send both, or delete one");
    let said = |conflicts| RequestError::Conflicts { conflicts }.to_string();
    let one = "the hits at 1.250 s: sent past each other (12.0 ms apart): send both, or delete one";
    assert_eq!(said(vec![clash("1.250")]), one);
    assert_eq!(
        said(vec![clash("1.250"), clash("2.5"), clash("3.5")]),
        format!("{one} (and 2 more)")
    );
    assert_eq!(said(vec!["written another way".into()]), "written another way");
}
