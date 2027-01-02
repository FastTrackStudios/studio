//! The editing engine, served: every `edit.*` and `edit_read.*` name in
//! the action catalog runs, or is one the editing engine lists as waiting
//! (and is refused as not served); and a drum edit through `Engine::run`
//! on WAV files this test writes: detect, lanes, quantize, the quantize
//! one undo step that undoing puts back exactly.

use super::studio_parts;
use std::path::Path;

use crate::{Config, Engine, EngineAction, Output};
use actions::{Action, ActionError, CATALOG, Refusal, Request};
use audio_item::AudioItem;
use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction, GroupTrack, Song};
use item::ItemAction;
use project::{HistoryAction, Project as _, ProjectAction};
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;
const GROUP: EditGroupId = EditGroupId(1);
/// Each stroke's error from its line, ms.
const ERRORS_MS: [f64; 14] = [4.0, -7.0, 9.0, -3.0, 11.0, -10.0, 6.0, -5.0, 2.5, -8.5, 7.5, -11.5, 3.5, -6.5];
/// The overhead's distance from the close mics, samples.
const OVERHEAD: usize = 37;

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

/// A struck sound at `at` s: a 1 ms noise click into a decaying sine.
fn strike(into: &mut [f32], at: f64, hz: f64, peak: f32, decay: f64, seed: u64) {
    let mut state = seed.max(1);
    let start = (at * f64::from(RATE)).round() as usize;
    for n in 0..(decay * f64::from(RATE)) as usize {
        let Some(out) = into.get_mut(start + n) else { break };
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let noise = (state >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
        let t = n as f64 / f64::from(RATE);
        let click = if n < 48 { noise * (1.0 - n as f32 / 48.0) } else { 0.0 };
        *out += peak * (-6.9 * t / decay).exp() as f32 * ((std::f64::consts::TAU * hz * t).sin() as f32 * 0.8 + click * 0.6);
    }
}

fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the wav");
    for s in samples {
        writer.write_sample(*s).expect("write");
    }
    writer.finalize().expect("finish the wav");
}

/// An engine holding a kit (kick, snare, overhead; a kick-notes track
/// and the drum MIDI outside the group) of strokes a few ms off their sixteenths, in WAV
/// files in `dir`, as edit group 1 with the drums preset. Gives the
/// strokes' lines, kick first.
fn kit(dir: &Path) -> (Engine, Vec<f64>) {
    let lines: Vec<f64> = (0..14).map(|n| 1.0 + n as f64 * 0.5).collect();
    let struck: Vec<f64> = lines.iter().zip(ERRORS_MS).map(|(l, e)| l + e / 1000.0).collect();
    let silence = || vec![1e-5_f32; 9 * RATE as usize];
    let (mut kick, mut snare, mut overhead) = (silence(), silence(), silence());
    let late = OVERHEAD as f64 / f64::from(RATE);
    for (n, at) in struck.iter().enumerate() {
        let (hz, decay, own, other) = if n % 2 == 0 {
            (60.0, 0.30, &mut kick, &mut snare)
        } else {
            (200.0, 0.20, &mut snare, &mut kick)
        };
        strike(own, *at, hz, 0.75, decay, 10 + n as u64);
        strike(other, *at, hz, 0.06, decay, 10 + n as u64);
        strike(&mut overhead, at + late, hz, 0.3, decay, 10 + n as u64);
    }
    let engine = offline();
    let tracks = [
        (1, "Kick In", "kick.wav", kick),
        (2, "Snare Top", "snare.wav", snare),
        (3, "Overheads", "overheads.wav", overhead),
    ];
    for (id, name, file, samples) in &tracks {
        let path = dir.join(file);
        write(&path, samples);
        engine
            .execute(EngineAction::Project(ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(*id), *name),
            })))
            .unwrap();
        let item = AudioItem::new(path.display().to_string()).item(item::ItemId(*id), TrackId(*id), 0.0, 9.0);
        engine
            .execute(EngineAction::Project(ProjectAction::Item(ItemAction::AddItem { item })))
            .unwrap();
    }
    engine
        .execute(EngineAction::Project(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(4), "Kick Notes"),
        })))
        .unwrap();
    // The part as written: each stroke on its line, the kick on 36 and the
    // snare on 38, on the track the editing engine finds by its name.
    engine
        .execute(EngineAction::Project(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(5), "Drum MIDI"),
        })))
        .unwrap();
    let mut written = midi_item::MidiItem::new();
    for (n, line) in lines.iter().enumerate() {
        // 120 a minute: two quarter notes a second.
        let start = (line * 2.0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
        let pitch = if n % 2 == 0 { 36 } else { 38 };
        written
            .notes
            .insert(midi_item::NoteId(n as u64 + 1), midi_item::Note::new(start, 240, pitch, 100));
    }
    let item = written.item(item::ItemId(5), TrackId(5), 0.0, 9.0);
    engine
        .execute(EngineAction::Project(ProjectAction::Item(ItemAction::AddItem { item })))
        .unwrap();
    let mut drums = EditGroup::new(GROUP, "Drums", edit_classes_dsp::presets::drums());
    drums.tracks = vec![
        GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]),
        GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")]),
        GroupTrack::new(TrackId(3), []),
    ];
    engine
        .execute(EngineAction::Project(ProjectAction::Editing(EditingAction::AddEditGroup {
            group: drums,
        })))
        .unwrap();
    (engine, lines)
}

