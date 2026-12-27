//! The written part, held up to the events: a kit's events and its drum
//! MIDI, every number worked out by hand. No audio: before an edit group
//! has lanes, each event plays where it was recorded.
//!
//! The song is 120 in 4/4 (a beat 0.5 s, a bar 2 s, a sixteenth 0.125 s),
//! eight bars. As written (track 10, `Drum MIDI`): the kick (36) on 1 and
//! 3, the snare (38) on 2 and 4, every bar; a hi-hat (42) on eighth
//! triplets through bar 2's first two beats. As played: every kick 4 ms
//! late, every snare 3 ms early, but bar 3's 2 played 40 ms late and bar
//! 6's 4 not played; a Tom 2 1 ms after bar 7's downbeat (on the kick's
//! note: a figure on another class), and three Tom 1 sixteenths after bar
//! 8's 3 (written nowhere).

use crate::EditingEngine;
use editing::{
    ClassLabel, EditAnswer, EditGroup, EditGroupId, EditOutcome, EditQuery, EditRequest, Editing, EditingAction, Editor, Event, EventId,
    RequestError, Song, Where, Written, ZoneKind,
};
use item::{Item, ItemId, Items};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use track::{Track, TrackId, Tracks};

const GROUP: EditGroupId = EditGroupId(1);
const MIDI: TrackId = TrackId(10);
const HITS: TrackId = TrackId(11);
const BEAT: f64 = 0.5;
const BAR: f64 = 2.0;

fn engine() -> EditingEngine {
    EditingEngine::new(std::sync::Arc::new(NoMedia))
}

/// The reads here hear nothing.
struct NoMedia;

impl media::MediaStore for NoMedia {
    fn load(&self, id: media::MediaId) -> Result<media::MediaInfo, media::MediaError> {
        Err(media::MediaError::NotFound { id })
    }
    fn audio(&self, _id: media::MediaId) -> Option<std::sync::Arc<media::Decoded>> {
        None
    }
    fn set_folder(&self, _folder: String) {}
    fn stream(&self, _id: media::MediaId, _from: u64, _way: media::Way) -> Option<std::sync::Arc<media::Window>> {
        None
    }
    fn underruns(&self) -> u64 {
        0
    }
    fn availability(&self, _id: media::MediaId) -> media::Availability {
        media::Availability::Offline
    }
    fn read(&self, id: media::MediaId) -> Result<Box<dyn media::Frames>, media::MediaError> {
        Err(media::MediaError::NotFound { id })
    }

    fn load_later(&self, id: media::MediaId) -> media::Loading {
        media::load_now(self, id)
    }

    fn on_loaded(&self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) {}

    fn loads_pending(&self) -> usize {
        0
    }

    fn loads_ended(&self) -> u64 {
        0
    }

    fn wait_loaded(&self, _most: std::time::Duration) -> bool {
        true
    }
}

/// Where beat `beat` (from 1) of bar `bar` (from 1) is, s.
fn at(bar: u32, beat: f64) -> f64 {
    f64::from(bar - 1) * BAR + (beat - 1.0) * BEAT
}

fn event(class: &str, t: f64) -> Event {
    let mut e = Event::new(EventId::new(format!("{class}@{:.4}", t)), ClassLabel::new(class), t);
    e.peak_db = -6.0;
    e
}

