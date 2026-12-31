//! Each old-session fixture (written by old Studio's own writers:
//! `fixtures/writer`) opens; what it opens to compares equal, area by area,
//! with the song it was made from (`fixtures/song.rs`); opening twice gives
//! the same session; and the old folder is left byte for byte as it was.

#![allow(clippy::float_cmp, reason = "every value compared was written as it is read")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::model::*;
use crate::{Format, What};
use automation::{Mode, Target};
use comping::Choice;
use effect_chains::Owner as Chain;
use item::{FadeShape, KindValue};
use project::ProjectState;
use routing::{Destination, Tap};
use track::TrackId;

include!("../../fixtures/song.rs");

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

pub(super) fn song_folder(format: &str) -> PathBuf {
    fixtures().join(format).join("Small Song")
}

const MODEL_FORMATS: [(&str, Format); 3] = [
    ("one-file", Format::OneFile),
    ("pair", Format::Pair),
    ("pair-snapshot", Format::PairSnapshot),
];

/// Every file under `folder`, by path, with its bytes.
fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the fixture folder reads") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.insert(
                    path.strip_prefix(folder).expect("under the folder").to_path_buf(),
                    std::fs::read(&path).expect("a file reads"),
                );
            }
        }
    }
    out
}

pub(super) fn model_of(format: &str) -> crate::folder::ModelSource {
    let found = crate::find(&song_folder(format)).expect("an old session");
    match crate::folder::read(&found).expect("it reads").source {
        crate::folder::Source::Model(source) => *source,
        crate::folder::Source::Rpp(_) => panic!("{format} is a store"),
    }
}

/// The project the actions build.
pub(super) fn built(opened: &crate::Opened) -> ProjectState {
    ProjectState::default()
        .apply_all(&opened.actions)
        .expect("the actions build a project")
}

#[test]
fn each_layout_is_found_from_its_folder_and_its_files() {
    for (name, format) in MODEL_FORMATS {
        let folder = song_folder(name);
        let found = crate::find(&folder).unwrap_or_else(|| panic!("{name} is found"));
        assert_eq!(found.format, format, "{name}");
        assert_eq!(found.title(), "Small Song");
        let store = folder.join("Small Song.session");
        assert_eq!(
            crate::find(&store).map(|found| found.format),
            Some(format),
            "{name}: from its store"
        );
    }
    let styx = song_folder("styx");
    assert_eq!(crate::find(&styx).map(|found| found.format), Some(Format::Styx));
    let dir = styx.join("Small Song.session");
    assert_eq!(
        crate::find(&dir).map(|found| found.format),
        Some(Format::Styx),
        "from the Styx directory"
    );
}

#[test]
fn a_new_session_folder_is_not_an_old_one() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    std::fs::write(folder.path().join("Song.session"), "tracks ()\n").expect("text written");
    std::fs::write(folder.path().join(".session-history"), b"SQLite format 3\0").expect("a history");
    assert_eq!(crate::find(folder.path()), None);
    assert_eq!(crate::find(&folder.path().join("Song.session")), None);
    assert_eq!(crate::find(&fixtures()), None, "a folder of folders isn't one");
}

#[test]
fn the_store_reads_as_the_song_it_was_written_from() {
    for (name, _) in MODEL_FORMATS {
        let source = model_of(name);
        let state = source.model.project.master.fx.first().map(|_| ());
        assert!(state.is_some(), "{name}: the master's limiter is there");
        let comp = source.model.tracks[1].fx[1].state.clone().expect("the comp's state is named");
        assert_eq!(source.model, song(&comp), "{name}");
        assert_eq!(source.schema, Some(crate::doc::SCHEMA), "{name}");
        assert_eq!(
            source.blobs.get(&comp).map(Vec::as_slice),
            Some(COMP_STATE),
            "{name}: the comp's saved state"
        );
        assert!(source.missing_blobs.is_empty(), "{name}");
    }
}

#[test]
fn the_session_document_is_there_in_each_layout_that_has_one() {
    for (name, _) in MODEL_FORMATS {
        assert!(model_of(name).session.is_some(), "{name} has its session document");
    }
}