/// Run an action given as JSON, by its full name.
fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    if name.starts_with("edit") && value.get("group").is_none() && name != "edit_read.scope" {
        value["group"] = json!(GROUP.0);
    }
    let body: action_call::Value = serde_json::from_value(value.clone()).expect("a JSON object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name} doesn't read: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// The kit detected and its lanes set up.
fn prepared(dir: &Path) -> (Engine, Vec<f64>) {
    let (engine, lines) = kit(dir);
    let started = std::time::Instant::now();
    run(&engine, "edit.detect", json!({})).expect("detect");
    eprintln!(
        "detect through Engine::run (3 tracks, 9 s): {:.2} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    run(&engine, "edit.set_up_lanes", json!({})).expect("lanes");
    (engine, lines)
}

/// The song as the project holds it, for reading where events play.
fn song(engine: &Engine) -> Song {
    let state = engine.project.state();
    Song {
        lanes: state
            .compings
            .all()
            .iter()
            .filter_map(|o| match o.owner {
                project::lanes::Owner::Track(t) => Some((t, o.comping.clone())),
                project::lanes::Owner::Item(_) => None,
            })
            .collect(),
        takes: std::collections::BTreeMap::new(),
        editing: state.editing,
        tracks: state.tracks,
        items: state.items,
        tempo: state.tempo,
        sections: Vec::new(),
        ..Song::default()
    }
}

fn first_kick(engine: &Engine) -> String {
    let song = song(engine);
    song.editing
        .group(GROUP)
        .unwrap()
        .events
        .iter()
        .find(|e| e.class.0 == "Kick")
        .expect("a kick found")
        .id
        .0
        .clone()
}

/// Arguments for every editing name: a name added to the catalog without
/// a line here fails the test until it's served (and given one) or listed
/// as waiting in `editing_engine::WAITING`.
fn sample(name: &str, kick: &str) -> Option<Value> {
    Some(match name {
        // The kit `another_kit` puts beside the first.
        "edit.set_up_kit" => json!({"group": 9, "folder": 20}),
        "edit.set_up_lanes" => json!({"reset": true}),
        "edit.mark_kinds" | "edit.detect" | "edit.requantize" | "edit.level" | "edit.key_from_events" | "edit.renew_ids" => json!({}),
        // Where nothing was struck (on a found attack it would be that event again, refused).
        "edit.add_snapped_event" => json!({"class": "Kick", "at": 8.5}),
        "edit.apply" => json!({"decisions": {"targets": {kick: 1.0}}}),
        "edit.fix" => json!({"fixes": [{"fix": "move", "at": "1.3", "to": {"ms": 3.0}, "class": "Kick"}]}),
        "edit.plan" | "edit.find_zones" | "edit.grid_from_notes" => json!({}),
        "edit.quantize_events" => json!({"settings": {"grid": 16, "target": "Grid"}}),
        "edit.revert" => json!({"where": {"spans": [{"from": 2.5, "to": 3.5}]}}),
        "edit.place" => json!({"ids": [kick], "to": {"by": {"ms": 2.0}}}),
        "edit.move_event_marker" => json!({"id": kick, "to": {"by": {"ms": 2.0}}, "snap": false}),
        "edit.stretch" => json!({"id": kick, "to": {"by": {"ms": 2.0}}}),
        "edit.delete" => json!({"ids": [kick]}),
        "edit.remove_span" => json!({"span": {"from": 2.0, "to": 2.4}}),
        "edit.fill_gaps" => json!({}),
        "edit.set_strength" => json!({"ids": [kick], "change": {"by": {"velocity": 5}}}),
        "edit.events_to_notes" => json!({"track": 4}),
        "edit.bench" => json!({"from": "events"}),
        "edit_read.events" | "edit_read.audit" | "edit_read.slices" | "edit_read.review" | "edit_read.groove" => json!({}),
        "edit_read.notes_in_step" => json!({"track": 4}),
        "edit_read.note_map" | "edit_read.settings" | "edit_read.detect_settings" | "edit_read.zones" | "edit_read.change_list" => {
            json!({})
        }
        "edit_read.no_hit" | "edit_read.moved_clips" | "edit.put_back" => json!({}),
        // Let go again: what comes after edits the kit.
        "edit.lock_in_place" => json!({"locked": false}),
        "edit_read.explain" => json!({"id": kick}),
        "edit_read.bars" => json!({"from_bar": 1, "to_bar": 4}),
        "edit_read.compare" => json!({"class": "Kick"}),
        "edit_read.fundamental" => json!({"class": "Kick", "key": 1, "sources": [1]}),
        "edit_read.judge" => json!({"settings": {"grid": 16}}),
        "edit_read.preview" => {
            json!({"request": {"action": "quantize_events", "group": GROUP.0, "settings": {"grid": 16, "target": "Grid"}}})
        }
        "edit_read.scope" => json!({"scope": {"tracks": [1]}}),
        "edit_read.written_notes" => json!({"written": {"class": "Kick"}}),
        _ => return None,
    })
}

/// Another kit beside the first: a folder of one kick mic, in no group.
fn another_kit(engine: &Engine) {
    let mic = Track {
        parent: Some(TrackId(20)),
        ..Track::new(TrackId(21), "Kick")
    };
    let item = AudioItem::new("kick.wav").item(item::ItemId(900), TrackId(21), 0.0, 9.0);
    for action in [
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(20), "Second Kit"),
        }),
        ProjectAction::Track(TrackAction::AddTrack { track: mic }),
        ProjectAction::Item(ItemAction::AddItem { item }),
    ] {
        engine.execute(EngineAction::Project(action)).unwrap();
    }
}