fn events() -> Vec<Event> {
    let mut out = Vec::new();
    for bar in 1..=8 {
        out.push(event("Kick", at(bar, 1.0) + 0.004));
        out.push(event("Kick", at(bar, 3.0) + 0.004));
        out.push(event("Snare", at(bar, 2.0) + if bar == 3 { 0.040 } else { -0.003 }));
        if bar != 6 {
            out.push(event("Snare", at(bar, 4.0) - 0.003));
        }
    }
    out.push(event("Tom 2", at(7, 1.0) + 0.001));
    for n in 1..=3 {
        out.push(event("Tom 1", at(8, 3.0) + f64::from(n) * 0.125));
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

/// The written part's MIDI item: notes at quarter-note `beats` from the
/// song's start, on `pitch`.
fn written_item(id: u64, track: TrackId, notes: &[(f64, u8)]) -> Item {
    let mut content = MidiItem::new();
    for (n, (beats, pitch)) in notes.iter().enumerate() {
        let start = (beats * Q as f64).round() as i64;
        content.notes.insert(NoteId(n as u64 + 1), Note::new(start, Q / 4, *pitch, 100));
    }
    content.item(ItemId(id), track, 0.0, 16.0)
}

fn written_notes() -> Vec<(f64, u8)> {
    let mut notes = Vec::new();
    for bar in 0..8 {
        let b = f64::from(bar) * 4.0;
        notes.extend([(b, 36), (b + 2.0, 36), (b + 1.0, 38), (b + 3.0, 38)]);
    }
    // Eighth triplets through bar 2's first two beats, off the beats.
    notes.extend([4.0 + 1.0 / 3.0, 4.0 + 2.0 / 3.0, 5.0 + 1.0 / 3.0, 5.0 + 2.0 / 3.0].map(|b| (b, 42)));
    notes
}

fn song() -> Song {
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![editing::GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")])];
    drums.events = events();
    Song {
        editing: Editing::default().apply(&EditingAction::AddEditGroup { group: drums }).unwrap(),
        tracks: Tracks::from_tracks([
            Track::new(TrackId(1), "Kick In"),
            Track::new(MIDI, "Drum MIDI"),
            Track::new(HITS, "Drum Hits"),
        ]),
        items: Items::from_items([written_item(1, MIDI, &written_notes())]),
        ..Song::default()
    }
}

fn read(song: &Song, query: EditQuery) -> EditAnswer {
    engine()
        .read(song.clone(), query.clone())
        .unwrap_or_else(|why| panic!("{query:?}: {why}"))
}

fn apply(song: &Song, outcome: &EditOutcome) -> Song {
    let mut next = song.clone();
    for action in &outcome.items {
        next.items = next.items.apply(action).unwrap();
    }
    for action in &outcome.editing {
        next.editing = next.editing.apply(action).unwrap();
    }
    next
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

#[test]
fn the_written_part_is_found_by_name_and_read_through_the_map() {
    let song = song();
    let EditAnswer::WrittenNotes(kick) = read(
        &song,
        EditQuery::WrittenNotes {
            group: GROUP,
            written: Written::Class(ClassLabel::new("Kick")),
            span: None,
            page: 0,
        },
    ) else {
        panic!("written notes")
    };
    assert_eq!((kick.track, kick.total, kick.notes.len()), (MIDI, 16, 16));
    let third = &kick.notes[3];
    assert!(
        close(third.time, at(2, 3.0), 1e-9) && third.bar == 2 && close(third.beat, 3.0, 1e-9) && third.pitch == 36,
        "{third:?}"
    );
    // A note number, and a page past the end.
    let EditAnswer::WrittenNotes(hats) = read(
        &song,
        EditQuery::WrittenNotes {
            group: GROUP,
            written: Written::Note(42),
            span: None,
            page: 1,
        },
    ) else {
        panic!("written notes")
    };
    assert_eq!((hats.total, hats.notes.len()), (4, 0));
    // Over a span only.
    let EditAnswer::WrittenNotes(snare) = read(
        &song,
        EditQuery::WrittenNotes {
            group: GROUP,
            written: Written::Class(ClassLabel::new("Snare")),
            span: Some(editing::Span { from: 0.0, to: 4.0 }),
            page: 0,
        },
    ) else {
        panic!("written notes")
    };
    assert_eq!(snare.notes.iter().map(|n| n.time).collect::<Vec<_>>(), [0.5, 1.5, 2.5, 3.5]);
}

#[test]
fn no_written_part_is_said_and_a_generated_item_is_none() {
    let mut song = song();
    let query = EditQuery::Compare {
        group: GROUP,
        class: ClassLabel::new("Kick"),
        span: None,
        window_ms: None,
        limit: None,
    };
    // The drum MIDI track holding only a guide (a generator's MIDI).
    let mut guide = written_item(1, MIDI, &written_notes());
    midi_conventions::Role::Guide.write_into(&mut guide.data);
    song.items = Items::from_items([guide]);
    assert_eq!(engine().read(song.clone(), query.clone()), Err(RequestError::NoWrittenPart));
    // And no such track.
    song.tracks = Tracks::from_tracks([Track::new(TrackId(1), "Kick In")]);
    assert_eq!(engine().read(song, query), Err(RequestError::NoWrittenPart));
}

#[test]
fn a_class_is_compared_with_its_notes() {
    let song = song();
    let compare = |class: &str| {
        let EditAnswer::Compare(c) = read(
            &song,
            EditQuery::Compare {
                group: GROUP,
                class: ClassLabel::new(class),
                span: None,
                window_ms: None,
                limit: Some(3),
            },
        ) else {
            panic!("compare")
        };
        c
    };
    let kick = compare("Kick");
    assert_eq!(
        (kick.notes, kick.events, kick.matched, kick.missing, kick.extra),
        (16, 16, 16, 0, 0)
    );
    assert_eq!(kick.pitches, [36]);
    assert!(
        close(kick.median_offset_ms.unwrap(), 4.0, 1e-6) && close(kick.worst_offset_ms.unwrap(), 4.0, 1e-6),
        "{kick:?}"
    );
    let snare = compare("Snare");
    assert_eq!(
        (snare.notes, snare.events, snare.matched, snare.missing, snare.extra),
        (16, 15, 15, 1, 0)
    );
    assert!(close(snare.median_offset_ms.unwrap(), -3.0, 1e-6), "{snare:?}");
    assert!(close(snare.worst_offset_ms.unwrap(), 40.0, 1e-6), "{snare:?}");
    // The missing note first, then the worst: bar 6's 4, bar 3's 2.
    assert_eq!(snare.detail.len(), 3);
    assert_eq!(
        (snare.detail[0].bar, snare.detail[0].beat, snare.detail[0].offset_ms),
        (6, 4.0, None)
    );
    assert_eq!((snare.detail[1].bar, snare.detail[1].beat), (3, 2.0));
}

#[test]
fn every_event_is_reviewed_against_the_part() {
    let song = song();
    let EditAnswer::Review(reviewed) = read(
        &song,
        EditQuery::Review {
            group: GROUP,
            place: Where::everywhere(),
            fills: false,
            limit: None,
        },
    ) else {
        panic!("review")
    };
    let [r] = reviewed.as_slice() else {
        panic!("one stretch: {reviewed:?}")
    };
    assert_eq!(r.name, "whole song");
    // 16 kicks and 14 snares on their notes; the late snare off its own;
    // the Tom 2 on the kick's note; the three Tom 1s unwritten.
    assert_eq!(
        (r.events, r.on_note, r.off_note, r.on_other, r.unwritten),
        (35, 30, 1, 1, 3),
        "{r:?}"
    );
    let off = &r.off[0];
    assert_eq!(
        (off.class.as_str(), off.plays_at.as_str(), off.written_at.as_str(), off.off_ms),
        ("Snare", "3.2.08", "3.2.00", 40.0)
    );
    assert!(r.gaps.is_empty(), "no lanes, no slices");
    // A section by name: bar 3 alone.
    let mut sections = song.clone();
    sections.sections = vec![editing::Section {
        name: "Verse".into(),
        span: editing::Span {
            from: at(3, 1.0),
            to: at(4, 1.0),
        },
    }];
    let EditAnswer::Review(verse) = read(
        &sections,
        EditQuery::Review {
            group: GROUP,
            place: Where {
                spans: Vec::new(),
                sections: vec!["Verse".into()],
            },
            fills: false,
            limit: None,
        },
    ) else {
        panic!("review")
    };
    assert_eq!((verse[0].name.as_str(), verse[0].events, verse[0].off_note), ("Verse", 4, 1));
}

#[test]
fn the_groove_is_learned_and_its_departures_said() {
    let song = song();
    let EditAnswer::Groove(grooves) = read(
        &song,
        EditQuery::Groove {
            group: GROUP,
            place: Where::everywhere(),
            triplets: false,
        },
    ) else {
        panic!("groove")
    };
    let [g] = grooves.as_slice() else { panic!("one stretch") };
    assert_eq!((g.cycle_bars, g.cycles), (1, 8));
    let slots = |class: &str| -> Vec<(String, u32, u32)> {
        g.classes
            .iter()
            .find(|c| c.class.as_str() == class)
            .unwrap()
            .slots
            .iter()
            .map(|s| (s.at.clone(), s.played, s.of))
            .collect()
    };
    assert_eq!(slots("Kick"), [("1".into(), 8, 8), ("3".into(), 8, 8)]);
    assert_eq!(slots("Snare"), [("2".into(), 8, 8), ("4".into(), 7, 8)]);
    let kick = &g.classes.iter().find(|c| c.class.as_str() == "Kick").unwrap().slots[0];
    assert!(close(kick.feel_ms, 4.0, 0.05), "the kick sits 4 ms behind: {kick:?}");
    assert!(
        g.classes.iter().all(|c| !c.class.as_str().starts_with("Tom")),
        "a tom in one bar is no slot"
    );
    let bars: Vec<i32> = g.departures.iter().map(|d| d.bar).collect();
    assert_eq!(bars, [6, 7, 8]);
    assert_eq!(g.departures[0].missing, ["Snare 4"]);
    assert_eq!(g.departures[2].extra.len(), 3);
}

#[test]
fn notes_written_from_the_events_are_in_step_until_an_event_goes() {
    let song = song();
    let written = engine()
        .edit(
            song.clone(),
            EditRequest::EventsToNotes {
                group: GROUP,
                track: HITS,
                classes: Vec::new(),
            },
        )
        .unwrap();
    let song = apply(&song, &written);
    let check = |song: &Song| {
        let EditAnswer::NotesInStep(step) = read(
            song,
            EditQuery::NotesInStep {
                group: GROUP,
                track: HITS,
                span: None,
            },
        ) else {
            panic!("in step")
        };
        step
    };
    let step = check(&song);
    assert!(step.in_step, "{step:?}");
    assert_eq!((step.events, step.notes), (35, 35));
    // An event forgotten: its note is a stray.
    let gone = song.editing.group(GROUP).unwrap().events[0].clone();
    let mut fewer = song.clone();
    fewer.editing = fewer
        .editing
        .apply(&EditingAction::RemoveEditEvents {
            id: GROUP,
            ids: vec![gone.id.clone()],
        })
        .unwrap();
    let step = check(&fewer);
    assert!(!step.in_step && step.unplayed.is_empty(), "{step:?}");
    assert_eq!(step.stray.len(), 1);
    assert!(close(step.stray[0], gone.at, 0.001), "{step:?}");
}

#[test]
fn the_plan_sends_each_event_to_its_written_note() {
    let song = song();
    let outcome = engine()
        .edit(
            song.clone(),
            EditRequest::Plan {
                group: GROUP,
                place: Where::everywhere(),
                settings: editing::plan::Settings::default(),
                apply: false,
            },
        )
        .unwrap();
    assert!(
        outcome.items.is_empty() && outcome.editing.is_empty(),
        "a plan alone changes nothing"
    );
    let plan = outcome.report.plan.unwrap();
    assert_eq!((outcome.report.events, plan.hits.len()), (35, 35));
    // The late snare goes to its note's line, carried by the lean.
    let late = song
        .editing
        .group(GROUP)
        .unwrap()
        .events
        .iter()
        .find(|e| e.class.as_str() == "Snare" && close(e.at, at(3, 2.0) + 0.04, 1e-9))
        .unwrap()
        .clone();
    let planned = plan.hits.iter().find(|h| h.id == late.id.0).unwrap();
    assert!(planned.reason == editing::plan::Reason::Midi, "{planned:?}");
    assert!((planned.target - at(3, 2.0)).abs() < 0.010, "{planned:?}");
}

#[test]
fn a_section_played_twice_is_planned_without_what_is_between() {
    let mut song = song();
    song.sections = [2, 5]
        .map(|bar| editing::Section {
            name: "Chorus".into(),
            span: editing::Span {
                from: at(bar, 1.0) - 0.01,
                to: at(bar + 1, 1.0) - 0.01,
            },
        })
        .into();
    let choruses = EditRequest::Plan {
        group: GROUP,
        place: Where {
            spans: Vec::new(),
            sections: vec!["Chorus".into()],
        },
        settings: editing::plan::Settings::default(),
        apply: false,
    };
    let plan = engine().edit(song, choruses).unwrap().report.plan.unwrap();
    assert_eq!(plan.hits.len(), 8, "{:?}", plan.hits);
}

#[test]
fn a_bar_cut_short_by_a_change_of_meter_has_its_beats_in_order() {
    let mut song = song();
    song.tempo = tempo_map::TempoMap::from_points(
        120.0,
        tempo_map::TimeSignature {
            numerator: 4,
            denominator: 4,
        },
        vec![tempo_map::TempoPoint {
            at: at(3, 2.0),
            bpm: 120.0,
            signature: Some(tempo_map::TimeSignature {
                numerator: 2,
                denominator: 4,
            }),
            shape: tempo_map::TempoShape::default(),
            tension: 0.0,
        }],
    );
    let (asked, _) = crate::written::plan(
        &song,
        song.editing.group(GROUP).unwrap(),
        &Where::everywhere(),
        &editing::plan::Settings::default(),
        crate::cut::Base::Now,
    )
    .unwrap();
    assert!(asked.beats.is_sorted(), "{:?}", asked.beats);
}

#[test]
fn fills_are_found_where_the_player_leaves_the_groove() {
    let song = song();
    let outcome = engine()
        .edit(song.clone(), EditRequest::FindZones { group: GROUP, span: None })
        .unwrap();
    let after = apply(&song, &outcome);
    let zones = &after.editing.group(GROUP).unwrap().zones;
    // Bar 7's downbeat (a tom where the groove has none) and bar 8's
    // third beat (three toms more): two fills, both found, both toms.
    assert_eq!(zones.len(), 2, "{zones:?}");
    assert!(
        zones
            .iter()
            .all(|z| z.kind == ZoneKind::Fill && z.origin == editing::ZoneOrigin::Auto && z.note.contains("toms"))
    );
    assert!(
        zones[0].start <= at(7, 1.0) + 0.001 && at(7, 1.0) + 0.001 < zones[0].end,
        "{zones:?}"
    );
    assert!(zones[1].start <= at(8, 3.0) + 0.125 && at(8, 3.375) < zones[1].end, "{zones:?}");
    // A hit pushed 10 ms ahead of the fill is in it, one ahead of the next
    // beat isn't.
    let holds = |zone: &editing::Zone, t: f64| zone.start <= t && t < zone.end;
    assert!(holds(&zones[1], at(8, 3.0) - 0.010), "{zones:?}");
    let next = (zones[1].end / 0.5).round() * 0.5;
    assert!(!holds(&zones[1], next - 0.010), "{zones:?}");
    // Asked for from the fill's own first beat on, it's found the same.
    let first = (zones[1].start / 0.5).round() * 0.5;
    let from_it = EditRequest::FindZones {
        group: GROUP,
        span: Some(editing::Span {
            from: first,
            to: at(9, 1.0),
        }),
    };
    let there = engine().edit(after.clone(), from_it).unwrap();
    let there = apply(&after, &there).editing.group(GROUP).unwrap().zones.clone();
    assert_eq!(there.iter().map(|z| z.start).collect::<Vec<_>>(), [zones[0].start, zones[1].start]);
    // Finding again replaces them.
    let again = engine()
        .edit(after.clone(), EditRequest::FindZones { group: GROUP, span: None })
        .unwrap();
    assert_eq!(apply(&after, &again).editing.group(GROUP).unwrap().zones.len(), 2);
}

#[test]
fn a_grid_zone_is_proposed_where_the_part_is_written_on_triplets() {
    let song = song();
    let outcome = engine()
        .edit(song.clone(), EditRequest::GridFromNotes { group: GROUP, span: None })
        .unwrap();
    let after = apply(&song, &outcome);
    let zones = &after.editing.group(GROUP).unwrap().zones;
    let [zone] = zones.as_slice() else { panic!("{zones:?}") };
    // Bar 2's first two beats, on eighth triplets (12 to the whole note).
    assert_eq!((zone.kind, zone.grid), (ZoneKind::Grid, Some(12)));
    assert!(close(zone.start, at(2, 1.0), 1e-6) && close(zone.end, at(2, 3.0), 1e-6), "{zone:?}");
    // Over a span without them, none.
    let none = engine()
        .edit(
            song,
            EditRequest::GridFromNotes {
                group: GROUP,
                span: Some(editing::Span { from: 4.0, to: 16.0 }),
            },
        )
        .unwrap();
    assert!(matches!(&none.editing[0], EditingAction::ReplaceFoundZones { zones, .. } if zones.is_empty()));
}

#[test]
fn a_grid_counts_from_each_bar_after_an_odd_one() {
    use crate::lines::{grid_line, straight};
    let meter = |numerator, denominator| tempo_map::TimeSignature { numerator, denominator };
    let change = |at, signature| tempo_map::TempoPoint {
        at,
        bpm: 120.0,
        signature: Some(signature),
        shape: tempo_map::TempoShape::default(),
        tension: 0.0,
    };
    let mut song = song();
    let common = meter(4, 4);
    // One bar of 7/8 from 4 to 5.75 s.
    song.tempo = tempo_map::TempoMap::from_points(120.0, common, vec![change(4.0, meter(7, 8)), change(5.75, common)]);
    for (grid, played, line) in [
        (4, 5.74, 5.75),
        (4, 6.27, 6.25),
        (8, 5.76, 5.75),
        (4, 3.98, 4.0),
        (4, 5.45, 5.5),
        (12, 5.92, 5.9166667),
    ] {
        assert!(
            close(straight(&song, grid, played), line, 1e-6),
            "{played} s on 1/{grid}: {}",
            straight(&song, grid, played)
        );
    }
    // Swung: the second eighth of the first beat after it.
    let (line, _) = grid_line(&song, 8, 66.0, 6.07);
    assert!(close(line, 5.75 + 0.33, 1e-6), "{line}");
    // A change of meter off the beat, as an earlier tempo change leaves one.
    song.tempo = tempo_map::TempoMap::from_points(120.0, common, vec![change(10.05, common)]);
    for (played, line) in [(10.06, 10.05), (10.18, 10.175), (12.04, 12.05), (9.99, 10.0)] {
        assert!(
            close(straight(&song, 16, played), line, 1e-6),
            "{played} s: {}",
            straight(&song, 16, played)
        );
    }
}

#[test]
fn follow_a_midi_track_uses_its_onset_and_only_when_selected() {
    let song = song();
    let group = song.editing.group(GROUP).unwrap();
    let settings = editing::Settings {
        target: editing::Target::Follow(MIDI),
        ..group.settings.clone()
    };
    let mut lines = crate::lines::Lines::read(&engine().media, &song, group, &settings, &[]).unwrap();
    let mut event = group.events[0].clone();
    event.at = 2.045;
    // A different choice from the surrounding pattern.
    lines.planned.as_mut().unwrap().targets.insert(event.id.0.clone(), 2.125);
    assert_eq!(lines.of(&song, &settings, 16, &event), Some(2.0));
    let original = editing::Settings {
        target: editing::Target::Planned,
        ..settings
    };
    assert_eq!(lines.of(&song, &original, 16, &event), Some(2.125));
    let missing = track::TrackId(909);
    let invalid = editing::Settings {
        target: editing::Target::Follow(missing),
        ..original
    };
    assert!(
        matches!(crate::lines::Lines::read(&engine().media, &song, group, &invalid, &[]), Err(RequestError::NoSuchTrack { track }) if track == missing)
    );
}
