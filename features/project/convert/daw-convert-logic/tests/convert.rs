//! Logic bundles converted and read back through `rpp`'s parser.
//!
//! The bundles are sessions from LogicProFormatWriter (see the `logic` crate's
//! `NOTICE`): their `ProjectData` and the two plists the reader needs, without
//! media (a file that is not there is named where Logic would have kept it).
//! Expected numbers are worked out from the sessions' own tempo maps:
//! 120 bpm for the first 3,840 ticks, then 90.

use daw_convert_logic::{logic_to_rpp, logic_to_rpp_with_audio_base};
use rpp::{ReaperProject, parse_rpp_file};

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}.logicx", env!("CARGO_MANIFEST_DIR"))
}

fn read_back(text: &str) -> ReaperProject {
    let parsed = parse_rpp_file(text).unwrap_or_else(|e| panic!("the converted text does not parse: {e}"));
    ReaperProject::from_rpp_project(&parsed).unwrap_or_else(|e| panic!("the converted text does not decode: {e}"))
}

fn convert(name: &str) -> ReaperProject {
    let text = logic_to_rpp(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(text.starts_with("<REAPER_PROJECT"), "{name}: not an RPP");
    read_back(&text)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn tracks_come_out_in_the_arrange_order_under_their_names_with_their_mixer_state() {
    let text = logic_to_rpp(&fixture("tempo_meter_audio")).expect("converts");
    // The names are written as Logic shows them. (`rpp`'s typed reader takes an all-digit name for a
    // number and drops the zero, so the names are read from the text.)
    let names: Vec<_> = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix("NAME "))
        .filter(|n| n.starts_with("04"))
        .collect();
    assert_eq!(names, ["047", "048", "049"]);
    let p = read_back(&text);
    assert_eq!(p.tracks.len(), 3);
    for t in &p.tracks {
        let vp = t.volpan.as_ref().expect("volume and pan");
        assert_eq!((vp.volume, vp.pan), (1.0, 0.0), "{}: Logic's default fader and centre pan", t.name);
    }
}

#[test]
fn audio_regions_are_items_at_the_seconds_the_tempo_map_gives_with_the_files_lengths() {
    let p = convert("tempo_meter_audio");
    // Ticks 0, 7680 and 15360: 120 bpm up to tick 3840, 90 after it.
    let want = [
        (0.0, 0.5, "sine_a.wav"),
        (2.0 + 4.0 * 60.0 / 90.0, 1.5, "sine_b.wav"),
        (2.0 + 12.0 * 60.0 / 90.0, 3.0, "sine_c.wav"),
    ];
    for (track, (position, length, file)) in p.tracks.iter().zip(want) {
        assert_eq!(track.items.len(), 1, "{}", track.name);
        let item = &track.items[0];
        assert!(close(item.position, position), "{file}: position {} vs {position}", item.position);
        assert!(close(item.length, length), "{file}: length {} vs {length}", item.length);
        let source = item.takes[0].source.as_ref().expect("a source");
        assert!(
            source.file_path.ends_with(&format!("Media/Audio Files/{file}")),
            "{}",
            source.file_path
        );
    }
}

#[test]
fn the_tempo_and_the_time_signature_changes_are_the_projects_tempo_envelope() {
    let p = convert("tempo_meter_audio");
    assert_eq!(p.properties.tempo.map(|t| (t.0, t.1, t.2)), Some((120.0, 4, 4)));
    let envelope = p.tempo_envelope.expect("a tempo envelope");
    let points: Vec<_> = envelope
        .points
        .iter()
        .map(|pt| (pt.position, pt.tempo, pt.time_signature_encoded))
        .collect();
    // 3/4 is 65536 * 4 + 3; 4/4 is 65536 * 4 + 4.
    assert_eq!(points, [(0.0, 120.0, Some(65536 * 4 + 4)), (2.0, 90.0, Some(65536 * 4 + 3))]);
}

#[test]
fn markers_are_markers_at_their_seconds() {
    let p = convert("tempo_meter_audio");
    let got: Vec<_> = p.markers_regions.markers.iter().map(|m| (m.name.as_str(), m.position)).collect();
    assert_eq!(got.len(), 3);
    assert_eq!(got[0], ("INTRO", 0.0));
    assert_eq!(got[1].0, "VERSE");
    assert!(close(got[1].1, 2.0));
    assert_eq!(got[2].0, "CHORUS");
    assert!(close(got[2].1, 2.0 + 4.0 * 60.0 / 90.0));
}

#[test]
fn an_audio_base_names_every_file_under_it() {
    let text = logic_to_rpp_with_audio_base(&fixture("tempo_meter_audio"), "/Volumes/studio/Session").expect("converts");
    let p = read_back(&text);
    let paths: Vec<_> = p
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .filter_map(|i| i.takes[0].source.as_ref())
        .map(|s| s.file_path.as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "/Volumes/studio/Session/sine_a.wav",
            "/Volumes/studio/Session/sine_b.wav",
            "/Volumes/studio/Session/sine_c.wav"
        ]
    );
}