#[test]
fn every_editing_name_is_served_or_waits_with_its_reason() {
    let names: Vec<String> = CATALOG
        .iter()
        .filter(|e| matches!(e.name.contract, "edit" | "edit_read"))
        .map(|e| e.name.to_string())
        .collect();
    assert!(names.len() >= 38, "{names:?}");
    let mut problems = Vec::new();
    let (mut served, mut waiting) = (0, 0);
    for name in &names {
        let dir = tempfile::tempdir().expect("a folder");
        let (engine, _) = prepared(dir.path());
        let kick = first_kick(&engine);
        let Some(value) = sample(name, &kick) else {
            problems.push(format!(
                "{name}: no sample here: serve it and give it one, or list it in editing_engine::WAITING"
            ));
            continue;
        };
        if name == "edit.set_up_kit" {
            another_kit(&engine);
        }
        let ran = run(&engine, name, value);
        match (editing_engine::waiting(name), ran) {
            (Some(why), Err(Refusal::Action(ActionError::NotServed { .. }))) => {
                assert!(!why.is_empty());
                waiting += 1;
            }
            (Some(_), other) => problems.push(format!("{name}: listed as waiting, yet answered {other:?}")),
            (None, Ok(_)) => served += 1,
            (None, Err(why)) => problems.push(format!("{name}: served, yet refused: {why}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(
        (served, waiting),
        (names.len() - editing_engine::WAITING.len(), editing_engine::WAITING.len())
    );
}

/// A volume ride belongs to the item it was drawn on: every slice cut from
/// it plays its own stretch of the ride, from the set-up and from later cuts.
#[test]
fn slices_keep_the_volume_ride_of_the_item_they_are_cut_from() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = kit(dir.path());
    let ride = |at: f64| 1.0 - at / 18.0;
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, ride(0.0)), curve::Point::new(9.0, ride(9.0))],
        ..Envelope::new(EnvelopeId(1), Target::ItemVolume(item::ItemId(1)))
    };
    engine
        .execute(EngineAction::Project(ProjectAction::Automation(AutomationAction::AddEnvelope {
            envelope,
        })))
        .expect("the ride");
    run(&engine, "edit.detect", json!({})).expect("detect");
    run(&engine, "edit.set_up_lanes", json!({})).expect("lanes");
    run(
        &engine,
        "edit.quantize_events",
        json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}}),
    )
    .expect("quantize");
    let edited = song(&engine);
    let group = edited.editing.group(GROUP).expect("the kit").clone();
    let slices = edited.edit_items(&group.tracks[0]);
    assert!(slices.len() > 5, "cut: {}", slices.len());
    let automation = engine.project.state().automation;
    for slice in slices {
        let target = Target::ItemVolume(slice.id).into();
        let own = automation.envelopes().iter().find(|envelope| envelope.target == target);
        let own = own.unwrap_or_else(|| panic!("the slice at {} has no ride", slice.position));
        let first = own.points.first().expect("points");
        assert!(
            (first.value - ride(slice.offset)).abs() < 0.01,
            "the slice at {} starts at {}, the ride there is {}",
            slice.position,
            first.value,
            ride(slice.offset)
        );
    }
}

/// Its marker deleted, as the drum editor or an agent does: a false hit
/// fires no sample.
#[test]
fn a_hit_deleted_takes_the_note_written_from_it_away() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = kit(dir.path());
    run(&engine, "edit.detect", json!({})).expect("detect");
    run(&engine, "edit.events_to_notes", json!({"track": 4})).expect("written");
    let notes = || -> usize {
        let song = song(&engine);
        let on = song.items.on(TrackId(4));
        on.filter_map(midi_item::MidiItem::of).map(|content| content.notes.len()).sum()
    };
    let written = notes();
    let song = song(&engine);
    let group = song.editing.group(GROUP).expect("the kit");
    let noted = |event: &&editing::Event| group.note_of(&event.class).is_some() && !event.has(editing::Flag::Bleed);
    let ids = vec![group.events.iter().find(noted).expect("a hit").id.clone()];
    let delete = ProjectAction::Editing(editing::EditingAction::RemoveEditEvents { id: GROUP, ids });
    engine.execute(EngineAction::Project(delete)).expect("deleted");
    assert_eq!(notes(), written - 1);
}