#[test]
fn tracks_folders_and_the_mixer_carry() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let opened = crate::open(&folder, &folder).expect("it opens");
        let project = built(&opened);
        let names: Vec<(&str, Option<TrackId>)> = project
            .tracks
            .all()
            .iter()
            .map(|track| (track.name.as_str(), track.parent))
            .collect();
        assert_eq!(
            names,
            [
                ("Drums", None),
                ("Kick", Some(TrackId(1))),
                ("Snare", Some(TrackId(1))),
                ("Bass", None),
                ("Vocal", None)
            ],
            "{name}"
        );
        let kick = project.mixer.strip(TrackId(2));
        assert_eq!((kick.gain, kick.pan), (0.5, -0.25), "{name}");
        let snare = project.mixer.strip(TrackId(3));
        assert!(snare.muted && snare.inverted && !snare.soloed, "{name}");
        let bass = project.mixer.strip(TrackId(4));
        assert!(bass.soloed && !bass.muted, "{name}");
        assert_eq!(bass.pan, 0.5, "{name}");
        assert_eq!(project.mixer.master.gain, 0.9, "{name}");
        let sends = project.routing.sends();
        assert_eq!(sends.len(), 1, "{name}");
        let send = &sends[0];
        assert_eq!(send.from, TrackId(3));
        assert!(matches!(send.to, Destination::Track { track: TrackId(4), .. }));
        assert_eq!((send.gain, send.pan, send.tap), (0.5, 0.25, Tap::PostFader));
        assert_eq!(
            project.chart.text.as_deref(),
            Some("Small Song\n\nIntro 4\nVerse 4\n"),
            "{name}: the chart"
        );
    }
}

#[test]
fn effects_carry_as_signal_chains_with_their_values_and_state() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let project = built(&crate::open(&folder, &folder).expect("it opens"));
        let kick =
            effect_chains::slots::slots_of(project.effects.chain(Chain::Track(TrackId(2))).expect("the kick's chain")).expect("slots");
        assert_eq!(kick.len(), 2, "{name}");
        assert_eq!(
            (kick[0].effect.0.as_str(), kick[0].name.as_str(), kick[0].enabled),
            ("clap:com.fasttrackstudio.eq", "FTS EQ", true)
        );
        assert_eq!((kick[0].param(0), kick[0].param(3)), (Some(0.25), Some(0.75)));
        assert_eq!(
            (kick[1].effect.0.as_str(), kick[1].enabled),
            ("clap:com.fasttrackstudio.comp", false)
        );
        assert_eq!(
            kick[1].state.as_deref().map(str::as_bytes),
            Some(COMP_STATE),
            "{name}: the comp's saved state"
        );
        let master = effect_chains::slots::slots_of(project.effects.chain(Chain::Master).expect("the master's chain")).expect("slots");
        assert_eq!(
            master.iter().map(|slot| slot.name.as_str()).collect::<Vec<_>>(),
            ["FTS Limit"],
            "{name}"
        );
    }
}

#[test]
fn automation_carries_onto_its_targets() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let project = built(&crate::open(&folder, &folder).expect("it opens"));
        let kick =
            effect_chains::slots::slots_of(project.effects.chain(Chain::Track(TrackId(2))).expect("the kick's chain")).expect("slots");
        let points = |target: Target| {
            let envelope = project
                .automation
                .envelopes()
                .iter()
                .find(|envelope| envelope.target == target.clone().into())
                .unwrap_or_else(|| panic!("{name}: an envelope on {target:?}"));
            assert_eq!(project.mode_for(&envelope.target), Mode::Read, "{name}");
            assert!(envelope.visible);
            envelope.points.iter().map(|point| (point.at, point.value)).collect::<Vec<_>>()
        };
        assert_eq!(points(Target::Volume(TrackId(2))), [(0.0, 0.5), (4.0, 1.0)]);
        assert_eq!(
            points(Target::Parameter {
                slot: kick[0].id,
                index: 3
            }),
            [(2.0, 0.75), (6.0, 0.25)]
        );
        assert_eq!(points(Target::Pan(TrackId(4))), [(0.0, 0.0), (8.0, -0.5)]);
        assert_eq!(project.automation.envelopes().len(), 3, "{name}");
    }
}

