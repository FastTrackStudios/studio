//! The drums' hits off the markers (#1149): Out of the Black as an older
//! import wrote it (877 drum markers, `snare 53%`), saved as its session's
//! text and read back, migrated: the drum markers leave the marker lane,
//! each a hit on its drum's track in the Ignition folder at the same time
//! and strength, the band's markers and the sections kept, the lights the
//! same byte for byte through the song, and a second migration nothing.

use std::sync::Arc;

use item::ItemAction;
use marker::{MarkId, Marker, MarkerAction};
use project::{ProjectAction, ProjectState};
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use show_import::drum_markers;
use time::SampleRate;
use track::{TrackAction, TrackId};

use crate::out_of_the_black::imported;

/// Out of the Black as the import wrote it before this change: no hit
/// items, its drums' onsets the session's markers.
fn as_markers(imported: &show_import::Imported) -> ProjectState {
    let project = &imported.project;
    let folder = project
        .tracks
        .all()
        .iter()
        .find(|t| t.name == drum_markers::DRUM_HITS)
        .expect("the import's Drum hits folder")
        .id;
    let drums: Vec<TrackId> = project
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent == Some(folder))
        .map(|t| t.id)
        .collect();
    let mut actions: Vec<ProjectAction> = project
        .items
        .all()
        .iter()
        .filter(|i| drums.contains(&i.track))
        .map(|i| ProjectAction::Item(ItemAction::RemoveItem { id: i.id }))
        .collect();
    actions.extend(drums.iter().map(|id| ProjectAction::Track(TrackAction::RemoveTrack { id: *id })));
    actions.push(ProjectAction::Track(TrackAction::RemoveTrack { id: folder }));
    let mut id = project
        .marks
        .markers()
        .iter()
        .map(|m| m.id.0)
        .chain(project.marks.regions().iter().map(|r| r.id.0))
        .max()
        .unwrap_or(0);
    let end = imported.translation.end_beat;
    for (beat, name) in &imported.translation.markers {
        if drum_hits::kit_hit(name).is_some() {
            id += 1;
            let at = imported.tempo.seconds_at(time::Beats(beat.min(end))).0;
            actions.push(ProjectAction::Marker(MarkerAction::AddMarker {
                marker: Marker::new(MarkId(id), at, name.clone()),
            }));
        }
    }
    project.apply_all(&actions).expect("the older import's form")
}