/// A kit quantized, then moved by a stray drag: what moved is listed, put
/// back exactly in one step, and nothing moves it once it's locked in place.
#[test]
fn a_kit_moved_after_its_edit_is_found_put_back_and_locked() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = prepared(dir.path());
    let quantize = || json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}});
    run(&engine, "edit.quantize_events", quantize()).expect("quantize");
    let moved = || -> editing::MovedClips {
        let answer = run(&engine, "edit_read.moved_clips", json!({})).expect("read").expect("an answer");
        match serde_json::from_value(answer).expect("its answer") {
            editing::EditAnswer::MovedClips(moved) => moved,
            other => panic!("{other:?}"),
        }
    };
    let now = moved();
    assert!(now.known > 10 && now.count == 0, "{now:?}");
    let before = engine.project.state();
    let edited = song(&engine);
    let group = edited.editing.group(GROUP).expect("the kit").clone();
    let drag: Vec<ProjectAction> = group
        .tracks
        .iter()
        .flat_map(|track| edited.edit_items(track))
        .filter(|item| item.position > 1.0)
        .map(|item| {
            ItemAction::MoveItem {
                id: item.id,
                track: item.track,
                position: item.position - 0.262,
            }
            .into()
        })
        .collect();
    engine.project.execute_all(drag.clone()).expect("dragged");
    let after = moved();
    assert_eq!(after.count as usize, drag.len());
    assert!(
        after.runs.len() == 1 && (after.runs[0].by_ms + 262.0).abs() < 0.01,
        "{:?}",
        after.runs
    );
    run(&engine, "edit.put_back", json!({})).expect("put back");
    let back = engine.project.state();
    for item in before.items.all() {
        let there = back.items.get(item.id).expect("the clip");
        assert!((there.position - item.position).abs() < 1e-9, "{} at {}", item.id.0, there.position);
    }
    assert_eq!(moved().count, 0);
    engine
        .execute(EngineAction::Project(ProjectAction::History(project::HistoryAction::Undo)))
        .expect("undone");
    assert_eq!(moved().count as usize, drag.len(), "one step");
    run(&engine, "edit.put_back", json!({})).expect("put back again");

    run(&engine, "edit.lock_in_place", json!({})).expect("locked");
    assert!(moved().locked);
    engine.project.execute_all(drag.clone()).expect_err("nothing drags it now");
    run(&engine, "edit.quantize_events", json!({"settings": {"strength": 0.2}})).expect_err("nor does an edit");
    run(&engine, "edit.lock_in_place", json!({"locked": false})).expect("let go");
    engine.project.execute_all(drag).expect("it moves again");
}

/// A slice turned down and tuned by hand, then its hit moved: the slice cut
/// for it there is as the hand left it.
#[test]
fn what_a_hand_did_to_a_slice_goes_with_it_when_its_hit_is_moved() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = kit(dir.path());
    run(&engine, "edit.detect", json!({})).expect("detect");
    run(&engine, "edit.set_up_lanes", json!({})).expect("lanes");
    let settings = json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}});
    run(&engine, "edit.quantize_events", settings).expect("quantize");
    let edited = song(&engine);
    let group = edited.editing.group(GROUP).expect("the kit").clone();
    let event = group.events[3].clone();
    let placed = event.placed.unwrap_or(event.at);
    let slices = edited.edit_items(&group.tracks[0]);
    let slice = slices
        .iter()
        .rev()
        .find(|slice| slice.position <= placed && placed < slice.end())
        .expect("the hit's slice");
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 0.5)],
        ..Envelope::new(EnvelopeId(77), Target::ItemVolume(slice.id))
    };
    let tuning = vocal_tuning::Tuning {
        notes: vec![vocal_tuning::Note {
            id: vocal_tuning::NoteId(1),
            start: slice.offset,
            end: slice.offset + 0.1,
            sung: 57.4,
            confidence: 0.9,
            edit: vocal_tuning::NoteEdit::NONE,
        }],
        bypass: false,
    };
    let tuned = vocal_tuning::TuningAction::SetTunedNotes {
        id: slice.id,
        notes: tuning.notes.clone(),
    };
    engine.execute(EngineAction::Tuning(tuned)).expect("tuned");
    for action in [
        AutomationAction::AddEnvelope { envelope }.into(),
        ItemAction::SetPitch {
            id: slice.id,
            semitones: -2.0,
        }
        .into(),
    ] {
        engine.execute(EngineAction::Project(action)).expect("by hand");
    }
    run(
        &engine,
        "edit.place",
        json!({"ids": [event.id.0], "to": {"to": {"seconds": placed + 0.030}}, "snap": false}),
    )
    .expect("placed");
    let moved = song(&engine);
    let slices = moved.edit_items(&group.tracks[0]);
    let slice = slices
        .iter()
        .rev()
        .find(|slice| slice.position <= placed + 0.031 && placed + 0.031 < slice.end())
        .expect("its slice where it is now");
    assert_eq!(slice.pitch, -2.0);
    let kept = vocal_tuning::Tuning::from_data(&slice.data).expect("its notes");
    assert_eq!((kept.notes.len(), kept.notes[0].sung), (1, 57.4));
    let automation = engine.project.state().automation;
    let ride = automation.on(&Target::ItemVolume(slice.id).address()).expect("its ride");
    assert_eq!(ride.value_at(0.01), Some(0.5));
    assert_eq!(automation.envelopes().len(), 1, "and on no other slice");
}

