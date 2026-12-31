//! Each edit planned on one song and applied: where everything is after.
//!
//! The song: 120 in 4/4 for Verse (0–8 s) and Chorus (8–16 s), then 90 in
//! 3/4 from 16 s for Bridge (16–24 s), four bars each, under a Song region
//! (0–24 s, lane 0).

use automation::{Automation, Envelope, EnvelopeId, Target};
use curve::Point;
use item::{Item, ItemId};
use marker::{MarkId, Marker, Marks, Region};
use project::{ProjectAction, ProjectState};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use time::Seconds;
use timebase::Timebase;
use track::{Track, TrackId};

use super::*;

mod kits;

const VERSE: MarkId = MarkId(1);
const CHORUS: MarkId = MarkId(2);
const BRIDGE: MarkId = MarkId(3);
const SONG: MarkId = MarkId(4);
const HIT: MarkId = MarkId(10);
const LAST: MarkId = MarkId(11);
const GUITAR: TrackId = TrackId(1);
const VOLUME: EnvelopeId = EnvelopeId(1);

/// In Verse.
const A: ItemId = ItemId(1);
/// In Chorus.
const B: ItemId = ItemId(2);
/// In Bridge.
const C: ItemId = ItemId(3);
/// From Verse into Chorus: 6–10 s.
const CROSSING: ItemId = ItemId(4);
/// In Chorus, on its beats.
const ON_BEATS: ItemId = ItemId(5);
/// In Bridge, locked.
const LOCKED: ItemId = ItemId(6);

const CLOSE: f64 = 1e-9;

fn section(id: MarkId, start: f64, end: f64, name: &str) -> Region {
    Region {
        lane: Some(SECTIONS_LANE),
        ..Region::new(id, start, end, name)
    }
}

fn song() -> ProjectState {
    let items = [
        Item::new(A, GUITAR, "audio", 0.0, 4.0),
        Item::new(B, GUITAR, "audio", 8.0, 4.0),
        Item::new(C, GUITAR, "audio", 16.0, 4.0),
        Item::new(CROSSING, GUITAR, "audio", 6.0, 4.0),
        Item {
            timebase: Some(Timebase::Beats),
            ..Item::new(ON_BEATS, GUITAR, "audio", 12.0, 2.0)
        },
        Item {
            locked: true,
            ..Item::new(LOCKED, GUITAR, "audio", 21.0, 1.0)
        },
    ];
    let mut project = ProjectState::from_parts([Track::new(GUITAR, "Guitar")], items);
    project.tempo = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint {
            signature: Some(TimeSignature::new(3, 4)),
            ..TempoPoint::new(16.0, 90.0)
        }],
    );
    project.marks = Marks::from_parts(
        [Marker::new(HIT, 9.0, "hit"), Marker::new(LAST, 23.0, "last")],
        [
            section(VERSE, 0.0, 8.0, "Verse"),
            section(CHORUS, 8.0, 16.0, "Chorus"),
            section(BRIDGE, 16.0, 24.0, "Bridge"),
            Region::new(SONG, 0.0, 24.0, "Song"),
        ],
        [],
    );
    let mut volume = Envelope::new(VOLUME, Target::Volume(GUITAR));
    volume.points = [0.0, 8.0, 12.0, 17.0].map(|at| Point::new(at, 1.0)).to_vec();
    project.automation = Automation::from_envelopes([volume]);
    project
}

fn fresh(id: u64) -> impl FnMut() -> u64 {
    move || id
}

/// `edit` planned on `project` and applied in one batch.
fn edited(project: &ProjectState, edit: StructureEdit) -> (ProjectState, Planned) {
    let planned = plan(project, &edit, &mut fresh(100)).expect("the edit is allowed");
    let after = project.apply_all(&planned.actions).expect("the batch applies");
    (after, planned)
}

fn position(project: &ProjectState, id: ItemId) -> f64 {
    project.items.get(id).expect("the item is there").position
}

fn span(project: &ProjectState, id: MarkId) -> (f64, f64) {
    let region = project.marks.region(id).expect("the region is there");
    (region.start, region.end)
}

fn marker_at(project: &ProjectState, id: MarkId) -> Option<f64> {
    project.marks.marker(id).map(|marker| marker.at)
}

fn point_times(project: &ProjectState) -> Vec<f64> {
    project
        .automation
        .get(VOLUME)
        .expect("the envelope is there")
        .points
        .iter()
        .map(|point| point.at)
        .collect()
}

fn tempo_points(project: &ProjectState) -> Vec<(f64, f64, Option<TimeSignature>)> {
    project
        .tempo
        .points()
        .iter()
        .map(|point| (point.at, point.bpm, point.signature))
        .collect()
}

fn looked_at(planned: &Planned) -> Vec<ItemId> {
    planned.needs_a_look.iter().map(|look| look.item).collect()
}

fn why(planned: &Planned, item: ItemId) -> &str {
    &planned
        .needs_a_look
        .iter()
        .find(|look| look.item == item)
        .expect("the item needs a look")
        .why
}

fn assert_close(got: f64, want: f64) {
    assert!((got - want).abs() < CLOSE, "{got} isn't {want}");
}

fn assert_span(project: &ProjectState, id: MarkId, want: (f64, f64)) {
    let (start, end) = span(project, id);
    assert_close(start, want.0);
    assert_close(end, want.1);
}

const THREE_FOUR: Option<TimeSignature> = Some(TimeSignature::new(3, 4));
const FOUR_FOUR: Option<TimeSignature> = Some(TimeSignature::COMMON);

// ── insert ──────────────────────────────────────────────────────────────

