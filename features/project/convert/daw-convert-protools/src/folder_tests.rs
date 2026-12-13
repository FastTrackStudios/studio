use crate::playlists::emit_audio_playlist;
use crate::protools_to_rpp;
use rpp::RppSerialize;
use rpp::builder::ReaperProjectBuilder;

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/protools/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// Extract the (NAME, ISBUS) sequence from RPP track blocks in order.
fn track_isbus(rpp: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_isbus: Option<String> = None;
    for line in rpp.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("NAME ") {
            if let Some(n) = cur_name.take() {
                out.push((n, cur_isbus.take()));
            }
            cur_name = Some(rest.trim_matches('"').to_string());
            cur_isbus = None;
        } else if let Some(rest) = t.strip_prefix("ISBUS ") {
            cur_isbus = Some(rest.to_string());
        }
    }
    if let Some(n) = cur_name.take() {
        out.push((n, cur_isbus.take()));
    }
    out
}

/// Authored: FolderA{ChildA1, ChildA2{GrandA2a, GrandA2b}}, SiblingB.
/// Expect FolderA + ChildA2 open folders, GrandA2b closes 2 levels.
#[test]
fn nested_folder_round_trip_emits_isbus() {
    let rpp = protools_to_rpp(&fixture("folder-nesting.ptx")).expect("convert");
    let seq = track_isbus(&rpp);
    let get = |n: &str| seq.iter().find(|(name, _)| name == n).map(|(_, i)| i.clone());
    assert_eq!(get("FolderA"), Some(Some("1 1".to_string())));
    assert_eq!(get("ChildA1"), Some(None));
    assert_eq!(get("ChildA2"), Some(Some("1 1".to_string())));
    assert_eq!(get("GrandA2a"), Some(None));
    assert_eq!(get("GrandA2b"), Some(Some("2 -2".to_string())));
    assert_eq!(get("SiblingB"), Some(None));
}

/// Authored: two independent sibling folders F1{leafA,leafB} F2{leafC,leafD}
/// plus a top-level leaf. Each folder closes one level on its last child.
// ── Pro Tools alternate playlists → REAPER fixed lanes ──────────────────
use pro_tools::{AudioFile, AudioRegion, Playlist, ProToolsSession, Track, TrackKind, TrackRegion};

/// Build a minimal PT audio region referencing audio-file index 0.
fn mk_region(index: u16, name: &str, length: u64) -> AudioRegion {
    AudioRegion {
        name: name.to_string(),
        index,
        start_pos: 0,
        sample_offset: 0,
        length,
        audio_file_index: 0,
        source_file_uid: None,
    }
}

fn mk_placement(region_index: u16, start_pos: u64) -> TrackRegion {
    TrackRegion {
        region_index,
        start_pos,
        clip_flag_53: false,
        clip_muted: false,
        clip_color: None,
        clip_lo_ticks: 0,
        note_trim_ticks: u64::MAX,
    }
}

/// A bare PT audio track with no alternate playlists.
fn mk_track(name: &str, regions: Vec<TrackRegion>) -> Track {
    Track {
        name: name.to_string(),
        kind: TrackKind::Audio,
        index: 0,
        playlist_name: name.to_string(),
        regions,
        fades: Vec::new(),
        volume_centibel: 0,
        mute: false,
        solo: false,
        solo_defeat: false,
        inactive: false,
        pan: 0,
        alternate_playlists: Vec::new(),
        output: String::new(),
        color_byte: 0,
        height_px: 0,
        volume_automation: Vec::new(),
        mute_automation: Vec::new(),
        pan_automation: Vec::new(),
        is_folder: false,
        folder_depth: 0,
        display_order: 0,
        comment: String::new(),
        is_master: false,
    }
}

fn empty_session() -> ProToolsSession {
    ProToolsSession {
        version: 12,
        session_sample_rate: 48000,
        bpm: 120.0,
        tempo_events: Vec::new(),
        meter_events: Vec::new(),
        markers: Vec::new(),
        audio_files: Vec::new(),
        audio_regions: Vec::new(),
        audio_tracks: Vec::new(),
        midi_regions: Vec::new(),
        midi_tracks: Vec::new(),
        plugins: Vec::new(),
        io_channels: Vec::new(),
        routing_entries: Vec::new(),
        edit_groups: Vec::new(),
        stem_mappings: Vec::new(),
        internal_tracks: Vec::new(),
        plugin_states: Vec::new(),
    }
}

