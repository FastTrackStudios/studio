//! Conversion from AAF types to `daw_proto` types.
//!
//! Maps [`AafSession`] data to the format-agnostic protocol types used by
//! the rest of the DAW system.

use crate::aaf::types::AafSession;

/// Human-readable summary of a parsed AAF session.
pub fn session_summary(session: &AafSession) -> String {
    let audio_tracks = session
        .tracks
        .iter()
        .filter(|t| t.kind == crate::aaf::types::TrackKind::Audio)
        .count();
    let video_tracks = session
        .tracks
        .iter()
        .filter(|t| t.kind == crate::aaf::types::TrackKind::Video)
        .count();
    let total_clips: usize = session.tracks.iter().map(|t| t.clips.len()).sum();

    format!(
        "AAF session @ {}Hz: {} audio track(s), {} video track(s), {} clip(s), \
         {} marker(s), {} composition(s)",
        session.session_sample_rate,
        audio_tracks,
        video_tracks,
        total_clips,
        session.markers.len(),
        session.compositions.len(),
    )
}