#[test]
fn an_inserted_section_moves_everything_after_it_by_its_length() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, planned) = edited(&song, edit);
    // Two bars of 4/4 at 120: 4 s.
    assert_eq!(planned.region, Some(MarkId(100)));
    assert_span(&after, MarkId(100), (8.0, 12.0));
    let pre = after.marks.region(MarkId(100)).unwrap();
    assert_eq!((pre.name.as_str(), pre.lane), ("Pre", Some(SECTIONS_LANE)));
    assert_span(&after, VERSE, (0.0, 8.0));
    assert_span(&after, CHORUS, (12.0, 20.0));
    assert_span(&after, BRIDGE, (20.0, 28.0));
    assert_span(&after, SONG, (0.0, 28.0));
    assert_close(position(&after, A), 0.0);
    assert_close(position(&after, B), 12.0);
    assert_close(position(&after, C), 20.0);
    assert_close(position(&after, ON_BEATS), 16.0);
    assert_eq!(marker_at(&after, HIT), Some(13.0));
    assert_eq!(marker_at(&after, LAST), Some(27.0));
    assert_eq!(point_times(&after), [0.0, 12.0, 16.0, 21.0]);
    assert_eq!(tempo_points(&after), [(20.0, 90.0, THREE_FOUR)]);
}

#[test]
fn an_item_crossing_the_insert_point_is_listed_and_left_whole() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, planned) = edited(&song, edit);
    assert_eq!(after.items.get(CROSSING), song.items.get(CROSSING));
    assert_eq!(why(&planned, CROSSING), "crosses the start of Chorus");
}

#[test]
fn a_locked_item_that_would_move_is_listed_and_stays() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, planned) = edited(&song, edit);
    assert_close(position(&after, LOCKED), 21.0);
    assert_eq!(looked_at(&planned), [CROSSING, LOCKED]);
}

#[test]
fn an_item_on_beats_moves_with_the_song_and_keeps_its_timebase() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, _) = edited(&song, edit);
    let moved = after.items.get(ON_BEATS).unwrap();
    assert_eq!(moved.timebase, Some(Timebase::Beats));
    assert_close(moved.position, 16.0);
    assert_close(moved.length, 2.0);
}

#[test]
fn an_envelope_counted_in_beats_moves_by_the_beats_inserted() {
    let mut song = song();
    let mut pan = Envelope::new(EnvelopeId(2), Target::Pan(GUITAR));
    // 8 s and 18 s: 16 quarters, then 32 and 2 s at 90.
    pan.points = [16.0, 35.0].map(|at| Point::new(at, 0.0)).to_vec();
    pan.time = automation::EnvelopeTime::Beats;
    song.automation = Automation::from_envelopes([pan]);
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, _) = edited(&song, edit);
    let points: Vec<f64> = after
        .automation
        .get(EnvelopeId(2))
        .unwrap()
        .points
        .iter()
        .map(|point| point.at)
        .collect();
    // 12 s and 22 s on the new map.
    assert_eq!(points.len(), 2);
    assert_close(points[0], 24.0);
    assert_close(points[1], 43.0);
}

#[test]
fn an_inserted_section_takes_the_tempo_and_meter_where_it_goes() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: Some(BRIDGE),
        name: "Tag".into(),
        bars: 1,
    };
    let (after, _) = edited(&song, edit);
    // One bar of 3/4 at 90: 2 s.
    assert_span(&after, MarkId(100), (16.0, 18.0));
    assert_span(&after, BRIDGE, (18.0, 26.0));
    assert_eq!(after.tempo.tempo_at(Seconds(17.0)), 90.0);
    assert_eq!(after.tempo.signature_at(Seconds(17.0)), TimeSignature::new(3, 4));
    assert_eq!(after.tempo.tempo_at(Seconds(15.0)), 120.0);
    assert_close(position(&after, C), 18.0);
}

#[test]
fn a_section_inserted_at_the_end_follows_the_last() {
    let song = song();
    let edit = StructureEdit::Insert {
        before: None,
        name: "Outro".into(),
        bars: 2,
    };
    let (after, _) = edited(&song, edit);
    // Two bars of 3/4 at 90: 4 s.
    assert_span(&after, MarkId(100), (24.0, 28.0));
    assert_span(&after, BRIDGE, (16.0, 24.0));
    assert_span(&after, SONG, (0.0, 24.0));
}

/// The song, its volume down by half at the chorus, ridden up inside it and
/// left there for the bridge, which has no point of its own.
fn ridden() -> ProjectState {
    let mut song = song();
    let mut volume = Envelope::new(VOLUME, Target::Volume(GUITAR));
    volume.points = [(0.0, 1.0), (8.0, 1.0), (8.0, 0.5), (10.0, 0.5), (14.0, 0.8)]
        .map(|(at, value)| Point::new(at, value))
        .to_vec();
    song.automation = Automation::from_envelopes([volume]);
    song
}

/// The volume at `at`, as it's played.
fn level(project: &ProjectState, at: f64) -> f64 {
    let points = project.automation.get(VOLUME).unwrap().points_in_seconds(&project.tempo);
    curve::value_at(&points, at).unwrap()
}

/// Every level of `before` from `from` to `to`, now from `at` on.
fn assert_levels(before: &ProjectState, (from, to): (f64, f64), after: &ProjectState, at: f64) {
    for step in 1..80 {
        let into = (to - from) * f64::from(step) / 80.0;
        let (was, is) = (level(before, from + into), level(after, at + into));
        assert!((was - is).abs() < 1e-6, "{} was at {was}, and is at {is}", from + into);
    }
}

