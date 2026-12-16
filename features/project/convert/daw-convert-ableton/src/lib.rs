//! An Ableton Live set (`.als`) converted to a REAPER project: tracks with
//! their mixer state and colours, audio clips (warped ones as stretch
//! markers that follow the tempo map), MIDI clips, the tempo automation,
//! locators as markers, and the built-in devices REAPER has a stock plug-in
//! for. Moved unchanged from `project-conversion`.

mod colour;
mod devices;
mod tracks;
mod warp;

use rpp::RppSerialize;
use rpp::builder::ReaperProjectBuilder;

use crate::tracks::{apply_common_track_props, build_audio_track, build_midi_track};

pub use warp::keeps_pitch;

/// A Live set at `path` as REAPER `.rpp` text.
pub fn ableton_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let set = ableton::read_live_set(path)?;

    // Live keeps every position in beats; REAPER keeps seconds. Everything
    // placed on the timeline goes through the set's tempo map.
    let map = ableton::tempo::TempoMap::of(&set);

    // The tempo it starts at: its automation's, when it has any (the
    // set's own `Manual` tempo is then only where the knob was left).
    let mut builder = ReaperProjectBuilder::new();
    builder = builder.tempo_with_time_sig(
        map.bpm_at(0.0),
        set.time_signature.numerator as i32,
        set.time_signature.denominator as i32,
    );

    // Tempo automation, one square point per change (`TempoMap::steps`):
    // Live's step is two breakpoints at one beat, and two points at one
    // moment read as either tempo — the engine took the one a step leaves.
    if !set.tempo_automation.is_empty() {
        builder = builder.tempo_envelope(|env| {
            map.steps()
                .into_iter()
                .fold(env, |env, (beat, bpm)| env.point(map.seconds_at(beat), bpm))
        });
    }

    // Markers (locators)
    for (i, loc) in set.locators.iter().enumerate() {
        builder = builder.marker(i as i32 + 1, map.seconds_at(loc.time), &loc.name);
    }

    // Audio tracks
    for track in &set.audio_tracks {
        builder = builder.track(&track.common.effective_name, |t| build_audio_track(t, track, &map));
    }

    // MIDI tracks
    for track in &set.midi_tracks {
        builder = builder.track(&track.common.effective_name, |t| build_midi_track(t, track, &map));
    }

    // Return tracks → REAPER tracks
    for track in &set.return_tracks {
        let name = format!("[Return] {}", track.common.effective_name);
        builder = builder.track(&name, |t| apply_common_track_props(t, &track.common));
    }

    // Group tracks → REAPER folder tracks
    for track in &set.group_tracks {
        let name = format!("[Group] {}", track.common.effective_name);
        builder = builder.track(&name, |t| apply_common_track_props(t, &track.common).folder_start());
    }

    let project = builder.build();
    Ok(project.to_rpp_string())
}

#[cfg(test)]
mod tests;