/// Every frame of universe 1 through the song, 40 a second.
fn frames(project: &ProjectState, tempo: &tempo_map::TempoMap) -> Vec<Vec<u8>> {
    let stage = Arc::new(Stage::from_project(&project.patch, &project.fixtures, &project.show));
    let items: Vec<item::Item> = project.items.all().to_vec();
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &items,
        tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let length = project
        .items
        .all()
        .iter()
        .filter(|i| i.kind == lighting_item::KIND)
        .map(item::Item::end)
        .fold(0.0, f64::max);
    (0..(length * 40.0) as u64)
        .map(|k| {
            lights
                .evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0)
                .universe(1)
                .map(|u| u.to_vec())
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn out_of_the_blacks_drum_markers_become_hit_items_and_the_lights_play_the_same() {
    let imported = imported();
    // The import itself writes none.
    assert!(
        !imported
            .project
            .marks
            .markers()
            .iter()
            .any(|m| drum_hits::kit_hit(&m.name).is_some()),
        "a new import writes no drum marker"
    );
    let older = as_markers(&imported);
    let drum_markers_before: Vec<(f64, String)> = older
        .marks
        .markers()
        .iter()
        .filter(|m| drum_hits::kit_hit(&m.name).is_some())
        .map(|m| (m.at, m.name.clone()))
        .collect();
    assert_eq!(drum_markers_before.len(), 877);
    // A copy of its session's text, read back: the session as it opens.
    let text = session_text::to_text(&older);
    let opened = session_text::from_text(&text).expect("its text reads");
    let migration = drum_markers::migration(&opened);
    assert_eq!(migration.total(), 877);
    assert_eq!(
        (
            migration.moved["kick"],
            migration.moved["snare"],
            migration.moved["crash"],
            migration.moved["tom"]
        ),
        (509, 285, 42, 41)
    );
    assert_eq!(
        migration.tracks,
        [
            "Ignition/Drum hits/Kick",
            "Ignition/Drum hits/Snare",
            "Ignition/Drum hits/Tom",
            "Ignition/Drum hits/Crash"
        ]
    );
    let migrated = opened.apply_all(&migration.actions).expect("one step");

    // The hit markers leave the marker lane; the band's and the sections stay.
    assert!(!migrated.marks.markers().iter().any(|m| drum_hits::kit_hit(&m.name).is_some()));
    let kept: Vec<(f64, String)> = opened
        .marks
        .markers()
        .iter()
        .filter(|m| drum_hits::kit_hit(&m.name).is_none())
        .map(|m| (m.at, m.name.clone()))
        .collect();
    assert_eq!(
        migrated.marks.markers().iter().map(|m| (m.at, m.name.clone())).collect::<Vec<_>>(),
        kept
    );
    assert_eq!(kept.len(), 5, "the band's stops: {kept:?}");
    assert_eq!(migration.kept, 5);
    assert_eq!(migrated.marks.regions(), opened.marks.regions(), "the sections kept");

    // Each a hit on its drum's track, at the same time and strength.
    let onsets = drum_hits::item_onsets(migrated.items.all(), &migrated.tempo);
    assert_eq!(onsets.len(), 877);
    for (at, name) in &drum_markers_before {
        let (drum, strength) = drum_hits::kit_hit(name).unwrap();
        let found = onsets.iter().find(|(t, kind, s)| {
            (t - at).abs() < 0.001 && *kind == drum && (s - f32::from(drum_hits::velocity_of(strength)) / 127.0).abs() < 1e-6
        });
        assert!(found.is_some(), "{name} at {at:.4} s is a hit on {drum}");
    }
    for item in migrated
        .items
        .all()
        .iter()
        .filter(|i| midi_conventions::Role::of(&i.data) == Some(midi_conventions::Role::DrumHits))
    {
        let track = migrated.tracks.get(item.track).unwrap();
        let notes = midi_item::MidiItem::of(item).unwrap();
        let drum = drum_hits::drum_of(notes.notes.values().next().unwrap().pitch).unwrap();
        assert_eq!(track.name.to_lowercase(), drum, "a {drum}'s hits on its own track");
        let parent = migrated.tracks.get(track.parent.unwrap()).unwrap();
        assert_eq!(
            (
                parent.name.as_str(),
                migrated.tracks.get(parent.parent.unwrap()).unwrap().name.as_str()
            ),
            ("Drum hits", "Ignition")
        );
    }
    // What the lights read of the drums is the same.
    let before = drum_hits::hits_with(&opened.marks, opened.items.all(), &opened.tempo);
    let after = drum_hits::hits_with(&migrated.marks, migrated.items.all(), &migrated.tempo);
    assert_eq!(after.counts, before.counts);
    assert_eq!(
        after.sections.iter().map(|s| s.onsets.len()).collect::<Vec<_>>(),
        before.sections.iter().map(|s| s.onsets.len()).collect::<Vec<_>>()
    );

    // The light show plays the same, frame for frame through the song.
    let (a, b) = (frames(&opened, &opened.tempo), frames(&migrated, &migrated.tempo));
    assert!(a.len() > 1000, "{} frames", a.len());
    for (k, (x, y)) in a.iter().zip(&b).enumerate() {
        assert_eq!(x, y, "frame {k} ({:.2} s) differs after the migration", k as f64 / 40.0);
    }

    // Saved and opened again: nothing more to move.
    let again = session_text::from_text(&session_text::to_text(&migrated)).expect("its text reads");
    assert!(drum_markers::migration(&again).actions.is_empty());
    assert_eq!(
        drum_hits::item_onsets(again.items.all(), &again.tempo).len(),
        877,
        "the hit items read back from the text"
    );
}

/// A song with no drum marker (the other recital sessions): nothing.
#[test]
fn a_session_with_no_drum_marker_is_left_as_it_is() {
    let imported = imported();
    let migration = drum_markers::migration(&imported.project);
    assert!(migration.actions.is_empty() && migration.total() == 0);
}
