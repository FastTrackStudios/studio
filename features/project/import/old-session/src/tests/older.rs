//! Old Studio's project document at schemas 1 to 3, each written by the
//! code that wrote it (`fixtures/older-writer`): what it holds opens as
//! the same song at schema 4 does, what it couldn't hold opens at the
//! engine's defaults, and the import says which schema it was.

#![allow(clippy::float_cmp, reason = "every value compared was written as it is read")]

use super::fixtures::{built, model_of, song, song_folder};
use crate::What;
use crate::model::*;
use project::ProjectState;
use track::TrackId;

const SCHEMAS: [i64; 3] = [1, 2, 3];

fn opened(schema: i64) -> crate::Opened {
    let folder = song_folder(&format!("schema-{schema}"));
    crate::open(&folder, &folder).expect("it opens")
}

/// `song` with only what every schema could hold.
fn in_every_schema(song: SessionModel) -> SessionModel {
    let tracks = song.tracks.into_iter().map(|track| TrackState {
        guid: track.guid,
        parent: track.parent,
        name: track.name,
        color: track.color,
        volume: track.volume,
        pan: track.pan,
        muted: track.muted,
        soloed: track.soloed,
        phase_inverted: track.phase_inverted,
        parent_send: track.parent_send,
        visible_in_tcp: track.visible_in_tcp,
        visible_in_mixer: track.visible_in_mixer,
        ..TrackState::default()
    });
    let items = song.items.into_iter().map(|(guid, item)| {
        let take = TakeState {
            name: item.take.name,
            source: item.take.source,
            start_offset: item.take.start_offset,
            playrate: item.take.playrate,
            ..TakeState::default()
        };
        let item = ItemState {
            track: item.track,
            position: item.position,
            length: item.length,
            snap_offset: item.snap_offset,
            muted: item.muted,
            locked: item.locked,
            volume: item.volume,
            fade_in: item.fade_in,
            fade_out: item.fade_out,
            fade_in_shape: item.fade_in_shape,
            fade_out_shape: item.fade_out_shape,
            label: item.label,
            color: item.color,
            take,
            ..ItemState::default()
        };
        (guid, item)
    });
    SessionModel {
        tracks: tracks.collect(),
        items: items.collect(),
        markers: song.markers,
        regions: song.regions,
        tempo: song.tempo,
        chart: song.chart,
        ..SessionModel::default()
    }
}

#[test]
fn every_schema_reads_as_the_song_it_was_written_from() {
    for schema in SCHEMAS {
        let source = model_of(&format!("schema-{schema}"));
        assert_eq!(source.schema, Some(schema));
        let mut wanted = in_every_schema(song(""));
        if schema == 1 {
            // Fixed lanes came with schema 2, and the second take on them.
            wanted.items.remove("{I-VOX-2}");
        }
        assert_eq!(in_every_schema(source.model), wanted, "schema {schema}");
        assert!(source.missing_blobs.is_empty(), "schema {schema}");
    }
}

#[test]
fn from_schema_2_on_the_mix_reads_as_it_was_written() {
    let now = song("");
    for schema in [2, 3] {
        let then = model_of(&format!("schema-{schema}")).model;
        for (then, now) in then.tracks.iter().zip(&now.tracks) {
            let name = format!("schema {schema}: {}", now.name);
            assert_eq!(then.lanes, now.lanes, "{name}");
            let effects = |track: &TrackState| {
                track
                    .fx
                    .iter()
                    .map(|fx| (fx.guid.clone(), fx.plugin.clone(), fx.name.clone(), fx.enabled))
                    .collect::<Vec<_>>()
            };
            assert_eq!(effects(then), effects(now), "{name}");
            let sends = |track: &TrackState| {
                track
                    .sends
                    .iter()
                    .map(|send| (send.dest.clone(), send.mode.clone(), send.volume, send.pan))
                    .collect::<Vec<_>>()
            };
            assert_eq!(sends(then), sends(now), "{name}");
        }
        for what in ["volume", "fx:{FX-EQ}:3"] {
            assert_eq!(then.tracks[1].envelopes[what].points, now.tracks[1].envelopes[what].points);
        }
        for (guid, item) in &now.items {
            assert_eq!(then.items[guid].take.stretch, item.take.stretch, "schema {schema}: {guid}");
            assert_eq!(then.items[guid].take.notes, item.take.notes, "schema {schema}: {guid}");
            assert_eq!(then.items[guid].fixed_lane, item.fixed_lane, "schema {schema}: {guid}");
        }
    }
}

#[test]
fn a_recordings_hits_and_a_leveled_takes_gain_came_with_schema_3() {
    let third = model_of("schema-3").model;
    let hit = &third.take_markers["Media/Kick.wav#hit-1"];
    assert_eq!((hit.at, hit.name.as_str()), (1.5, "Kick"));
    let kept = hit.hit.as_ref().expect("a drum hit");
    assert_eq!(
        (kept.piece.as_str(), kept.origin.as_str(), kept.peak_db),
        ("Kick", "approved", -6.0)
    );
    let gain = &third.items["{I-KICK}"].take.volume;
    assert_eq!(
        gain.iter().map(|point| (point.at, point.value)).collect::<Vec<_>>(),
        [(0.0, 1.0), (1.0, 0.5)]
    );
    assert!(model_of("schema-2").model.take_markers.is_empty());
}

#[test]
fn every_schema_opens_as_a_project_and_says_which_it_was() {
    for schema in SCHEMAS {
        let opened = opened(schema);
        assert!(
            opened.not_carried.iter().any(|note| note.what == What::OldSchema { schema }),
            "schema {schema}: {:?}",
            opened.not_carried
        );
        let project: ProjectState = built(&opened);
        let names: Vec<&str> = project.tracks.all().iter().map(|track| track.name.as_str()).collect();
        assert_eq!(names, ["Drums", "Kick", "Snare", "Bass", "Vocal"], "schema {schema}");
        // As the engine makes a track and its master: heard at unity.
        assert_eq!(project.mixer.master.gain, 1.0, "schema {schema}");
        let vocal = project.mixer.strip(TrackId(5));
        assert!(vocal.gain == 1.0 && !vocal.muted && !vocal.armed, "schema {schema}");
        let kick = project
            .items
            .all()
            .iter()
            .find(|item| item.track == TrackId(2))
            .expect("the kick's item");
        assert_eq!((kick.position, kick.length, kick.offset), (1.0, 4.0, 0.5), "schema {schema}");
        assert_eq!((kick.rate, kick.pitch), (1.0, 0.0), "schema {schema}");
        assert_eq!(project.routing.sends().len(), usize::from(schema > 1), "schema {schema}");
        assert_eq!(
            project.automation.envelopes().len(),
            // Schema 3's third is the leveled take's gain.
            [0, 2, 3][usize::try_from(schema - 1).expect("from 1")],
            "schema {schema}"
        );
    }
}