#[test]
fn items_takes_lanes_and_comps_carry() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let project = built(&crate::open(&folder, &folder).expect("it opens"));
        let items = project.items.all();
        assert_eq!(items.len(), 5, "{name}");
        let source = |item: &item::Item| match item.data.get("source") {
            Some(KindValue::Text(source)) => source.clone(),
            _ => String::new(),
        };
        let kick = items.iter().find(|item| item.track == TrackId(2)).expect("the kick's item");
        assert_eq!((kick.position, kick.length, kick.offset), (1.0, 4.0, 0.5), "{name}");
        assert_eq!(
            (kick.fade_in.seconds, kick.fade_out.seconds, kick.fade_in.shape),
            (0.01, 0.5, FadeShape::Linear)
        );
        assert_eq!(source(kick), "Media/Kick.wav");
        assert_eq!(audio_item::AudioItem::from_data(&kick.data).map(|audio| audio.gain), Some(0.8));
        assert_eq!(
            kick.stretch_markers
                .iter()
                .map(|marker| (marker.position, marker.source))
                .collect::<Vec<_>>(),
            [(0.0, 0.0), (2.0, 2.1)]
        );
        let takes = project
            .compings
            .get(project::lanes::Owner::Item(kick.id))
            .expect("the kick's takes");
        assert_eq!(
            takes.lanes().iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(),
            ["Kick", "Kick 2"],
            "{name}"
        );
        assert_eq!(takes.active(), Some(Choice::Lane(takes.lanes()[0].id)));
        assert_eq!(kick.takes.len(), 1);
        assert_eq!(kick.takes[0].data.get("source"), Some(&KindValue::Text("Media/Kick 2.wav".into())));

        let snare = items.iter().find(|item| item.track == TrackId(3)).expect("the snare's item");
        assert!(snare.muted, "{name}");

        let bass = items.iter().find(|item| item.track == TrackId(4)).expect("the bass's item");
        let notes = midi_item::MidiItem::from_data(&bass.data).expect("a MIDI item").notes;
        let notes: Vec<(i64, i64, u8, u8)> = notes
            .values()
            .map(|note| (note.start, note.length, note.pitch, note.velocity))
            .collect();
        assert_eq!(notes, [(0, 960, 40, 100), (1920, 1920, 43, 90)], "{name}");

        let lanes = project
            .compings
            .get(project::lanes::Owner::Track(TrackId(5)))
            .expect("the vocal's lanes");
        let ids: Vec<comping::LaneId> = lanes.lanes().iter().map(|lane| lane.id).collect();
        assert_eq!(
            lanes.lanes().iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(),
            ["Take 1", "Take 2"],
            "{name}"
        );
        assert_eq!(lanes.active(), Some(Choice::Lane(ids[0])));
        let comps = lanes.comps();
        assert_eq!(comps.len(), 1);
        let areas: Vec<(f64, f64, comping::LaneId)> = comps[0].areas.iter().map(|area| (area.start, area.end, area.lane)).collect();
        assert_eq!(areas, [(0.0, 2.0, ids[0]), (2.0, 4.0, ids[1])]);
        let mut vocal: Vec<(Option<comping::LaneId>, String)> = items
            .iter()
            .filter(|item| item.track == TrackId(5))
            .map(|item| (item.lane, source(item)))
            .collect();
        vocal.sort();
        assert_eq!(
            vocal,
            [
                (Some(ids[0]), "Media/Vocal 1.wav".into()),
                (Some(ids[1]), "Media/Vocal 2.wav".into())
            ],
            "{name}"
        );
    }
}

#[test]
fn tempo_markers_and_regions_carry() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let project = built(&crate::open(&folder, &folder).expect("it opens"));
        type Change = (f64, f64, Option<(u32, u32)>);
        let tempo: Vec<Change> = project
            .tempo
            .points()
            .iter()
            .map(|point| {
                (
                    point.at,
                    point.bpm,
                    point.signature.map(|meter| (meter.numerator, meter.denominator)),
                )
            })
            .collect();
        assert_eq!(tempo, [(0.0, 120.0, Some((4, 4))), (4.0, 90.0, Some((3, 4)))], "{name}");
        let markers: Vec<(f64, &str)> = project
            .marks
            .markers()
            .iter()
            .map(|marker| (marker.at, marker.name.as_str()))
            .collect();
        assert_eq!(markers, [(2.0, "Fill")], "{name}");
        let regions: Vec<(f64, f64, &str, Option<u32>)> = project
            .marks
            .regions()
            .iter()
            .map(|region| (region.start, region.end, region.name.as_str(), region.color))
            .collect();
        assert_eq!(
            regions,
            [(0.0, 4.0, "Intro", Some(0x0033_66cc)), (4.0, 8.0, "Verse", None)],
            "{name}"
        );
    }
}

