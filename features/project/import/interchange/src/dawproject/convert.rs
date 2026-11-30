//! Conversion from DawProject types to `daw_proto` types.
//!
//! Declares format capability support and provides summary utilities.

use crate::dawproject::types::DawProject;

/// Summary of a parsed DawProject, suitable for display.
pub fn project_summary(project: &DawProject) -> String {
    let app = project
        .application
        .as_ref()
        .map(|a| format!("{} {}", a.name, a.version))
        .unwrap_or_else(|| "unknown application".to_string());

    let title = project.metadata.as_ref().and_then(|m| m.title.as_deref()).unwrap_or("untitled");

    let track_count = count_tracks(&project.tracks);

    format!(
        "DawProject v{} from {}: \"{title}\" @ {:.1} BPM ({}/{}), {} tracks",
        project.version, app, project.transport.tempo, project.transport.numerator, project.transport.denominator, track_count,
    )
}

fn count_tracks(tracks: &[crate::dawproject::types::Track]) -> usize {
    tracks.iter().fold(0, |acc, t| acc + 1 + count_tracks(&t.children))
}