#[test]
fn what_a_section_set_holds_in_what_follows_when_its_removed_or_moved() {
    let song = ridden();
    let (removed, _) = edited(&song, StructureEdit::Remove { region: CHORUS });
    assert_levels(&song, (0.0, 8.0), &removed, 0.0);
    assert_levels(&song, (16.0, 24.0), &removed, 8.0);

    let bridge_first = StructureEdit::Move {
        region: BRIDGE,
        before: Some(CHORUS),
    };
    let (moved, _) = edited(&song, bridge_first);
    assert_levels(&song, (0.0, 8.0), &moved, 0.0);
    assert_levels(&song, (16.0, 24.0), &moved, 8.0);
    assert_levels(&song, (8.0, 16.0), &moved, 16.0);

    let verse_last = StructureEdit::Move {
        region: VERSE,
        before: None,
    };
    let (last, _) = edited(&song, verse_last);
    assert_levels(&song, (8.0, 24.0), &last, 0.0);
    assert_levels(&song, (0.0, 8.0), &last, 16.0);
}

#[test]
fn a_ramp_cut_by_new_bars_goes_on_where_it_was() {
    let mut song = ridden();
    let mut volume = Envelope::new(VOLUME, Target::Volume(GUITAR));
    volume.points = [(4.0, 1.0), (12.0, 0.2)].map(|(at, value)| Point::new(at, value)).to_vec();
    song.automation = Automation::from_envelopes([volume]);
    let edit = StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, _) = edited(&song, edit);
    assert_levels(&song, (0.0, 8.0), &after, 0.0);
    assert_levels(&song, (8.0, 24.0), &after, 12.0);
    assert!((level(&after, 10.0) - 0.6).abs() < 1e-6, "held through the new bars");
}

/// The song with its volume through `points`.
fn riding(points: &[Point]) -> ProjectState {
    let mut song = song();
    let mut volume = Envelope::new(VOLUME, Target::Volume(GUITAR));
    volume.points = points.to_vec();
    song.automation = Automation::from_envelopes([volume]);
    song
}

fn pre_chorus() -> StructureEdit {
    StructureEdit::Insert {
        before: Some(CHORUS),
        name: "Pre".into(),
        bars: 2,
    }
}

#[test]
fn a_bent_ride_cut_by_new_bars_keeps_its_shape_either_side() {
    let bent = Point {
        shape: curve::Shape::SlowStartEnd,
        ..Point::new(4.0, 1.0)
    };
    let song = riding(&[bent, Point::new(12.0, 0.2)]);
    let (after, _) = edited(&song, pre_chorus());
    for (was, now) in [(4.5, 4.5), (6.0, 6.0), (7.9, 7.9), (8.1, 12.1), (9.0, 13.0), (11.5, 15.5)] {
        let (was, now) = (level(&song, was), level(&after, now));
        assert!((was - now).abs() < 2e-3, "{was} is {now}");
    }
}

/// A jump where new bars go in is at their end: the level before it is held.
#[test]
fn new_bars_have_the_level_before_them() {
    let song = riding(&[(0.0, 1.0), (8.0, 1.0), (8.0, 0.5)].map(|(at, value)| Point::new(at, value)));
    let (after, _) = edited(&song, pre_chorus());
    assert_eq!([level(&after, 7.0), level(&after, 10.0), level(&after, 12.5)], [1.0, 1.0, 0.5]);
}

/// The bridge is at another tempo: a line in beats over it is no line as
/// it's played, which is what stays.
#[test]
fn a_ride_in_beats_over_a_tempo_change_keeps_its_levels() {
    let mut song = riding(&[Point::new(24.0, 1.0), Point::new(38.0, 0.0)]);
    let mut volume = song.automation.get(VOLUME).unwrap().clone();
    volume.time = EnvelopeTime::Beats;
    song.automation = Automation::from_envelopes([volume]);
    let last = StructureEdit::Insert {
        before: Some(BRIDGE),
        name: "Pre".into(),
        bars: 2,
    };
    let (after, _) = edited(&song, last);
    let by = span(&after, BRIDGE).0 - 16.0;
    assert_levels(&song, (0.0, 16.0), &after, 0.0);
    assert_levels(&song, (16.0, 24.0), &after, 16.0 + by);
}

#[test]
fn a_section_moved_there_and_back_leaves_no_pile_of_points() {
    let song = ridden();
    let bridge = |project: &ProjectState, before| {
        let edit = StructureEdit::Move { region: BRIDGE, before };
        edited(project, edit).0
    };
    let (mut now, mut most) = (song.clone(), 0);
    for _ in 0..4 {
        now = bridge(&bridge(&now, Some(CHORUS)), None);
        most = most.max(now.automation.get(VOLUME).unwrap().points.len());
    }
    assert!(most <= 8, "{most} points");
    assert_levels(&song, (0.0, 24.0), &now, 0.0);
}

// ── remove ──────────────────────────────────────────────────────────────

#[test]
fn a_removed_section_closes_up_and_leaves_its_items_where_they_were() {
    let song = song();
    let (after, planned) = edited(&song, StructureEdit::Remove { region: CHORUS });
    assert!(after.marks.region(CHORUS).is_none());
    assert_span(&after, VERSE, (0.0, 8.0));
    assert_span(&after, BRIDGE, (8.0, 16.0));
    assert_span(&after, SONG, (0.0, 16.0));
    assert_close(position(&after, C), 8.0);
    assert_close(position(&after, LOCKED), 21.0);
    // Never destroyed: left in place, for the owner.
    assert_close(position(&after, B), 8.0);
    assert_close(position(&after, ON_BEATS), 12.0);
    assert_eq!(why(&planned, B), "starts in Chorus, which is removed");
    assert_eq!(why(&planned, ON_BEATS), "starts in Chorus, which is removed");
    assert_eq!(why(&planned, CROSSING), "runs into Chorus, which is removed");
    assert_eq!(why(&planned, LOCKED), "is locked, so it stays where it was");
    assert_eq!(marker_at(&after, HIT), None);
    assert_eq!(marker_at(&after, LAST), Some(15.0));
    assert_eq!(point_times(&after), [0.0, 9.0]);
    assert_eq!(tempo_points(&after), [(8.0, 90.0, THREE_FOUR)]);
}