#[test]
fn media_paths_are_written_from_the_new_session_folder() {
    let folder = song_folder("one-file");
    let to = fixtures().join("elsewhere").join("New Song");
    let opened = crate::open(&folder, &to).expect("it opens");
    let project = built(&opened);
    let kick = project
        .items
        .all()
        .iter()
        .find(|item| item.track == TrackId(2))
        .expect("the kick's item");
    assert_eq!(
        kick.data.get("source"),
        Some(&KindValue::Text("../../one-file/Small Song/Media/Kick.wav".into()))
    );
}

#[test]
fn opening_twice_gives_the_same_session() {
    for (name, _) in MODEL_FORMATS.iter().copied().chain([("styx", Format::Styx)]) {
        let folder = song_folder(name);
        let first = crate::open(&folder, &folder).expect("it opens");
        let second = crate::open(&folder, &folder).expect("it opens again");
        assert_eq!(first, second, "{name}");
    }
}

#[test]
fn the_old_folder_is_left_as_it_was() {
    for name in ["one-file", "pair", "pair-snapshot", "styx"] {
        let folder = song_folder(name);
        let before = contents(&folder);
        for _ in 0..2 {
            crate::open(&folder, &folder).expect("it opens");
        }
        assert_eq!(contents(&folder), before, "{name}: byte for byte, and no file more or less");
    }
}

#[test]
fn what_the_song_holds_and_the_project_cant_is_listed() {
    for (name, _) in MODEL_FORMATS {
        let folder = song_folder(name);
        let opened = crate::open(&folder, &folder).expect("it opens");
        // The session document old Studio seeded holds the project's tempo
        // and marks only: everything in the song is carried.
        assert_eq!(opened.not_carried, [], "{name}");
    }
}