#[test]
fn a_take_folder_becomes_fixed_lanes_with_the_playing_comp_on_lane_zero() {
    let p = convert("take_folder_comps");
    let track = &p.tracks[0];
    let lanes = track.lane_names.as_ref().expect("lane names");
    assert_eq!(lanes.lane_names, ["Best", "Comp B", "take1", "Lead Two", "take3"]);
    assert!(track.fixed_lanes.is_some());

    // Three comp sections, one section of comp B, three takes: seven items.
    assert_eq!(track.items.len(), 7);
    let mut lane0: Vec<_> = track.items.iter().filter(|i| i.lane == Some(0)).collect();
    lane0.sort_by(|a, b| a.position.total_cmp(&b.position));
    // The folder starts at bar 3 (tick 7680, 4.0 s at 120 bpm); the comp's sections are a bar, a bar and two bars.
    let got: Vec<_> = lane0.iter().map(|i| (i.position, i.length, i.slip_offset)).collect();
    assert_eq!(got, [(4.0, 2.0, 0.0), (6.0, 2.0, 2.0), (8.0, 4.0, 4.0)]);
    let files: Vec<_> = lane0
        .iter()
        .map(|i| {
            i.takes[0]
                .source
                .as_ref()
                .map(|s| s.file_path.rsplit('/').next().unwrap_or("").to_owned())
        })
        .collect();
    assert_eq!(
        files,
        [
            Some("take1.wav".to_owned()),
            Some("take2.wav".to_owned()),
            Some("take3.wav".to_owned())
        ]
    );
}

#[test]
fn midi_regions_are_midi_items_with_their_notes() {
    let p = convert("midi_notes");
    let items: Vec<_> = p.tracks.iter().flat_map(|t| &t.items).collect();
    assert_eq!(items.len(), 1, "the other two tracks' regions have no notes");
    let item = items[0];
    // Notes end at tick 2880 (1920 + 960): three quarter notes, 1.5 s at 120 bpm.
    assert!(
        close(item.position, 0.0) && close(item.length, 1.5),
        "{} {}",
        item.position,
        item.length
    );
    let source = item.takes[0].source.as_ref().expect("a source");
    assert_eq!(format!("{:?}", source.source_type), "Midi");
    let midi = source.midi_data.as_ref().expect("parsed MIDI");
    assert_eq!(midi.ticks_per_qn, 960);
}

#[test]
fn a_tracks_fader_and_pan_are_carried_and_its_plugins_are_listed_in_its_notes() {
    use daw_convert_logic::model_to_rpp;
    use logic::model::SessionModel;
    use logic::timeline::Timeline;
    use logic::tracks::{Plugin, Strip, StripKind, Track};

    let plugin = |slot: u16, name: &str, unit: Option<[&str; 3]>, preset: &str| Plugin {
        strip: 3,
        slot,
        name: name.to_owned(),
        native: unit.is_none(),
        audio_unit: unit.map(|u| u.map(str::to_owned)),
        preset: preset.to_owned(),
    };
    let track = Track {
        number: 1,
        name: "Bass".to_owned(),
        strip: Some(Strip {
            kind: StripKind::Audio,
            name: "Audio 1".to_owned(),
            ordinal: 0,
            slot: 3,
            fader: 45,
            pan: 0,
        }),
        plugins: vec![
            plugin(0, "Channel EQ", None, ""),
            plugin(1, "AmpliTube 5", Some(["aumu", "AT5s", "IKMM"]), "Clean.aupreset"),
        ],
        color_index: 0,
    };
    let model = SessionModel {
        sample_rate: Some(48_000),
        timeline: Timeline::default(),
        tracks: vec![track],
        audio_regions: vec![],
        midi_regions: vec![],
        take_folders: vec![],
    };
    let text = model_to_rpp(&model, &|name, _| name.to_owned()).expect("converts");

    let p = read_back(&text);
    let vp = p.tracks[0].volpan.as_ref().expect("volume and pan");
    assert_eq!(
        (vp.volume, vp.pan),
        (0.25, -1.0),
        "half of unity's position is a quarter of its gain; pan 0 is hard left"
    );

    let tree = rpp::read_rpp_chunk(&text).expect("a chunk tree");
    let notes = tree
        .find_first_chunk_by_name("TRACK")
        .and_then(|t| t.find_first_chunk_by_name("NOTES"))
        .expect("the track's notes");
    assert_eq!(
        notes.get_text_notes(),
        "Plug-ins in Logic (not converted):\n1. Channel EQ (Logic)\n2. AmpliTube 5 (Audio Unit aumu/AT5s/IKMM), preset Clean.aupreset"
    );
}