// ── PT MIDI comp playlists → REAPER fixed lanes (synthetic, no fixture) ──
//
// No bundled PT fixture carries MIDI alternate playlists (verified by
// scanning every `.ptx`/`.ptf` in `dawfile-protools/tests/fixtures`: zero
// MIDI tracks have a non-empty `alternate_playlists`). So the MIDI lane path
// is exercised the same in-process way the audio synthetic test uses: build
// a fixed-lane REAPER project from an in-memory MIDI `ProToolsSession` by
// driving the SAME importer seam (`emit_midi_playlist` +
// `apply_fixed_lane_settings`, mirroring the `Src::Midi` arm in
// `import_protools`), then assert on the emitted RPP.

use pro_tools::{MidiEvent, MidiRegion};

/// A single-note MIDI region. `clip_lo_ticks = 0` / `note_trim_ticks =
/// u64::MAX` on the referencing placement keep the note (see `mk_placement`).
fn mk_midi_region(index: u16, name: &str, note: u8) -> MidiRegion {
    MidiRegion {
        name: name.to_string(),
        index,
        start_pos: 0,
        sample_offset: 0,
        length: 96_000,
        clip_start_ticks: 0,
        clip_src_ticks: 0,
        clip_len_ticks: 0,
        take_offset_ticks: 0,
        events: vec![MidiEvent {
            position: 0,
            duration: 480,
            note,
            velocity: 96,
        }],
    }
}

/// Build a MIDI `ProToolsSession` with one MIDI track that has an active
/// playlist plus `alternates` alternate playlists (one single-note region
/// each). `alternates == 0` → single-playlist track (no lanes expected).
fn build_midi_session(alternates: usize) -> ProToolsSession {
    let midi_regions: Vec<MidiRegion> = (0..=alternates)
        .map(|i| mk_midi_region(i as u16, &format!("Keys.{i:02}"), 60 + i as u8))
        .collect();

    let alternate_playlists: Vec<Playlist> = (0..alternates)
        .map(|i| Playlist {
            name: format!("Keys.{:02}", i + 1),
            // Alternate k references MIDI region k+1.
            regions: vec![mk_placement(i as u16 + 1, 48_000 * (i as u64 + 1))],
        })
        .collect();

    let track = Track {
        name: "Keys".to_string(),
        kind: TrackKind::Midi,
        index: 0,
        playlist_name: "Keys".to_string(),
        // Active playlist references MIDI region 0.
        regions: vec![mk_placement(0, 0)],
        fades: Vec::new(),
        volume_centibel: 0,
        mute: false,
        solo: false,
        solo_defeat: false,
        inactive: false,
        pan: 0,
        alternate_playlists,
        output: String::new(),
        color_byte: 0,
        height_px: 0,
        volume_automation: Vec::new(),
        mute_automation: Vec::new(),
        pan_automation: Vec::new(),
        is_folder: false,
        folder_depth: 0,
        display_order: 0,
        comment: String::new(),
        is_master: false,
    };

    let mut session = empty_session();
    session.midi_regions = midi_regions;
    session.midi_tracks = vec![track];
    session
}

/// Drive a synthetic MIDI session through the importer's per-track lane
/// wiring (the same `emit_midi_playlist` + `apply_fixed_lane_settings`
/// sequence the `Src::Midi` arm of `import_protools` uses) and serialize.
fn build_midi_lane_rpp(session: &ProToolsSession) -> String {
    let track = &session.midi_tracks[0];
    let sample_rate = 48_000.0;
    let has_lanes = track.has_alternate_playlists();
    let active_lane = if has_lanes { Some(0) } else { None };

    let mut builder = ReaperProjectBuilder::new();
    builder = builder.track(&track.name, |mut t| {
        t = crate::playlists::emit_midi_playlist(t, &track.regions, active_lane, session, sample_rate);
        if has_lanes {
            for (i, pl) in track.alternate_playlists.iter().enumerate() {
                t = crate::playlists::emit_midi_playlist(t, &pl.regions, Some(i as i32 + 1), session, sample_rate);
            }
            t = crate::playlists::apply_fixed_lane_settings(t, track);
        }
        t
    });
    builder.build().to_rpp_string()
}

fn count_line(rpp: &str, token: &str) -> usize {
    rpp.lines().filter(|l| l.trim_start().starts_with(token)).count()
}

/// The fixed lane each item sits on, read out of the emitted RPP.
///
/// There is no per-item `LANE` token in REAPER's format — a fixed-lanes
/// track divides its height evenly and each item states its slice as
/// `YPOS <y> <height> <mode>`, so the lane is `y / height`. This is the
/// same derivation `Item::from_block` performs on read.
fn item_lanes(rpp: &str) -> Vec<i32> {
    rpp.lines()
        .filter_map(|l| l.trim_start().strip_prefix("YPOS "))
        .filter_map(|rest| {
            let mut f = rest.split_whitespace();
            let y: f64 = f.next()?.parse().ok()?;
            let height: f64 = f.next()?.parse().ok()?;
            (height > 1e-9).then(|| (y / height).round() as i32)
        })
        .collect()
}

