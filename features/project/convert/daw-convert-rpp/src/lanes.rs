/// REAPER's default `FIXEDLANES` settings for a freshly comp-enabled track.
///
/// Grounded in dawfile-reaper's round-trip fixture, which captures a real
/// REAPER 7 track as `FIXEDLANES 9 0 0 0 0`: bitfield `9` (the value REAPER
/// writes when fixed lanes are turned on), and the three booleans + recording
/// behavior left at their defaults (0). See the `test_parse_complex_track`
/// fixture in `dawfile-reaper/src/types/track.rs`.
pub fn default_fixed_lanes() -> rpp::types::track::FixedLanesSettings {
    rpp::types::track::FixedLanesSettings {
        bitfield: 9,
        allow_editing: false,
        show_play_only_lane: false,
        mask_playback: false,
        recording_behavior: 0,
    }
}

/// Put a track's takes on fixed lanes: `FIXEDLANES`, `LANENAME` and
/// `LANEREC`, with one lane per name, lane 0 first (the take that plays).
///
/// Shared by every source whose takes become REAPER's comp lanes: a Pro Tools
/// track's playlists (`daw-convert-protools`) and a Logic take folder
/// (`daw-convert-logic`).
pub fn fixed_lane_settings(t: rpp::builder::TrackBuilder, lane_names: Vec<String>) -> rpp::builder::TrackBuilder {
    let lane_count = lane_names.len() as i32;
    t.fixed_lanes(default_fixed_lanes())
        .lane_names(rpp::types::track::LaneNameSettings { lane_count, lane_names })
        .lane_record(rpp::types::track::LaneRecordSettings {
            record_enabled_lane: 0,
            comping_enabled_lane: 0,
            last_comping_lane: 0,
        })
}