#[test]
fn removing_the_first_section_starts_the_song_with_the_next() {
    let mut song = song();
    song.marks = Marks::from_parts([], [section(VERSE, 0.0, 16.0, "Verse"), section(BRIDGE, 16.0, 24.0, "Bridge")], []);
    let (after, _) = edited(&song, StructureEdit::Remove { region: VERSE });
    assert_span(&after, BRIDGE, (0.0, 8.0));
    assert_eq!(after.tempo.tempo_at(Seconds(1.0)), 90.0);
    assert_eq!(after.tempo.signature_at(Seconds(1.0)), TimeSignature::new(3, 4));
}

// ── resize ──────────────────────────────────────────────────────────────

#[test]
fn a_grown_section_pushes_what_follows_by_its_new_bars() {
    let song = song();
    let (after, planned) = edited(
        &song,
        StructureEdit::Resize {
            region: VERSE,
            bars: 2,
            at: None,
        },
    );
    assert_span(&after, VERSE, (0.0, 12.0));
    assert_span(&after, CHORUS, (12.0, 20.0));
    assert_close(position(&after, B), 12.0);
    assert_eq!(why(&planned, CROSSING), "crosses the end of Verse");
    assert_eq!(tempo_points(&after), [(20.0, 90.0, THREE_FOUR)]);
}

#[test]
fn a_shrunk_section_loses_its_last_bars_and_what_follows_closes_up() {
    let song = song();
    let (after, planned) = edited(
        &song,
        StructureEdit::Resize {
            region: BRIDGE,
            bars: -1,
            at: None,
        },
    );
    // Its last bar: 3/4 at 90, 2 s.
    assert_span(&after, BRIDGE, (16.0, 22.0));
    assert_span(&after, SONG, (0.0, 22.0));
    assert_eq!(marker_at(&after, LAST), None);
    assert!(planned.needs_a_look.is_empty());
    assert_eq!(after.tempo, song.tempo);
}

#[test]
fn a_shrunk_section_closes_its_items_starting_in_the_cut_bars_up_with_nothing() {
    let song = song();
    let (after, planned) = edited(
        &song,
        StructureEdit::Resize {
            region: CHORUS,
            bars: -2,
            at: None,
        },
    );
    assert_span(&after, CHORUS, (8.0, 12.0));
    assert_span(&after, BRIDGE, (12.0, 20.0));
    assert_close(position(&after, ON_BEATS), 12.0);
    assert_eq!(why(&planned, ON_BEATS), "starts in the bars cut from the end of Chorus");
    assert_eq!(tempo_points(&after), [(12.0, 90.0, THREE_FOUR)]);
}

#[test]
fn bars_inserted_inside_a_section_move_what_starts_after_them() {
    let mut song = song();
    // In Verse: one before bar 2 (2–4 s), one after it (4.5 s), one across it.
    let early = Item::new(ItemId(20), GUITAR, "audio", 0.5, 1.0);
    let late = Item::new(ItemId(21), GUITAR, "audio", 4.5, 1.0);
    let across = Item::new(ItemId(22), GUITAR, "audio", 1.5, 1.0);
    song = song
        .apply_all(&[early, late, across].map(|item| ProjectAction::Item(item::ItemAction::AddItem { item })))
        .unwrap();
    let edit = StructureEdit::Resize {
        region: VERSE,
        bars: 2,
        at: Some(1),
    };
    let (after, planned) = edited(&song, edit);
    // Bar 1 starts at 2 s; two bars of 4/4 at 120 are 4 s.
    assert_span(&after, VERSE, (0.0, 12.0));
    assert_span(&after, CHORUS, (12.0, 20.0));
    assert_span(&after, SONG, (0.0, 28.0));
    assert_close(position(&after, ItemId(20)), 0.5);
    assert_close(position(&after, A), 0.0);
    assert_close(position(&after, ItemId(21)), 8.5);
    assert_close(position(&after, CROSSING), 10.0);
    assert_close(position(&after, B), 12.0);
    assert_close(position(&after, ItemId(22)), 1.5);
    assert_eq!(why(&planned, ItemId(22)), "crosses the start of bar 2 of Verse");
    // A, 0–4 s, crosses bar 1's start too.
    assert_eq!(why(&planned, A), "crosses the start of bar 2 of Verse");
    assert_eq!(tempo_points(&after), [(20.0, 90.0, THREE_FOUR)]);
}

#[test]
fn a_bar_taken_out_inside_a_section_then_put_back_returns_everything() {
    let mut song = song();
    // Nothing in bar 1 (2–4 s) but what may stay: A crosses it, so move it out.
    song = song
        .apply_all(&[ProjectAction::Item(item::ItemAction::MoveItem {
            id: A,
            track: GUITAR,
            position: 4.0,
        })])
        .unwrap();
    song = song
        .apply_all(&[ProjectAction::Item(item::ItemAction::RemoveItem { id: CROSSING })])
        .unwrap();
    let cut = StructureEdit::Resize {
        region: VERSE,
        bars: -1,
        at: Some(1),
    };
    let (shorter, planned) = edited(&song, cut);
    assert!(
        planned.needs_a_look.iter().all(|look| look.item == LOCKED),
        "{:?}",
        planned.needs_a_look
    );
    assert_span(&shorter, VERSE, (0.0, 6.0));
    assert_close(position(&shorter, A), 2.0);
    assert_close(position(&shorter, B), 6.0);
    let put_back = StructureEdit::Resize {
        region: VERSE,
        bars: 1,
        at: Some(1),
    };
    let (back, _) = edited(&shorter, put_back);
    for item in song.items.all() {
        assert_close(position(&back, item.id), item.position);
    }
    for marker in song.marks.markers() {
        assert_close(marker_at(&back, marker.id).unwrap(), marker.at);
    }
    for region in song.marks.regions() {
        assert_span(&back, region.id, (region.start, region.end));
    }
    assert_eq!(point_times(&back).len(), point_times(&song).len());
    point_times(&back)
        .iter()
        .zip(point_times(&song))
        .for_each(|(got, want)| assert_close(*got, want));
    assert_eq!(tempo_points(&back), tempo_points(&song));
}