/// The gain the player gives `item` at `t` on the timeline, its volume and
/// its take's together (`audio_item_player::Curves::gains`).
fn played_gain(envelopes: &item::ItemEnvelopes, item: &item::Item, t: f64) -> f64 {
    let Some(curves) = envelopes.get(&item.id) else { return 1.0 };
    let value = |points: &[curve::Point], scaling: curve::Scaling| {
        curve::value_at(points, t - curves.origin).map_or(1.0, |value| scaling.gain(value))
    };
    let take = curves.take_at(t).map_or(1.0, |take| value(&take.volume, take.scaling));
    value(&curves.volume, curves.volume_scaling) * take
}

/// Counted in beats, bent and joined along the fader; a take's own; a
/// take's with its item's: each slice is as loud all through as the
/// recording was there.
#[test]
fn slices_are_as_loud_as_the_recording_was_there_whatever_its_rides() {
    use automation::{AutomationAction, Envelope, EnvelopeId, EnvelopeTime, Target};
    use comping::{CompingAction, Lane, LaneId};
    use curve::{Point, Scaling, Shape};
    use project::lanes::{LaneAction, Owner};
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = kit(dir.path());
    let shaped = |at: f64, value: f64, shape: Shape| Point {
        shape,
        ..Point::new(at, value)
    };
    let own = LaneId(1);
    let take = |id: u64| Target::TakeVolume {
        item: item::ItemId(id),
        lane: own,
    };
    let mut steps: Vec<ProjectAction> = Vec::new();
    for id in [2, 3].map(item::ItemId) {
        let on = |action| {
            ProjectAction::Lanes(LaneAction {
                owner: Owner::Item(id),
                action,
            })
        };
        let lane = Lane::new(own, "own");
        steps.push(on(CompingAction::AddLane { lane, at: None }));
        let recording = engine.project.state().items.get(id).expect("the recording").clone();
        let take = item::Take::new(own, recording.offset, recording.data);
        steps.push(ItemAction::SetTake { id, take }.into());
        steps.push(on(CompingAction::PlayLane { lane: own }));
    }
    let envelopes = [
        Envelope {
            // 120 a minute: 18 beats are its 9 seconds.
            time: EnvelopeTime::Beats,
            scaling: Scaling::Fader,
            points: vec![
                shaped(0.0, 0.2, Shape::FastStart),
                shaped(7.0, 1.6, Shape::Square),
                shaped(9.0, 0.4, Shape::SlowStartEnd),
                shaped(12.0, 1.0, Shape::Linear),
                shaped(18.0, 0.1, Shape::Linear),
            ],
            ..Envelope::new(EnvelopeId(1), Target::ItemVolume(item::ItemId(1)))
        },
        Envelope {
            points: vec![Point::new(0.0, 1.0), Point::new(9.0, 0.1)],
            ..Envelope::new(EnvelopeId(2), take(2))
        },
        Envelope {
            points: vec![
                Point::new(1.0, 0.5),
                Point::new(4.3, 2.0),
                Point::new(4.3, 1.0),
                Point::new(8.0, 1.5),
            ],
            ..Envelope::new(EnvelopeId(3), Target::ItemVolume(item::ItemId(2)))
        },
        Envelope {
            points: vec![Point::new(0.0, 0.3), Point::new(9.0, 1.3)],
            ..Envelope::new(EnvelopeId(4), take(3))
        },
    ];
    steps.extend(envelopes.map(|envelope| AutomationAction::AddEnvelope { envelope }.into()));
    for step in steps {
        engine.execute(EngineAction::Project(step)).expect("the rides");
    }
    let before = engine.project.state();
    let recorded = strip_fader::strips::item_envelopes(&before);
    run(&engine, "edit.detect", json!({})).expect("detect");
    run(&engine, "edit.set_up_lanes", json!({})).expect("lanes");
    run(
        &engine,
        "edit.quantize_events",
        json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}}),
    )
    .expect("quantize");
    let edited = song(&engine);
    let now = strip_fader::strips::item_envelopes(&engine.project.state());
    let group = edited.editing.group(GROUP).expect("the kit").clone();
    for track in &group.tracks {
        let was = before.items.get(item::ItemId(track.track.0)).expect("the recording");
        let slices = edited.edit_items(track);
        assert!(slices.len() > 5, "cut: {}", slices.len());
        for slice in &slices {
            for n in 0..=20 {
                let into = slice.length * f64::from(n) / 20.0;
                let (is, meant) = (
                    played_gain(&now, slice, slice.position + into),
                    played_gain(&recorded, was, was.timeline_time(slice.content_time(slice.position + into))),
                );
                // A jump within a sample of here may fall either side.
                let jump = (slice.offset + into - 4.3).abs() < 1e-3 || [3.5, 4.5].iter().any(|at| (slice.offset + into - at).abs() < 1e-3);
                assert!(
                    jump || (is - meant).abs() < 0.004,
                    "track {}, {into:.3} s into the slice at {}: {is}, was {meant}",
                    track.track.0,
                    slice.position
                );
            }
        }
    }
}