/// A MIDI track with an active playlist + 2 alternates becomes a fixed-lane
/// REAPER track: FIXEDLANES/LANENAME present, items on lanes 0/1/2, and the
/// item sources are MIDI (`<SOURCE MIDI`), not audio.
#[test]
fn midi_alternate_playlists_become_fixed_lanes() {
    let session = build_midi_session(2);
    let rpp = build_midi_lane_rpp(&session);

    assert!(count_line(&rpp, "FIXEDLANES") > 0, "expected FIXEDLANES");
    assert!(count_line(&rpp, "LANENAME ") > 0, "expected LANENAME");
    // Per-item lane assignments: active on lane 0, alternates on 1 and 2.
    let mut lanes = item_lanes(&rpp);
    lanes.sort_unstable();
    assert_eq!(
        lanes,
        vec![0, 1, 2],
        "expected the active playlist on lane 0 and the alternates on 1 \
         and 2:\n{rpp}"
    );
    // Items must be MIDI, not audio.
    assert!(rpp.contains("<SOURCE MIDI"), "expected MIDI item sources:\n{rpp}");
    assert!(!rpp.contains("<SOURCE WAVE"), "MIDI comp track must not emit audio sources:\n{rpp}");
}

/// Negative control: a single-playlist MIDI track (no alternates) is NOT
/// converted into fixed lanes.
#[test]
fn midi_single_playlist_has_no_fixed_lanes() {
    let session = build_midi_session(0);
    let rpp = build_midi_lane_rpp(&session);

    assert_eq!(
        count_line(&rpp, "FIXEDLANES"),
        0,
        "single-playlist MIDI track must not emit FIXEDLANES:\n{rpp}"
    );
    assert_eq!(
        count_line(&rpp, "LANENAME "),
        0,
        "single-playlist MIDI track must not emit LANENAME:\n{rpp}"
    );
    // It must still emit its one MIDI item.
    assert!(rpp.contains("<SOURCE MIDI"), "expected one MIDI item:\n{rpp}");
}

#[test]
fn alternate_playlists_become_fixed_lanes() {
    // Same 3-playlist synthetic session the example/round-trip test use.
    let project = crate::build_demo_playlist_project();

    // Domain-level assertions on the built track.
    let rtrack = &project.tracks[0];
    assert!(rtrack.fixed_lanes.is_some(), "multi-playlist track must enter fixed-lane mode");
    let names = rtrack.lane_names.as_ref().expect("lane names should be populated");
    assert_eq!(names.lane_count, 3);
    assert_eq!(
        names.lane_names,
        vec!["Vocal".to_string(), "Vocal.01".to_string(), "Vocal.02".to_string()]
    );
    assert_eq!(rtrack.lane_record.as_ref().map(|r| r.comping_enabled_lane), Some(0));

    // One item per playlist, distributed across lanes 0, 1, 2.
    let mut lanes: Vec<i32> = rtrack
        .items
        .iter()
        .map(|it| it.lane.expect("each item should carry a lane index"))
        .collect();
    lanes.sort_unstable();
    assert_eq!(lanes, vec![0, 1, 2]);

    // And it survives serialization: FIXEDLANES on the track, and each
    // item's lane as the `YPOS` slice REAPER reads it back from.
    let rpp = project.to_rpp_string();
    assert!(rpp.contains("FIXEDLANES"), "RPP must carry FIXEDLANES token");
    let mut emitted = item_lanes(&rpp);
    emitted.sort_unstable();
    assert_eq!(
        emitted,
        vec![0, 1, 2],
        "every item's lane must reach the RPP as YPOS geometry:\n{rpp}"
    );
}