#[test]
fn an_item_starting_in_bars_cut_inside_a_section_stays_and_is_listed() {
    let song = song();
    let (after, planned) = edited(
        &song,
        StructureEdit::Resize {
            region: CHORUS,
            bars: -1,
            at: Some(2),
        },
    );
    // Chorus's bar 2 is 12–14 s: ON_BEATS starts there.
    assert_span(&after, CHORUS, (8.0, 14.0));
    assert_close(position(&after, ON_BEATS), 12.0);
    assert_eq!(why(&planned, ON_BEATS), "starts in bar 3 of Chorus, which is cut");
    assert_close(position(&after, C), 14.0);
}

#[test]
fn a_section_that_ends_in_a_thousand_years_has_its_first_bars() {
    let mut song = song();
    let end = 3e10;
    song.marks = Marks::from_parts([], [section(VERSE, 0.0, end, "Verse")], song.marks.lanes().iter().cloned());
    let grown = plan(
        &song,
        &StructureEdit::Resize {
            region: VERSE,
            bars: 1,
            at: Some(4),
        },
        &mut fresh(100),
    );
    assert!(grown.is_ok(), "{grown:?}");
}

#[test]
fn a_bar_outside_the_section_is_refused() {
    let song = song();
    let resize = |bars, at| {
        plan(
            &song,
            &StructureEdit::Resize {
                region: VERSE,
                bars,
                at: Some(at),
            },
            &mut fresh(100),
        )
    };
    let no_such = |bars, bar| {
        Err(StructureError::NoSuchBar {
            region: VERSE,
            bar,
            bars,
            bars_in_section: 4,
        })
    };
    assert_eq!(resize(1, 5), no_such(1, 5));
    let (after, _) = edited(
        &song,
        StructureEdit::Resize {
            region: VERSE,
            bars: 1,
            at: Some(4),
        },
    );
    assert_span(&after, VERSE, (0.0, 10.0));
    assert_eq!(resize(-2, 3), no_such(-2, 3));
    assert!(resize(-1, 3).is_ok());
    assert_eq!(resize(-4, 0), Err(StructureError::NoBarsLeft { region: VERSE, bars: -4 }));
}

// ── move ────────────────────────────────────────────────────────────────

#[test]
fn a_moved_section_takes_its_items_markers_automation_and_tempo() {
    let song = song();
    let (after, planned) = edited(
        &song,
        StructureEdit::Move {
            region: BRIDGE,
            before: Some(CHORUS),
        },
    );
    assert_span(&after, VERSE, (0.0, 8.0));
    assert_span(&after, BRIDGE, (8.0, 16.0));
    assert_span(&after, CHORUS, (16.0, 24.0));
    assert_span(&after, SONG, (0.0, 24.0));
    assert_close(position(&after, A), 0.0);
    assert_close(position(&after, C), 8.0);
    assert_close(position(&after, B), 16.0);
    assert_close(position(&after, ON_BEATS), 20.0);
    assert_eq!(marker_at(&after, HIT), Some(17.0));
    assert_eq!(marker_at(&after, LAST), Some(15.0));
    let mut points = point_times(&after);
    points.sort_by(f64::total_cmp);
    assert_eq!(points, [0.0, 9.0, 16.0, 20.0]);
    assert_eq!(
        tempo_points(&after),
        [(8.0, 90.0, THREE_FOUR), (16.0, 120.0, FOUR_FOUR), (24.0, 90.0, THREE_FOUR)]
    );
    assert_eq!(why(&planned, CROSSING), "crosses the start of Chorus");
}

#[test]
fn a_move_is_a_permutation_of_the_sections() {
    let song = song();
    let spans = |project: &ProjectState| {
        let mut spans: Vec<(u64, u64)> = [VERSE, CHORUS, BRIDGE]
            .map(|id| span(project, id))
            .map(|(start, end)| ((start * 1e6).round() as u64, ((end - start) * 1e6).round() as u64))
            .to_vec();
        spans.sort();
        spans
    };
    let edit = StructureEdit::Move {
        region: VERSE,
        before: None,
    };
    let (after, _) = edited(&song, edit);
    // Verse is 8 s; Chorus and Bridge close up to 0 s, Verse ends the song.
    assert_span(&after, CHORUS, (0.0, 8.0));
    assert_span(&after, BRIDGE, (8.0, 16.0));
    assert_span(&after, VERSE, (16.0, 24.0));
    let starts: Vec<u64> = spans(&after).iter().map(|span| span.0).collect();
    assert_eq!(starts, spans(&song).iter().map(|span| span.0).collect::<Vec<_>>());
    assert_eq!(after.marks.regions().len(), song.marks.regions().len());
}

#[test]
fn moving_a_section_before_the_one_after_it_changes_nothing() {
    let song = song();
    let planned = plan(
        &song,
        &StructureEdit::Move {
            region: VERSE,
            before: Some(CHORUS),
        },
        &mut fresh(100),
    )
    .unwrap();
    assert_eq!(planned, Planned::default());
}

// ── the batch ───────────────────────────────────────────────────────────

