//! Conversion from Ableton types to `daw_proto` types.
//!
//! Maps `AbletonLiveSet` data to the format-agnostic protocol types
//! used by the rest of the DAW system.

use crate::types::AbletonLiveSet;

/// Summary of a parsed live set, suitable for display.
pub fn set_summary(set: &AbletonLiveSet) -> String {
    format!(
        "Ableton Live {} set @ {:.1} BPM ({}/{}): {} audio tracks, {} MIDI tracks, \
         {} return tracks, {} group tracks, {} locators",
        set.version,
        set.tempo,
        set.time_signature.numerator,
        set.time_signature.denominator,
        set.audio_tracks.len(),
        set.midi_tracks.len(),
        set.return_tracks.len(),
        set.group_tracks.len(),
        set.locators.len(),
    )
}