/// The song with one of everything the project can't hold, opened as the
/// one-file layout would be.
#[test]
fn nothing_the_project_cant_hold_is_dropped_without_a_word() {
    let folder = song_folder("one-file");
    let found = crate::find(&folder).expect("an old session");
    let mut model = song("missing-blob");
    model.take_markers.insert(
        "Media/Kick.wav#1".into(),
        TakeMarkerState {
            source: "Media/Kick.wav".into(),
            id: "1".into(),
            at: 0.5,
            ..TakeMarkerState::default()
        },
    );
    model.project.ext.insert(
        "fts".into(),
        BTreeMap::from([
            ("key".into(), "value".into()),
            ("large".into(), "v".repeat(script_state::MOST_VALUE + 1)),
        ]),
    );
    model.tracks[0].ext.insert("FTS:kind".into(), "drums".into());
    model.tracks[0]
        .ext_sections
        .insert("tuner".into(), BTreeMap::from([("last".into(), "440".into())]));
    model.project.monitoring_fx = vec![FxState {
        plugin: "clap:com.x.y".into(),
        ..FxState::default()
    }];
    model.project.playrate = 1.5;
    model.tracks[0].fx.push(FxState {
        guid: "{FX-JS}".into(),
        plugin: "Gain".into(),
        name: "Gain".into(),
        ..FxState::default()
    });
    model.tracks[0].envelopes.insert("playrate".into(), EnvelopeState::default());
    model.tracks[0].channels = 4;
    model.tracks[3].sends.push(SendState {
        dest: "{T-GONE}".into(),
        ..SendState::default()
    });
    let kick = model.items.get_mut("{I-KICK}").expect("the kick");
    kick.fade_in = 2.5;
    kick.fade_out = 3.0;
    kick.take.volume = vec![GainPoint { at: 0.0, value: 0.5 }];
    kick.take.channel_mode = 1;
    model.items.insert(
        "{I-EMPTY}".into(),
        ItemState {
            track: "{T-BASS}".into(),
            length: 1.0,
            take: TakeState {
                source_type: "empty".into(),
                ..TakeState::default()
            },
            ..ItemState::default()
        },
    );
    let read = crate::folder::Read {
        found,
        source: crate::folder::Source::Model(Box::new(crate::folder::ModelSource {
            model,
            schema: Some(2),
            blobs: BTreeMap::new(),
            missing_blobs: vec!["missing-blob".into()],
            branches: vec!["take 2".into()],
            steps: 12,
            session: Some(crate::folder::SessionDocument {
                extensions: vec!["ignition".into()],
                ..Default::default()
            }),
        })),
    };
    let opened = crate::open_read(&read, &folder).expect("it opens");
    let said: Vec<String> = opened
        .not_carried
        .iter()
        .map(|entry| {
            serde_json::to_value(&entry.what).expect("JSON")["what"]
                .as_str()
                .expect("a kind")
                .to_owned()
        })
        .collect();
    let state = built(&opened);
    let kept: Vec<String> = state
        .script_state
        .all()
        .map(|entry| {
            format!(
                "{:?} {}/{}={}",
                entry.track.map(|track| track.0),
                entry.section,
                entry.key,
                entry.value
            )
        })
        .collect();
    assert_eq!(kept, ["None fts/key=value", "Some(1) ext/FTS:kind=drums", "Some(1) tuner/last=440"]);
    let large = crate::What::ExtState {
        sections: vec!["fts/large".into()],
    };
    assert!(
        opened.not_carried.iter().any(|entry| entry.what == large),
        "what's too large is said"
    );
    let kick = state
        .items
        .all()
        .iter()
        .find(|i| i.track == TrackId(2))
        .expect("short edit retained");
    assert_eq!((kick.fade_in.seconds, kick.fade_out.seconds), (2.5, 3.0));
    assert!(
        state
            .items
            .all()
            .iter()
            .any(|i| i.takes.iter().any(|t| t.markers.iter().any(|m| m.at == 0.5)))
    );
    assert!(!said.iter().any(|kind| kind == "take_volume" || kind == "take_markers"));
    assert!(state.automation.envelopes().iter().any(|e| matches!(
        automation::Target::from_address(&e.target),
        Some(automation::Target::TakeVolume { .. })
    ) && e.points[0].value == 0.5));
    for kind in [
        "history",
        "branches",
        "old_schema",
        "session_document",
        "ext_state",
        "monitoring_fx",
        "play_rate",
        "no_host_format",
        "state_missing",
        "envelope",
        "track_channels",
        "send_nowhere",
        "channel_mode",
        "no_audio",
    ] {
        assert!(said.iter().any(|said| said == kind), "{kind} is listed: {said:?}");
    }
}

#[test]
fn a_styx_folder_opens_as_the_reaper_project_it_was_made_from() {
    let folder = song_folder("styx");
    let opened = crate::open(&folder, &folder).expect("it opens");
    assert_eq!(opened.format, Format::Styx);
    let text = std::fs::read_to_string(fixtures().join("styx-source.RPP")).expect("the source");
    let direct = rpp_to_project::open(&rpp::parse_project_text(&text).expect("it parses"));
    assert_eq!(opened.actions, direct.actions, "paths in the song folder stay as they are from it");
    assert_eq!(opened.not_carried.len(), direct.not_carried.len());
    assert!(!opened.not_carried.iter().any(|entry| entry.what == What::StyxEdits));
}

#[test]
fn an_edited_styx_folder_says_its_edits_are_not_carried() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let from = song_folder("styx").join("Small Song.session");
    let dir = scratch.path().join("Small Song").join("Small Song.session");
    std::fs::create_dir_all(dir.join("objects")).expect("folders");
    for entry in std::fs::read_dir(from.join("objects")).expect("objects") {
        let path = entry.expect("an object").path();
        std::fs::copy(&path, dir.join("objects").join(path.file_name().expect("a name"))).expect("copied");
    }
    let manifest = std::fs::read_to_string(from.join("styx-source.session")).expect("the manifest");
    std::fs::write(dir.join("styx-source.session"), manifest.replace("edited false", "edited true")).expect("written");
    let opened = crate::open(&dir, &dir).expect("it opens");
    assert!(opened.not_carried.iter().any(|entry| entry.what == What::StyxEdits));
}

