//! The small song of `../../song.rs`, as much of it as each older schema
//! could hold, written by that schema's own writer: one Loro document a
//! schema, `<folder>/schema-<n>.loro`.

mod schema_1;
mod schema_2;
mod schema_3;

/// What every schema holds: tracks in folders and their mix, items and
/// what they play, markers, regions, the tempo map and the chart.
macro_rules! song {
    ($schema:ident) => {{
        use std::collections::BTreeMap;
        use $schema::model::*;
        let track = |guid: &str, name: &str, parent: Option<&str>| TrackState {
            guid: guid.into(),
            parent: parent.map(Into::into),
            name: name.into(),
            volume: 1.0,
            parent_send: true,
            visible_in_tcp: true,
            visible_in_mixer: true,
            ..TrackState::default()
        };
        let mut drums = track("{T-DRUMS}", "Drums", None);
        drums.color = Some(0x00cc_3333);
        let mut kick = track("{T-KICK}", "Kick", Some("{T-DRUMS}"));
        (kick.volume, kick.pan) = (0.5, -0.25);
        let mut snare = track("{T-SNARE}", "Snare", Some("{T-DRUMS}"));
        (snare.muted, snare.phase_inverted) = (true, true);
        let mut bass = track("{T-BASS}", "Bass", None);
        (bass.soloed, bass.pan) = (true, 0.5);
        let vocal = track("{T-VOCAL}", "Vocal", None);
        let item = |track: &str, length: f64, name: &str, source: Option<&str>| ItemState {
            track: track.into(),
            length,
            volume: 1.0,
            fade_in_shape: "linear".into(),
            fade_out_shape: "linear".into(),
            take: TakeState {
                name: name.into(),
                source: source.map(Into::into),
                playrate: 1.0,
                ..TakeState::default()
            },
            ..ItemState::default()
        };
        let mut kick_item = item("{T-KICK}", 4.0, "Kick", Some("Media/Kick.wav"));
        (kick_item.position, kick_item.volume) = (1.0, 0.8);
        (kick_item.fade_in, kick_item.fade_out) = (0.01, 0.5);
        kick_item.take.start_offset = 0.5;
        let mut snare_item = item("{T-SNARE}", 8.0, "Snare", Some("Media/Snare.wav"));
        snare_item.muted = true;
        let mut items = BTreeMap::new();
        items.insert("{I-KICK}".into(), kick_item);
        items.insert("{I-SNARE}".into(), snare_item);
        items.insert("{I-BASS}".into(), item("{T-BASS}", 8.0, "Bass line", None));
        items.insert("{I-VOX-1}".into(), item("{T-VOCAL}", 4.0, "Vocal 1", Some("Media/Vocal 1.wav")));
        let region = |start: f64, name: &str| RegionState {
            start,
            end: start + 4.0,
            name: name.into(),
            ..RegionState::default()
        };
        let mut intro = region(0.0, "Intro");
        intro.color = Some(0x0033_66cc);
        SessionModel {
            tracks: vec![drums, kick, snare, bass, vocal],
            items,
            markers: BTreeMap::from([(
                "{M-1}".into(),
                MarkerState {
                    at: 2.0,
                    name: "Fill".into(),
                    ..MarkerState::default()
                },
            )]),
            regions: BTreeMap::from([("{R-1}".into(), intro), ("{R-2}".into(), region(4.0, "Verse"))]),
            tempo: vec![
                TempoPoint {
                    at: 0.0,
                    bpm: 120.0,
                    beats_per_bar: 4,
                    beat_unit: 4,
                },
                TempoPoint {
                    at: 4.0,
                    bpm: 90.0,
                    beats_per_bar: 3,
                    beat_unit: 4,
                },
            ],
            chart: "Small Song\n\nIntro 4\nVerse 4\n".into(),
            ..SessionModel::default()
        }
    }};
}