#[test]
fn a_drum_edit_is_one_step_and_undoing_it_restores_the_project_exactly() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, lines) = prepared(dir.path());
    let before = engine.project.state();
    let started = std::time::Instant::now();
    let answer = run(
        &engine,
        "edit.quantize_events",
        json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}}),
    )
    .expect("quantize")
    .expect("an answer");
    eprintln!(
        "quantize through Engine::run, applied as one step: {:.2} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(answer["report"]["moved"], json!(14), "{answer}");
    let edited = song(&engine);
    let group = edited.editing.group(GROUP).unwrap().clone();
    // Each kick and snare plays on its line, its detection's error aside.
    for (event, line) in group.events.iter().zip(&lines) {
        let plays = edited.plays(&group, event).expect("plays");
        assert!(
            (plays - line).abs() <= 0.0015,
            "{} plays at {plays}, its line is {line}",
            event.id.0
        );
    }
    // Every track cut by the same pieces.
    let cuts = |t: &GroupTrack| -> Vec<(f64, f64, f64)> { edited.edit_items(t).iter().map(|i| (i.position, i.length, i.offset)).collect() };
    let first = cuts(&group.tracks[0]);
    assert!(group.tracks.iter().all(|t| cuts(t) == first), "phase-locked");
    // One step: undone, the project is what it was; redone, it's the edit again.
    let after = engine.project.state();
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .expect("undo");
    assert!(
        engine.project.state() == before,
        "undoing the quantize restores the project exactly"
    );
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Redo)))
        .expect("redo");
    assert!(engine.project.state() == after, "and redoing it is the edit again");
}

/// A song's whole way: a kit quantized (cut or stretched), its kick ridden
/// down, saved, and opened by another engine. The song is the same, to the
/// last action, and so is what it plays.
#[test]
fn a_kit_quantized_and_ridden_plays_the_same_after_its_song_is_saved_and_opened_again() {
    for method in ["slice", "stretch"] {
        let dir = tempfile::tempdir().expect("a folder");
        let (engine, _) = prepared(dir.path());
        let settings = json!({"grid": 16, "target": "Grid", "tolerance_ms": 0.5, "method": method});
        run(&engine, "edit.quantize_events", json!({ "settings": settings })).expect("quantize");
        ride(&engine, 1, 0.25);
        let volume = parameters::Address::new(
            parameters::Holder::Track(1),
            parameters::ParameterId::from(parameters::strip::VOLUME),
        );
        let state = engine.project.state();
        assert!(state.automation.on(&volume).is_some(), "{method}: the ride is in the song");
        let song = dir.path().join("Song");
        run(&engine, "project_file.save_session", json!({"to": song.display().to_string()})).expect("saved");
        let again = offline();
        again.open(&song).expect("opened");
        assert!(
            again.project.state() == engine.project.state(),
            "{method}: the song opened is the song saved"
        );
        let (before, after) = (from_the_top(&engine), from_the_top(&again));
        assert!(before.iter().any(|sample| sample.abs() > 0.1), "{method}: it plays");
        let apart = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(
            before.len() == after.len() && apart < 1e-4,
            "{method}: what's heard differs by {apart}"
        );
    }
}

/// The same kit, cut and ridden, written as a REAPER project and opened
/// from that: what it plays is the song's.
#[test]
fn a_kit_quantized_and_ridden_plays_the_same_from_the_reaper_project_it_exports() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engine, _) = prepared(dir.path());
    let settings = json!({"grid": 16, "target": "Grid", "tolerance_ms": 0.5, "method": "slice"});
    run(&engine, "edit.quantize_events", json!({ "settings": settings })).expect("quantize");
    ride(&engine, 1, 0.25);
    let song = dir.path().join("Song");
    run(&engine, "project_file.save_session", json!({"to": song.display().to_string()})).expect("saved");
    let exported = run(&engine, "project_export.export_project", json!({}))
        .expect("exported")
        .expect("an answer");
    let again = offline();
    again.open(Path::new(exported["file"].as_str().expect("a file"))).expect("opened");
    let (before, after) = (from_the_top(&engine), from_the_top(&again));
    assert!(before.iter().any(|sample| sample.abs() > 0.1), "it plays");
    assert_eq!(before.len(), after.len());
    let (at, apart) = before
        .iter()
        .zip(&after)
        .map(|(a, b)| (a - b).abs())
        .enumerate()
        .fold((0, 0.0_f32), |most, now| if now.1 > most.1 { now } else { most });
    let seconds = at as f64 / 2.0 / f64::from(RATE);
    assert!(
        apart < 1e-3,
        "differs by {apart} at {seconds} s; not written: {}",
        exported["not_written"]
    );
}