#[test]
fn every_entry_says_what_it_means() {
    let folder = song_folder("one-file");
    for entry in crate::open(&folder, &folder).expect("it opens").not_carried {
        assert!(!entry.to_string().is_empty());
        serde_json::to_string(&entry).expect("it serialises");
    }
}

/// Old Studio lifted the playing take's start offset onto the item (for
/// drawing): carried as the item's offset, it isn't something left out.
/// Old Studio's engine played a controller at the item's beat plus its
/// `at`, as it did a note: quarter notes, whatever the names said (PPQ).
#[test]
fn a_controller_stays_on_its_beat_beside_the_notes() {
    use crate::folder::Source;
    let mut read = crate::folder::read(&crate::find(&song_folder("one-file")).expect("an old session")).expect("it reads");
    let Source::Model(source) = &mut read.source else {
        panic!("a store")
    };
    let line = source.model.items.values_mut().find(|item| item.take.midi).expect("the bass line");
    line.take.midi_events.ccs = vec![CcState {
        at: 2.0,
        channel: 0,
        controller: 64,
        value: 127,
    }];
    let state = built(&crate::open_read(&read, &song_folder("one-file")).expect("it opens"));
    let bass = state
        .items
        .all()
        .iter()
        .find(|item| item.track == TrackId(4))
        .expect("the bass line");
    let midi = midi_item::MidiItem::from_data(&bass.data).expect("a MIDI item");
    let second = midi.notes.values().find(|note| note.pitch == 43).expect("the note on beat 3");
    assert_eq!(second.start, 2 * midi_item::TICKS_PER_QUARTER);
    assert_eq!(midi.events.values().map(|event| event.at).collect::<Vec<_>>(), [second.start]);
}

/// Only an item offset of its own, not its take's, is reported.
#[test]
fn an_items_start_offset_that_is_its_takes_is_not_reported() {
    use crate::{What, folder::Source};
    for (name, _) in MODEL_FORMATS {
        let found = crate::find(&song_folder(name)).expect("an old session");
        let mut read = crate::folder::read(&found).expect("it reads");
        let Source::Model(source) = &mut read.source else {
            panic!("{name} is a store")
        };
        let kick = source.model.items.get_mut("{I-KICK}").expect("the kick");
        kick.timing.start_offset = kick.take.start_offset;
        let opened = crate::open_read(&read, &song_folder(name)).expect("it opens");
        assert!(
            !opened
                .not_carried
                .iter()
                .any(|entry| matches!(entry.what, What::StartOffset { .. })),
            "{name}"
        );
        let Source::Model(source) = &mut read.source else { unreachable!() };
        source.model.items.get_mut("{I-KICK}").expect("the kick").timing.start_offset = 0.25;
        let opened = crate::open_read(&read, &song_folder(name)).expect("it opens");
        assert!(
            opened
                .not_carried
                .iter()
                .any(|entry| entry.what == What::StartOffset { seconds: 0.25 }),
            "{name}"
        );
    }
}

#[test]
fn old_builtins_and_sourceless_edits_are_visible() {
    let folder = song_folder("one-file");
    let found = crate::find(&folder).unwrap();
    let mut source = model_of("one-file");
    source.model.tracks[0].fx = vec![
        FxState {
            plugin: "FTS Guide".into(),
            name: "fts.guide:click".into(),
            enabled: true,
            ..FxState::default()
        },
        FxState {
            plugin: "FTS Comp".into(),
            name: "Comp".into(),
            enabled: false,
            ..FxState::default()
        },
    ];
    let kick = source.model.items.get_mut("{I-KICK}").unwrap();
    kick.take = TakeState {
        name: "Click source".into(),
        source_type: "unknown".into(),
        ..TakeState::default()
    };
    let opened = crate::carry::open(&found, &source, &folder);
    let p = built(&opened);
    let fx = p
        .effects
        .chains()
        .iter()
        .flat_map(|c| &c.chain.lanes)
        .flat_map(|l| &l.blocks)
        .collect::<Vec<_>>();
    assert!(fx.iter().any(|b| b.kind.processor().id == "guide" && !b.bypass));
    assert!(fx.iter().any(|b| b.kind.processor().id == "comp" && b.bypass));
    assert!(p.items.all().iter().any(|i| i.data.contains_key("missing_source")));
}