/// What schema 2 adds: effects, a send, automation, fixed lanes, stretch
/// markers and notes.
macro_rules! and_the_mix {
    ($schema:ident, $song:ident) => {{
        use $schema::model::*;
        let effect = |guid: &str, plugin: &str, name: &str, enabled: bool| FxState {
            guid: guid.into(),
            plugin: plugin.into(),
            name: name.into(),
            enabled,
            ..FxState::default()
        };
        let envelope = |points: [(f64, f64); 2]| EnvelopeState {
            mode: "read".into(),
            visible: true,
            points: points
                .into_iter()
                .map(|(at, value)| EnvelopePointState {
                    at,
                    value,
                    shape: 0,
                    tension: 0.0,
                })
                .collect(),
            ..EnvelopeState::default()
        };
        let kick = &mut $song.tracks[1];
        kick.fx = vec![
            effect("{FX-EQ}", "clap:com.fasttrackstudio.eq", "FTS EQ", true),
            effect("{FX-COMP}", "clap:com.fasttrackstudio.comp", "FTS Comp", false),
        ];
        // The state `one-file`'s store keeps, by its name there.
        kick.fx[1].state = Some("9256039151e104324fdb097faef788ff1f04a9a922e759cf84ae34575e962dbb".into());
        kick.envelopes.insert("volume".into(), envelope([(0.0, 0.5), (4.0, 1.0)]));
        kick.envelopes
            .insert("fx:{FX-EQ}:3".into(), envelope([(2.0, 0.75), (6.0, 0.25)]));
        $song.tracks[2].sends = vec![SendState {
            dest: "{T-BASS}".into(),
            mode: "post_fader".into(),
            volume: 0.5,
            pan: 0.25,
            ..SendState::default()
        }];
        $song.tracks[4].lanes = LaneState {
            count: 2,
            names: vec!["Take 1".into(), "Take 2".into()],
            play_mask: 0b01,
        };
        $song.items.get_mut("{I-KICK}").unwrap().take.stretch = vec![
            StretchPoint {
                at: 0.0,
                source: 0.0,
                slope: 0.0,
            },
            StretchPoint {
                at: 2.0,
                source: 2.1,
                slope: 0.0,
            },
        ];
        let bass = &mut $song.items.get_mut("{I-BASS}").unwrap().take;
        bass.midi = true;
        bass.notes = [(0.0, 1.0, 40, 100), (2.0, 2.0, 43, 90)]
            .into_iter()
            .map(|(start, length, pitch, velocity)| NoteState {
                start,
                length,
                pitch,
                velocity,
                channel: 0,
            })
            .collect();
        $song.items.get_mut("{I-VOX-1}").unwrap().fixed_lane = Some(0);
        let mut second = $song.items["{I-VOX-1}"].clone();
        second.fixed_lane = Some(1);
        second.take.name = "Vocal 2".into();
        second.take.source = Some("Media/Vocal 2.wav".into());
        $song.items.insert("{I-VOX-2}".into(), second);
    }};
}

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: old-session-older-writer <folder>"));
    std::fs::create_dir_all(&folder).unwrap();
    macro_rules! write {
        ($schema:ident, $number:literal, $song:expr) => {{
            assert_eq!($schema::doc::SCHEMA, $number);
            let document = $schema::doc::SessionDoc::new();
            document.write(&$song, "fixture").unwrap();
            let bytes = document.updates_since(&Default::default()).unwrap();
            std::fs::write(folder.join(concat!("schema-", $number, ".loro")), bytes).unwrap();
        }};
    }

    write!(schema_1, 1, song!(schema_1));

    let mut second = song!(schema_2);
    and_the_mix!(schema_2, second);
    write!(schema_2, 2, second);

    // Schema 3: a drum hit kept with its recording, and a leveled take's gain.
    let mut third = song!(schema_3);
    and_the_mix!(schema_3, third);
    third.items.get_mut("{I-KICK}").unwrap().take.volume = [(0.0, 1.0), (1.0, 0.5)]
        .into_iter()
        .map(|(at, value)| schema_3::model::GainPoint { at, value })
        .collect();
    let hit = schema_3::model::TakeMarkerState {
        source: "Media/Kick.wav".into(),
        id: "hit-1".into(),
        at: 1.5,
        name: "Kick".into(),
        hit: Some(schema_3::model::HitState {
            piece: "Kick".into(),
            origin: "approved".into(),
            peak_db: -6.0,
            confidence: 0.9,
            ..Default::default()
        }),
        ..Default::default()
    };
    third.take_markers.insert(hit.key(), hit);
    write!(schema_3, 3, third);
}