/// `track`'s fader held at `to` from 2 s to 4 s, in touch.
fn ride(engine: &Engine, track: u64, to: f64) {
    use automation_writing::{Touch, WritingAction};
    let mode = automation::AutomationAction::SetTrackMode {
        owner: automation::ModeOwner::Track(TrackId(track)),
        mode: automation::Mode::Touch,
    };
    engine
        .execute(EngineAction::Project(ProjectAction::Automation(mode)))
        .expect("touch");
    let write = |action| {
        engine
            .run(Request {
                by: session::Author::LOCAL,
                action: Action::AutomationWriting(action),
            })
            .expect("writes")
    };
    engine
        .execute(EngineAction::Transport(transport::TransportAction::Play))
        .expect("plays");
    let address = parameters::Address::new(
        parameters::Holder::Track(track),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let touch: Touch =
        serde_json::from_value(write(WritingAction::BeginTouch { address, at: Some(2.0) }).expect("a touch")).expect("a touch");
    write(WritingAction::TouchValue {
        touch,
        value: to,
        at: Some(2.1),
    });
    write(WritingAction::EndTouch { touch, at: Some(4.0) });
    engine
        .execute(EngineAction::Transport(transport::TransportAction::Stop))
        .expect("stops");
}

/// Eight seconds of the song from its start, interleaved.
fn from_the_top(engine: &Engine) -> Vec<f32> {
    let transport = |action| engine.execute(EngineAction::Transport(action)).expect("the transport");
    transport(transport::TransportAction::SetMetronome { on: false });
    transport(transport::TransportAction::Seek { seconds: 0.0 });
    transport(transport::TransportAction::Play);
    let mut heard = Vec::new();
    engine.render_into(8 * u64::from(RATE), &mut heard).expect("renders");
    heard
}

/// Whatever an edit is made of that changes while it is worked out, it is
/// worked out again; what it isn't made of leaves it as it is.
#[test]
fn an_edit_is_worked_out_again_when_what_it_is_made_of_has_changed() {
    let track = TrackId(1);
    let item = AudioItem::new("kick.wav").item(item::ItemId(1), track, 0.0, 4.0);
    let song = project::ProjectState::from_parts([Track::new(track, "Kick")], [item]);
    let owner = project::lanes::Owner::Track(track);
    let lane = comping::Lane::new(comping::LaneId(1), "1");
    let action = comping::CompingAction::AddLane { lane, at: None };
    let ride = automation::Envelope::new(automation::EnvelopeId(1), automation::Target::ItemVolume(item::ItemId(1)));
    let changes: [(ProjectAction, usize); 7] = [
        (
            ItemAction::MoveItem {
                id: item::ItemId(1),
                track,
                position: 1.0,
            }
            .into(),
            2,
        ),
        (project::lanes::LaneAction { owner, action }.into(), 2),
        (
            EditingAction::AddEditGroup {
                group: EditGroup::new(GROUP, "Kit", editing::Preset::plain()),
            }
            .into(),
            2,
        ),
        (tempo_map::TempoAction::SetTempoAt { at: 0.0, bpm: 90.0 }.into(), 2),
        (automation::AutomationAction::AddEnvelope { envelope: ride }.into(), 2),
        (
            TrackAction::RenameTrack {
                id: track,
                name: "Kick In".into(),
            }
            .into(),
            2,
        ),
        (
            mixer::MixerAction::SetVolume {
                id: mixer::StripId::Track(track),
                gain: 0.5,
            }
            .into(),
            1,
        ),
    ];
    let asked = Action::from(EditingAction::RemoveEditGroup { id: GROUP });
    for (change, tries) in changes {
        let after = song.apply_all(std::slice::from_ref(&change)).expect("the change");
        let mut worked = 0;
        let now = std::cell::RefCell::new(song.clone());
        let result = crate::worked_out(
            &asked,
            || now.borrow().clone(),
            |on| {
                worked += 1;
                now.replace(after.clone());
                Ok(crate::WorkedOut {
                    actions: Vec::new(),
                    answer: json!(on == after),
                })
            },
        );
        assert_eq!(worked, tries, "{change:?}");
        assert_eq!(result.expect("worked out").answer, json!(tries == 2), "{change:?}");
    }
}

#[test]
fn a_kit_cut_inside_long_fades_keeps_the_recorded_level() {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let dir = tempfile::tempdir().unwrap();
    let (engine, _) = kit(dir.path());
    let length = 1.51957281643092;
    for id in [1, 2, 3].map(item::ItemId) {
        let fades = ItemAction::SetFades {
            id,
            fade_in: length,
            fade_out: 2.5,
        };
        engine.execute(EngineAction::Project(fades.into())).unwrap();
        let shape = ItemAction::SetFadeShape {
            id,
            end: item::FadeEnd::In,
            shape: item::FadeShape::FastStart,
            curve: 0.2,
        };
        engine.execute(EngineAction::Project(shape.into())).unwrap();
    }
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 0.5), curve::Point::new(9.0, 1.0)],
        ..Envelope::new(EnvelopeId(1), Target::ItemVolume(item::ItemId(1)))
    };
    engine
        .execute(EngineAction::Project(AutomationAction::AddEnvelope { envelope }.into()))
        .unwrap();
    run(&engine, "edit.detect", json!({})).unwrap();
    run(&engine, "edit.set_up_lanes", json!({})).unwrap();
    let before = engine.project.state();
    run(
        &engine,
        "edit.quantize_events",
        json!({"settings": {"grid": 16, "target": "Grid", "tolerance_ms": 0.5}}),
    )
    .unwrap();
    let edited = song(&engine);
    let now = strip_fader::strips::item_envelopes(&engine.project.state());
    for track in &edited.editing.group(GROUP).unwrap().tracks {
        let slices = edited.edit_items(track);
        assert!(slices.len() > 5);
        for slice in slices {
            assert!(
                slice.fade_in.seconds <= 0.05 && slice.fade_out.seconds <= 0.05,
                "track {} at {} offset {} length {} fades {:?} {:?}",
                track.track.0,
                slice.position,
                slice.offset,
                slice.length,
                slice.fade_in,
                slice.fade_out
            );
            for n in 0..=20 {
                let at = slice.position + slice.length * f64::from(n) / 20.0;
                let into = slice.content_time(at);
                let rise = item::FadeShape::FastStart.bent(into / length, 0.2);
                let fall = ((9.0 - into) / 2.5).clamp(0.0, 1.0);
                let volume = if track.track == TrackId(1) { 0.5 + into / 18.0 } else { 1.0 };
                let got = played_gain(&now, &slice, at);
                let want = volume * rise * fall;
                assert!(
                    (got - want).abs() < 0.004,
                    "slice at {}, content {into}, got {got}, expected {want}",
                    slice.position
                );
            }
        }
    }
    let after = engine.project.state();
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert!(engine.project.state() == before);
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Redo)))
        .unwrap();
    assert!(engine.project.state() == after);
    let path = dir.path().join("Fades");
    run(&engine, "project_file.save_session", json!({"to": path.display().to_string()})).unwrap();
    let reopened = offline();
    reopened.open(&path).unwrap();
    assert!(reopened.project.state() == engine.project.state());
}

