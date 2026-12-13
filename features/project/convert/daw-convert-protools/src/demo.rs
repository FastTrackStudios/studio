use daw_convert_rpp::default_fixed_lanes;
use rpp::builder::ReaperProjectBuilder;

use crate::playlists::emit_audio_playlist;

/// Build a self-contained, synthetic Pro Tools session with one audio track
/// that has an active playlist plus two alternate playlists (3 playlists /
/// takes total), drive it through the same per-track lane wiring the importer
/// uses (`emit_audio_playlist` + `default_fixed_lanes` + lane name/record
/// settings), and return the built REAPER project in fixed-lane (comp) mode.
///
/// This is the conversion seam shared by the `dump_lanes_rpp` example and the
/// `alternate_playlists_*` tests: a `ProToolsSession` in, a
/// `rpp::ReaperProject` out. Serialize it with
/// `ReaperProject::to_rpp_string()` to get loadable .rpp text.
pub fn build_demo_playlist_project() -> rpp::ReaperProject {
    use pro_tools::{AudioFile, AudioRegion, Playlist, ProToolsSession, Track, TrackKind, TrackRegion};

    let mk_region = |index: u16, name: &str, length: u64| AudioRegion {
        name: name.to_string(),
        index,
        start_pos: 0,
        sample_offset: 0,
        length,
        audio_file_index: 0,
        source_file_uid: None,
    };
    let mk_placement = |region_index: u16, start_pos: u64| TrackRegion {
        region_index,
        start_pos,
        clip_flag_53: false,
        clip_muted: false,
        clip_color: None,
        clip_lo_ticks: 0,
        note_trim_ticks: u64::MAX,
    };

    let mut session = ProToolsSession {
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
    };
    session.audio_files.push(AudioFile {
        filename: "Take.wav".to_string(),
        index: 0,
        length: 96_000,
        source_uid: None,
    });
    // region 0 = active take, region 1/2 = alternate takes.
    session.audio_regions.push(mk_region(0, "Take-01", 48_000));
    session.audio_regions.push(mk_region(1, "Take-02", 48_000));
    session.audio_regions.push(mk_region(2, "Take-03", 48_000));

    let track = Track {
        name: "Vocal".to_string(),
        kind: TrackKind::Audio,
        index: 0,
        playlist_name: "Vocal".to_string(),
        regions: vec![mk_placement(0, 0)],
        fades: Vec::new(),
        volume_centibel: 0,
        mute: false,
        solo: false,
        solo_defeat: false,
        inactive: false,
        pan: 0,
        alternate_playlists: vec![
            Playlist {
                name: "Vocal.01".to_string(),
                regions: vec![mk_placement(1, 0)],
            },
            Playlist {
                name: "Vocal.02".to_string(),
                regions: vec![mk_placement(2, 0)],
            },
        ],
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

    let sample_rate = 48_000.0;
    let resolve = |f: &str| f.to_string();

    // Reproduce the importer's per-track lane wiring (see `import_protools`):
    // active playlist on lane 0, each alternate on lanes 1..N.
    let mut builder = ReaperProjectBuilder::new();
    builder = builder.track("Vocal", |mut t| {
        t = emit_audio_playlist(t, &track.regions, Some(0), &track, &session, sample_rate, &resolve);
        for (i, pl) in track.alternate_playlists.iter().enumerate() {
            t = emit_audio_playlist(t, &pl.regions, Some(i as i32 + 1), &track, &session, sample_rate, &resolve);
        }
        let lane_count = track.playlist_count() as i32;
        let mut lane_names = vec![track.playlist_name.clone()];
        for pl in &track.alternate_playlists {
            lane_names.push(pl.name.clone());
        }
        t.fixed_lanes(default_fixed_lanes())
            .lane_names(rpp::types::track::LaneNameSettings { lane_count, lane_names })
            .lane_record(rpp::types::track::LaneRecordSettings {
                record_enabled_lane: 0,
                comping_enabled_lane: 0,
                last_comping_lane: 0,
            })
    });

    builder.build()
}