#[test]
fn every_edit_is_one_batch_that_keeps_every_region_id() {
    let edits = [
        StructureEdit::Insert {
            before: Some(BRIDGE),
            name: "Tag".into(),
            bars: 1,
        },
        StructureEdit::Remove { region: VERSE },
        StructureEdit::Resize {
            region: CHORUS,
            bars: 3,
            at: None,
        },
        StructureEdit::Resize {
            region: CHORUS,
            bars: -3,
            at: None,
        },
        StructureEdit::Move {
            region: CHORUS,
            before: Some(VERSE),
        },
    ];
    let song = song();
    for edit in edits {
        let (after, planned) = edited(&song, edit.clone());
        let ids = |project: &ProjectState| project.marks.regions().iter().map(|region| region.id).collect::<Vec<_>>();
        let kept: Vec<MarkId> = ids(&song).into_iter().filter(|id| after.marks.region(*id).is_some()).collect();
        let gone = usize::from(matches!(edit, StructureEdit::Remove { .. }));
        assert_eq!(kept.len(), ids(&song).len() - gone, "{edit:?}");
        let new: Vec<MarkId> = ids(&after).into_iter().filter(|id| song.marks.region(*id).is_none()).collect();
        assert_eq!(new, planned.region.into_iter().collect::<Vec<_>>(), "{edit:?}");
        assert!(planned.actions.iter().all(|action| !matches!(action, ProjectAction::History(_))));
    }
}

#[test]
fn an_insert_then_its_removal_puts_everything_back() {
    let song = song();
    for (before, bars) in [(Some(CHORUS), 2), (Some(BRIDGE), 1), (Some(VERSE), 3), (None, 2)] {
        let edit = StructureEdit::Insert {
            before,
            name: "New".into(),
            bars,
        };
        let (inserted, planned) = edited(&song, edit);
        let region = planned.region.expect("a section was inserted");
        let (back, _) = edited(&inserted, StructureEdit::Remove { region });
        for item in song.items.all() {
            let now = back.items.get(item.id).unwrap();
            assert_close(now.position, item.position);
            assert_close(now.length, item.length);
            assert_eq!(now.timebase, item.timebase);
        }
        for marker in song.marks.markers() {
            assert_close(marker_at(&back, marker.id).unwrap(), marker.at);
        }
        for region in song.marks.regions() {
            assert_span(&back, region.id, (region.start, region.end));
        }
        assert!(back.marks.region(region).is_none());
        assert_eq!(back.marks.regions().len(), song.marks.regions().len());
        let (got, want) = (point_times(&back), point_times(&song));
        assert_eq!(got.len(), want.len());
        got.iter().zip(&want).for_each(|(got, want)| assert_close(*got, *want));
        let (got, want) = (tempo_points(&back), tempo_points(&song));
        assert_eq!(got.len(), want.len(), "{before:?}");
        got.iter().zip(&want).for_each(|(got, want)| {
            assert_close(got.0, want.0);
            assert_eq!((got.1, got.2), (want.1, want.2));
        });
    }
}

// ── refusals ────────────────────────────────────────────────────────────

#[test]
fn a_region_that_isnt_a_section_is_refused() {
    let song = song();
    let refused = |edit| plan(&song, &edit, &mut fresh(100));
    let not_a_section = Err(StructureError::NotASection { region: SONG });
    assert_eq!(refused(StructureEdit::Remove { region: SONG }), not_a_section);
    assert_eq!(
        refused(StructureEdit::Resize {
            region: SONG,
            bars: 1,
            at: None
        }),
        not_a_section
    );
    assert_eq!(
        refused(StructureEdit::Move {
            region: SONG,
            before: None
        }),
        not_a_section
    );
    assert_eq!(
        refused(StructureEdit::Move {
            region: VERSE,
            before: Some(SONG)
        }),
        not_a_section
    );
    assert_eq!(
        refused(StructureEdit::Insert {
            before: Some(SONG),
            name: "X".into(),
            bars: 1
        }),
        not_a_section
    );
    assert_eq!(
        refused(StructureEdit::Remove { region: MarkId(99) }),
        Err(StructureError::NotASection { region: MarkId(99) })
    );
}

#[test]
fn a_resize_to_no_bars_is_refused() {
    let song = song();
    for bars in [-4, -5] {
        assert_eq!(
            plan(
                &song,
                &StructureEdit::Resize {
                    region: VERSE,
                    bars,
                    at: None
                },
                &mut fresh(100)
            ),
            Err(StructureError::NoBarsLeft { region: VERSE, bars })
        );
    }
    assert!(
        plan(
            &song,
            &StructureEdit::Resize {
                region: VERSE,
                bars: -3,
                at: None
            },
            &mut fresh(100)
        )
        .is_ok()
    );
}

#[test]
fn a_move_before_itself_is_refused() {
    let song = song();
    assert_eq!(
        plan(
            &song,
            &StructureEdit::Move {
                region: CHORUS,
                before: Some(CHORUS)
            },
            &mut fresh(100)
        ),
        Err(StructureError::BeforeItself { region: CHORUS })
    );
}

#[test]
fn an_insert_of_no_bars_or_under_a_taken_id_is_refused() {
    let song = song();
    let insert = |bars| StructureEdit::Insert {
        before: None,
        name: "X".into(),
        bars,
    };
    assert_eq!(plan(&song, &insert(0), &mut fresh(100)), Err(StructureError::NoBars));
    assert_eq!(plan(&song, &insert(1), &mut fresh(HIT.0)), Err(StructureError::IdTaken { id: HIT }));
    assert_eq!(
        plan(&song, &insert(1), &mut fresh(VERSE.0)),
        Err(StructureError::IdTaken { id: VERSE })
    );
}