#[test]
fn quantized_prints_follow_the_source_cuts_through_playback_export_and_undo() {
    use project::lanes::Owner;
    use render::Listening as _;
    let dir = tempfile::tempdir().unwrap();
    let (engine, _) = kit(dir.path());
    run(&engine, "edit.detect", json!({})).unwrap();
    for (id, file) in [(1, "kick.wav"), (2, "snare.wav"), (3, "overheads.wav")] {
        let path = dir.path().join(format!("print-{file}"));
        std::fs::copy(dir.path().join(file), &path).unwrap();
        let print = crate::freeze::supplied_print(path.display().to_string(), item::ItemId(100 + id), TrackId(id), 9.);
        engine.execute(EngineAction::Project(print.into())).unwrap();
    }
    run(&engine, "edit.set_up_lanes", json!({})).unwrap();
    let folder = dir.path().join("Song");
    run(&engine, "project_file.save_session", json!({"to":folder.display().to_string()})).unwrap();
    let engine = offline();
    engine.open(&folder).unwrap();
    let play = || {
        let samples = from_the_top(&engine);
        engine.execute(EngineAction::Transport(transport::TransportAction::Stop)).unwrap();
        samples
    };
    // Prime the freshly opened engine. Its first block differs even on
    // unedited replay. Compare complete passes from the same warm state.
    drop(play());
    let original = play();
    assert!(original.iter().any(|sample| sample.abs() > 0.1));
    assert!(original == play(), "unchanged playback must repeat exactly");
    let before = engine.project.state();
    run(
        &engine,
        "edit.quantize_events",
        json!({"settings":{"grid":16,"target":"Grid","tolerance_ms":0.5}}),
    )
    .unwrap();
    let song = engine.project.state();
    let heard = crate::freeze::playback(&song, Some(&folder)).unwrap();
    for track in [TrackId(1), TrackId(2), TrackId(3)] {
        let cuts = |state: &project::ProjectState, printed| {
            let on_track = state.items.on(track).filter(|i| crate::freeze::cache(i) == printed);
            let mut pieces = audio_item::comp::pieces(on_track, state.compings.get(Owner::Track(track)), |id| {
                state.compings.get(Owner::Item(id))
            });
            pieces.sort_by(|a, b| a.position.total_cmp(&b.position));
            pieces
                .into_iter()
                .map(|i| (i.position, i.length, i.offset, i.rate, i.fade_in, i.fade_out))
                .collect::<Vec<_>>()
        };
        let printed = cuts(&heard, true);
        assert!(printed.len() > 3, "track {track:?} must play the whole cut recording");
        assert_eq!(printed, cuts(&song, false));
        assert!(
            printed
                .windows(2)
                .any(|w| w[0].0 + w[0].1 > w[1].0 && w[0].5.seconds > 0. && w[1].4.seconds > 0.)
        );
    }
    let quantized = play();
    assert!(quantized.iter().any(|sample| sample.abs() > 0.1));
    assert!(quantized != original);
    let files = engine
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                range: render::Range::Span { from: 0., to: 8. },
                ..Default::default()
            },
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .unwrap();
    let samples: Vec<_> = hound::WavReader::open(folder.join(&files[0].path))
        .unwrap()
        .samples::<f32>()
        .map(Result::unwrap)
        .collect();
    assert_eq!(samples.len(), quantized.len());
    assert!(samples == quantized, "export differs from playback");
    engine
        .execute(EngineAction::Project(ProjectAction::History(HistoryAction::Undo)))
        .unwrap();
    assert!(before == engine.project.state());
    let reverted = play();
    assert!(original == reverted, "undo must restore the original audio");
}