/// Strongest verification short of a real PT fixture: serialize the
/// synthetic 3-playlist project to raw .rpp TEXT, assert on the exact
/// REAPER tokens, then re-parse that text back into REAPER domain types
/// and confirm the fixed-lane structure survives a full round-trip
/// (i.e. REAPER would load it).
#[test]
fn alternate_playlists_serialize_to_valid_rpp() {
    use rpp::io::parse_project_text;

    let project = crate::build_demo_playlist_project();
    let rpp = project.to_rpp_string();

    // ── Raw RPP text assertions ────────────────────────────────────────
    // Exactly one FIXEDLANES line on the (single) comp track.
    let fixedlanes: Vec<&str> = rpp.lines().map(str::trim).filter(|l| l.starts_with("FIXEDLANES ")).collect();
    assert_eq!(fixedlanes.len(), 1, "expected exactly one FIXEDLANES line, got {fixedlanes:?}");

    // Exactly one LANENAME line, listing all three playlist names. REAPER
    // format: `LANENAME "name0" "name1" "name2"` (names only, no count).
    let lanename: Vec<&str> = rpp.lines().map(str::trim).filter(|l| l.starts_with("LANENAME ")).collect();
    assert_eq!(lanename.len(), 1, "expected exactly one LANENAME line, got {lanename:?}");
    let ln = lanename[0];
    for name in ["Vocal", "Vocal.01", "Vocal.02"] {
        assert!(
            ln.contains(&format!("\"{name}\"")),
            "LANENAME line must list playlist {name:?}: {ln}"
        );
    }

    // Exactly one LANEREC line.
    let lanerec: Vec<&str> = rpp.lines().map(str::trim).filter(|l| l.starts_with("LANEREC ")).collect();
    assert_eq!(lanerec.len(), 1, "expected exactly one LANEREC line, got {lanerec:?}");

    // One item per playlist per lane. The lane is not a token of its own:
    // three lanes means each item states `YPOS <lane/3> 0.333… 2`, and
    // REAPER divides that back out on read.
    let mut lanes = item_lanes(&rpp);
    lanes.sort_unstable();
    assert_eq!(
        lanes,
        vec![0, 1, 2],
        "expected exactly one item on each of lanes 0, 1 and 2:\n{rpp}"
    );

    // ── Re-parse the emitted RPP back into REAPER domain types ──────────
    // This proves the .rpp we emit is structurally valid and round-trips.
    let reparsed = parse_project_text(&rpp).expect("emitted RPP must re-parse cleanly into REAPER domain types");

    let rtrack = reparsed
        .tracks
        .iter()
        .find(|t| t.fixed_lanes.is_some())
        .expect("re-parsed project must contain a fixed-lane track");

    assert!(rtrack.fixed_lanes.is_some(), "re-parsed track must still be in fixed-lane mode");
    let names = rtrack.lane_names.as_ref().expect("re-parsed track must carry lane names");
    assert_eq!(
        names.lane_names,
        vec!["Vocal".to_string(), "Vocal.01".to_string(), "Vocal.02".to_string(),],
        "re-parsed lane names must match the three playlists"
    );
    assert!(rtrack.lane_record.is_some(), "re-parsed track must carry lane-record settings");

    // Each re-parsed item carries its expected lane index (0, 1, 2).
    let mut lanes: Vec<i32> = rtrack
        .items
        .iter()
        .map(|it| it.lane.expect("re-parsed item must carry a lane index"))
        .collect();
    lanes.sort_unstable();
    assert_eq!(lanes, vec![0, 1, 2], "re-parsed items must land on lanes 0, 1, 2");
}

#[test]
fn single_playlist_track_has_no_lanes() {
    // A track with no alternate playlists must produce lane=None items and
    // no FIXEDLANES (no regression for the common case).
    let mut session = empty_session();
    session.audio_files.push(AudioFile {
        filename: "Take.wav".to_string(),
        index: 0,
        length: 48_000,
        source_uid: None,
    });
    session.audio_regions.push(mk_region(0, "Take-01", 48_000));

    let track = mk_track("Gtr", vec![mk_placement(0, 0)]);
    let resolve = |f: &str| f.to_string();

    let mut builder = ReaperProjectBuilder::new();
    builder = builder.track("Gtr", |t| {
        // has_lanes == false → active_lane None, no FIXEDLANES setters.
        emit_audio_playlist(t, &track.regions, None, &track, &session, 48_000.0, &resolve)
    });
    let project = builder.build();
    let rtrack = &project.tracks[0];
    assert!(rtrack.fixed_lanes.is_none());
    assert!(rtrack.lane_names.is_none());
    assert_eq!(rtrack.items.len(), 1);
    assert_eq!(rtrack.items[0].lane, None);
}

#[test]
fn sibling_folders_round_trip_emits_isbus() {
    let rpp = protools_to_rpp(&fixture("folder-siblings.ptx")).expect("convert");
    let seq = track_isbus(&rpp);
    let get = |n: &str| seq.iter().find(|(name, _)| name == n).map(|(_, i)| i.clone());
    assert_eq!(get("F1"), Some(Some("1 1".to_string())));
    assert_eq!(get("leafA"), Some(None));
    assert_eq!(get("leafB"), Some(Some("2 -1".to_string())));
    assert_eq!(get("F2"), Some(Some("1 1".to_string())));
    assert_eq!(get("leafC"), Some(None));
    assert_eq!(get("leafD"), Some(Some("2 -1".to_string())));
    assert_eq!(get("leafTop"), Some(None));
}
