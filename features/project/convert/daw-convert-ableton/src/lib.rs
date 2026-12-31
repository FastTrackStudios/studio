//! An Ableton Live set (`.als`) converted to a REAPER project: tracks with
//! their mixer state and colours, audio clips (warped ones as stretch
//! markers that follow the tempo map), MIDI clips, the tempo automation and
//! the changes of time signature,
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
    Ok(set_to_rpp(&ableton::read_live_set(path)?))
}

/// What of the Live set at `path` is only followed, not carried, in the
/// converted project: a line for each of its tempo ramps.
///
/// # Errors
///
/// The set can't be read.
pub fn ableton_notes(path: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(notes(&ableton::read_live_set(path)?))
}

fn notes(set: &ableton::AbletonLiveSet) -> Vec<String> {
    let ramps = ableton::tempo::TempoMap::of(set).ramps();
    let said = |(from, to, bpm, bpm_to): (f64, f64, f64, f64)| {
        format!("the tempo ramp from {bpm:.2} to {bpm_to:.2} bpm over beats {from:.2} to {to:.2} is a step a beat")
    };
    ramps.into_iter().map(said).collect()
}

fn set_to_rpp(set: &ableton::AbletonLiveSet) -> String {
    // Live keeps every position in beats; REAPER keeps seconds. Everything
    // placed on the timeline goes through the set's tempo map.
    let map = ableton::tempo::TempoMap::of(set);

    // The tempo it starts at: its automation's, when it has any (the
    // set's own `Manual` tempo is then only where the knob was left).
    // The signature likewise.
    let changes = map.changes(set.time_signature, &set.time_signature_automation);
    let start = changes.first().and_then(|change| change.signature).unwrap_or(set.time_signature);
    let mut builder = ReaperProjectBuilder::new();
    builder = builder.tempo_with_time_sig(map.bpm_at(0.0), i32::from(start.numerator), i32::from(start.denominator));

    // Tempo automation and changes of signature, one square point per
    // change (`TempoMap::changes`): Live's step is two breakpoints at one beat, and two points at one
    // moment read as either tempo — the engine took the one a step leaves.
    if !set.tempo_automation.is_empty() || changes.len() > 1 {
        builder = builder.tempo_envelope(|env| {
            changes.iter().fold(env, |env, change| {
                let at = map.seconds_at(change.beat);
                match change.signature {
                    Some(sig) => env.point_with_time_sig(at, change.bpm, i32::from(sig.numerator), i32::from(sig.denominator)),
                    None => env.point(at, change.bpm),
                }
            })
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

    builder.build().to_rpp_string()
}

#[cfg(test)]
mod tests;
