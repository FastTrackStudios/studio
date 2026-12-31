//! Old Studio's tests of its DAWproject bridge
//! (`crates/studio-engine/adapters/interchange/tests/dawproject_bridge.rs`
//! at `6985ad98f`), by their names.

use std::path::Path;

use interchange::dawproject::{ChannelRole, read_project};
use mixer::Strip;
use project::{Parts, ProjectState};
use tempo_map::{TempoMap, TimeSignature};
use track::TrackId;

use super::*;

fn doc() -> ProjectState {
    let mut vox = entry(1, "Lead Vox");
    vox.strip = Strip {
        gain: 0.8,
        pan: -0.25,
        ..Strip::default()
    };
    ProjectState::from(Parts {
        tracks: vec![vox, entry(2, "Kit")],
        tempo: TempoMap::from_points(138.0, TimeSignature::new(6, 8), []),
        ..Parts::default()
    })
}

/// The file's tracks but its master.
fn own(project: &DawProject) -> Vec<&interchange::dawproject::Track> {
    let master =
        |track: &&interchange::dawproject::Track| track.channel.as_ref().is_some_and(|channel| channel.role == ChannelRole::Master);
    project.tracks.iter().filter(|track| !master(track)).collect()
}

#[test]
fn transport_crosses_both_ways() {
    let out = read(&written(&doc()));
    assert_eq!(
        (out.transport.tempo, out.transport.numerator, out.transport.denominator),
        (138.0, 6, 8)
    );
    let back = through(&doc()).project;
    assert_eq!(back.tempo.bpm, 138.0);
    assert_eq!(back.tempo.signature, TimeSignature::new(6, 8));
    assert!(back.tempo.points().is_empty());
}

#[test]
fn the_track_hierarchy_and_mixer_state_cross_both_ways() {
    let mut doc = doc();
    let out = read(&written(&doc));
    let tracks = own(&out);
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].name, "Lead Vox");
    let channel = tracks[0].channel.as_ref().expect("a channel");
    assert_eq!((channel.volume, channel.pan), (0.8, -0.25));

    // In a folder too, which the old bridge had none of.
    doc = ProjectState::from(Parts {
        tracks: doc
            .tracks
            .all()
            .iter()
            .map(|track| {
                let mut of = entry(track.id.0, &track.name);
                of.strip = doc.mixer.strip(track.id);
                of.track.parent = (track.id == TrackId(2)).then_some(TrackId(1));
                of
            })
            .collect(),
        ..Parts::default()
    });
    let back = through(&doc).project;
    let names: Vec<_> = back.tracks.all().iter().map(|track| (track.name.as_str(), track.parent)).collect();
    assert_eq!(names, [("Lead Vox", None), ("Kit", Some(TrackId(1)))]);
    let strip = back.mixer.strip(TrackId(1));
    assert_eq!((strip.gain, strip.pan), (0.8, -0.25));
}

#[test]
fn a_full_round_trip_preserves_the_modelled_set() {
    let original = doc();
    let opened = through(&original);
    assert_eq!(opened.not_carried, []);
    let back = opened.project;
    assert_eq!(back.tempo, original.tempo);
    assert_eq!(back.tracks, original.tracks);
    assert_eq!(back.mixer, original.mixer);
    assert_eq!(back.routing, original.routing);
    // And the actions are what builds it.
    let built = ProjectState::default().apply_all(&opened.actions).expect("they apply");
    assert_eq!(built, back);
}

#[test]
fn imported_entities_get_fresh_ids() {
    // The file's ids are names inside it, not anyone's identity: a song's
    // tracks are numbered as they come, whatever the file calls them.
    let mut out = read(&written(&doc()));
    for (track, name) in out.tracks.iter_mut().zip(["track-90", "track-7", "x"]) {
        track.id = name.into();
    }
    let ids: Vec<u64> = open(&out, Files::AS_NAMED)
        .project
        .tracks
        .all()
        .iter()
        .map(|track| track.id.0)
        .collect();
    assert_eq!(ids, [1, 2]);
}

#[test]
fn colour_survives_the_representation_change() {
    let mut coloured = entry(1, "Lead Vox");
    coloured.look.color = Some(0xFF8800);
    let project = ProjectState::from(Parts {
        tracks: vec![coloured],
        ..Parts::default()
    });
    assert_eq!(read(&written(&project)).tracks[0].color.as_deref(), Some("#FF8800"));
    assert_eq!(through(&project).project.mixer.look(TrackId(1)).color, Some(0xFF8800));
}

#[test]
fn an_unparseable_colour_is_dropped_rather_than_guessed() {
    let mut out = read(&written(&doc()));
    out.tracks[0].color = Some("rebeccapurple".into());
    assert_eq!(open(&out, Files::AS_NAMED).project.mixer.look(TrackId(1)).color, None);
}

#[test]
fn every_shipped_fixture_converts_without_panicking() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../import/interchange/tests/fixtures/dawproject");
    let mut seen = 0;
    for entry in std::fs::read_dir(&folder).expect("the fixtures") {
        let path = entry.expect("an entry").path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("dawproject") {
            continue;
        }
        let file = read_project(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        let opened = open(&file, Files::AS_NAMED);
        let built = ProjectState::default()
            .apply_all(&opened.actions)
            .unwrap_or_else(|why| panic!("{}: {why:?}", path.display()));
        assert_eq!(built, opened.project, "{}", path.display());
        let again = through(&opened.project).project;
        assert_eq!(again.tracks.len(), opened.project.tracks.len(), "{}", path.display());
        assert_eq!(again.items.all().len(), opened.project.items.all().len(), "{}", path.display());
        seen += 1;
    }
    assert_eq!(seen, 20, "every fixture");
}