mod moved_takes {
    use super::*;
    use comping::{Area, CompId, CompingAction, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    use track::TrackAction;
    const LANED: TrackId = TrackId(2);
    const FIRST: LaneId = LaneId(1);
    const SECOND: LaneId = LaneId(2);
    const COMP: CompId = CompId(1);

    /// The song with a track more, and on its lanes something from each start
    /// to each end.
    fn with_lanes(items: &[(LaneId, f64, f64)]) -> ProjectState {
        let lanes = [(FIRST, "First"), (SECOND, "Second")].map(|(id, name)| {
            ProjectAction::from(LaneAction {
                owner: Owner::Track(LANED),
                action: CompingAction::AddLane {
                    lane: Lane::new(id, name),
                    at: None,
                },
            })
        });
        let items = (20..).zip(items).map(|(id, (lane, start, end))| {
            let item = Item {
                lane: Some(*lane),
                ..Item::new(ItemId(id), LANED, "audio", *start, end - start)
            };
            ProjectAction::from(ItemAction::AddItem { item })
        });
        let track = Track::new(LANED, "Laned");
        let mut actions = vec![ProjectAction::from(TrackAction::AddTrack { track })];
        actions.extend(lanes);
        actions.extend(items);
        song().apply_all(&actions).expect("the lanes are there")
    }

    /// [`with_lanes`], the first lane heard but for the second from 10 to 12.
    fn comped(items: &[(LaneId, f64, f64)]) -> ProjectState {
        let mut actions = vec![CompingAction::CreateComp {
            id: COMP,
            name: "Comp".into(),
        }];
        for area in [
            Area::new(0.0, 10.0, FIRST),
            Area::new(10.0, 12.0, SECOND),
            Area::new(12.0, 24.0, FIRST),
        ] {
            actions.push(CompingAction::AddCompArea { comp: COMP, area });
        }
        let owner = Owner::Track(LANED);
        let actions: Vec<ProjectAction> = actions.into_iter().map(|action| LaneAction { owner, action }.into()).collect();
        with_lanes(items).apply_all(&actions).expect("the comp is there")
    }

    /// Which lane is heard from where to where.
    fn heard(project: &ProjectState) -> Vec<(f64, f64, LaneId)> {
        let comping = project.comping(Owner::Track(LANED));
        let comp = comping.comp(COMP).expect("the comp is there");
        comp.areas.iter().map(|area| (area.start, area.end, area.lane)).collect()
    }

    /// A take a section, and a punch in Chorus.
    const TAKES: [(LaneId, f64, f64); 4] = [(FIRST, 0.0, 8.0), (FIRST, 8.0, 16.0), (FIRST, 16.0, 24.0), (SECOND, 10.0, 12.0)];

    /// Two bars, 4 s, put in before Chorus.
    fn pre() -> StructureEdit {
        StructureEdit::Insert {
            before: Some(CHORUS),
            name: "Pre".into(),
            bars: 2,
        }
    }

    #[test]
    fn a_comp_goes_along_with_the_takes_an_inserted_section_moves() {
        let (after, _) = edited(&comped(&TAKES), pre());
        assert_eq!(
            heard(&after),
            [(0.0, 8.0, FIRST), (12.0, 14.0, FIRST), (14.0, 16.0, SECOND), (16.0, 28.0, FIRST)]
        );
    }

    #[test]
    fn a_comp_goes_along_with_the_takes_of_a_moved_section() {
        let (after, _) = edited(&comped(&TAKES), bridge_first());
        assert_eq!(heard(&after), [(0.0, 18.0, FIRST), (18.0, 20.0, SECOND), (20.0, 24.0, FIRST)]);
    }

    #[test]
    fn a_take_that_crosses_the_insert_point_stays_and_is_heard_where_it_is() {
        let (after, _) = edited(&comped(&[(FIRST, 0.0, 24.0), (SECOND, 10.0, 12.0)]), pre());
        assert_eq!(heard(&after), [(0.0, 14.0, FIRST), (14.0, 16.0, SECOND), (16.0, 24.0, FIRST)]);
    }

    fn bridge_first() -> StructureEdit {
        StructureEdit::Move {
            region: BRIDGE,
            before: Some(CHORUS),
        }
    }
}

#[test]
fn automation_follows_items_can_leave_points_during_a_section_move() {
    let mut song = song();
    song.automation.leave_points = true;
    let (after, _) = edited(
        &song,
        StructureEdit::Move {
            region: BRIDGE,
            before: Some(CHORUS),
        },
    );
    assert_close(position(&after, C), 8.);
    assert_eq!(after.automation, song.automation);
}

// ── a section's own level ───────────────────────────────────────────────

/// Every edit with a level of its own on the chorus and another on the
/// bridge: each is over its section after, and nowhere else. A ride goes
/// once, with the song, and not a second time with its section's region.
#[test]
fn a_sections_own_level_goes_where_its_section_goes() {
    use automation::Span;
    use mixer::StripId;
    let guitar = StripId::Track(GUITAR);
    let over = |project: &ProjectState, id: MarkId| {
        let (from, to) = span(project, id);
        project.fader_over(guitar, Span { from, to })
    };
    let level = |project: &ProjectState, gain: f64, id: MarkId| {
        let (from, to) = span(project, id);
        let action = project.set_fader_over(guitar, Some(gain), &[Span { from, to }]);
        project.apply(&action.into()).unwrap()
    };
    let song = level(&level(&song(), 1.5, CHORUS), 0.5, BRIDGE);
    let insert = |before| StructureEdit::Insert {
        before,
        name: "New".into(),
        bars: 2,
    };
    let resize = |region, bars| StructureEdit::Resize { region, bars, at: Some(1) };
    let moved = |region, before| StructureEdit::Move { region, before };
    for edit in [
        insert(Some(VERSE)),
        insert(Some(CHORUS)),
        insert(Some(BRIDGE)),
        insert(None),
        StructureEdit::Remove { region: VERSE },
        resize(VERSE, 2),
        resize(CHORUS, 2),
        resize(CHORUS, -2),
        resize(BRIDGE, 1),
        moved(BRIDGE, Some(VERSE)),
        moved(BRIDGE, Some(CHORUS)),
        moved(VERSE, None),
    ] {
        let (after, _) = edited(&song, edit.clone());
        assert_eq!((over(&after, CHORUS), over(&after, BRIDGE)), (Some(1.5), Some(0.5)), "{edit:?}");
        let trim = parameters::Address::new(Holder::Track(GUITAR.0), parameters::strip::TRIM_VOLUME);
        let held = after.parts_on(&trim).expect("still written in parts").held;
        let mut places: Vec<(f64, f64)> = held.iter().map(|held| (held.from, held.to)).collect();
        let mut sections = vec![span(&after, CHORUS), span(&after, BRIDGE)];
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        sections.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(places.len(), 2, "{edit:?}: {held:?}");
        for (place, section) in places.iter().zip(&sections) {
            assert!(
                (place.0 - section.0).abs() < 1e-3 && (place.1 - section.1).abs() < 1e-3,
                "{edit:?}: {places:?}, {sections:?}"
            );
        }
    }
    let (after, _) = edited(&song, StructureEdit::Remove { region: CHORUS });
    assert_eq!(over(&after, BRIDGE), Some(0.5));
    assert_eq!(over(&after, VERSE), None, "the chorus's went with it");
}

#[test]
fn removing_a_region_with_contents_removes_its_items_and_closes_the_gap() {
    let song = clear_song();
    let preview = contents::plan(&song, CHORUS, contents::Operation::Delete).unwrap();
    let after = song.apply_all(&preview.actions).unwrap();
    assert!(after.items.get(B).is_none());
    assert!(after.items.get(ON_BEATS).is_none());
    assert_close(position(&after, C), 8.0);
}

fn clear_song() -> ProjectState {
    song()
        .apply_all(&[
            ItemAction::RemoveItem { id: LOCKED }.into(),
            ItemAction::RemoveItem { id: CROSSING }.into(),
        ])
        .unwrap()
}

#[test]
fn region_contents_duplicate_carries_marks_tempo_and_points() {
    let song = clear_song();
    let preview = contents::plan(&song, CHORUS, contents::Operation::Duplicate).unwrap();
    assert_eq!(preview.order, ["Verse", "Chorus", "Chorus", "Bridge"]);
    let after = song.apply_all(&preview.actions).unwrap();
    assert_eq!(after.items.all().len(), song.items.all().len() + 2);
    assert_eq!(span(&after, CHORUS), (8., 16.));
    assert_close(position(&after, C), 24.);
    assert!(after.marks.markers().iter().any(|m| m.at == 17. && m.id != HIT));
    assert_eq!(after.tempo.tempo_at(Seconds(20.)), 120.);
    assert_eq!(after.tempo.tempo_at(Seconds(24.)), 90.);
    for at in [12., 20., 25.] {
        assert!(point_times(&after).contains(&at), "{:?}", point_times(&after));
    }
}

#[test]
fn region_contents_move_and_return() {
    let song = clear_song();
    let preview = contents::plan(&song, CHORUS, contents::Operation::Later).unwrap();
    assert_eq!(preview.order, ["Verse", "Bridge", "Chorus"]);
    let after = song.apply_all(&preview.actions).unwrap();
    assert_close(position(&after, B), 16.);
    assert_close(position(&after, C), 8.);
    assert_eq!(marker_at(&after, HIT), Some(17.));
    let back = contents::plan(&after, CHORUS, contents::Operation::Earlier).unwrap();
    let restored = after.apply_all(&back.actions).unwrap();
    assert_close(position(&restored, B), 8.);
    assert_close(position(&restored, C), 16.);
}

#[test]
fn region_contents_refuses_crossings_locks_and_overlaps() {
    use contents::Operation::*;
    let locked = song().apply_all(&[ItemAction::RemoveItem { id: CROSSING }.into()]).unwrap();
    let overlap = clear_song()
        .apply_all(&[ProjectAction::Marker(MarkerAction::SetRegionBounds {
            id: VERSE,
            start: 0.,
            end: 9.,
        })])
        .unwrap();
    for op in [Duplicate, Later, Delete] {
        assert!(contents::plan(&song(), CHORUS, op).unwrap_err().contains("crosses"));
        assert!(contents::plan(&locked, CHORUS, op).unwrap_err().contains("Unlock"));
        assert!(contents::plan(&overlap, CHORUS, op).unwrap_err().contains("overlap"));
    }
}

#[test]
fn region_contents_chart_and_key_follow_the_copy() {
    use chart_document::{Section, SectionId};
    use song_key::{Key, KeyChange, SongKey};
    let mut project = clear_song();
    project.key = SongKey::from_changes([
        KeyChange {
            at: 0.,
            key: Key::major(0),
        },
        KeyChange {
            at: 10.,
            key: Key::major(3),
        },
    ]);
    project.chart.document = Some(chart_document::ChartDocument {
        sections: vec![Section {
            id: SectionId(1),
            region: CHORUS,
            note: Some("Repeat".into()),
            key: None,
            bars: Vec::new(),
            link: None,
            after: Vec::new(),
        }],
        ..Default::default()
    });
    let preview = contents::plan(&project, CHORUS, contents::Operation::Duplicate).unwrap();
    let after = project.apply_all(&preview.actions).unwrap();
    assert_eq!(after.key.key_at(16.), Some(Key::major(0)));
    assert_eq!(after.key.key_at(18.), Some(Key::major(3)));
    let sections = &after.chart.document.as_ref().unwrap().sections;
    assert_eq!(sections.len(), 2);
    assert_ne!(sections[0].id, sections[1].id);
    assert_eq!(span(&after, sections[1].region), (16., 24.));
}
