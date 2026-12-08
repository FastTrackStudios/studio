//! The notes a song sounds, for the chart derived from its MIDI
//! (`chart_reader::Heard`): what the song's chords are made of.
//!
//! Every note of every MIDI item that's ordinary music (no role: not the
//! guide's click, count or cues, not the chart's own item), on a track
//! that isn't muted and isn't drums (a track in a Drums, Percussion or
//! Process folder, or named so: a kit's notes stacked would read as
//! chords), and not on MIDI channel 10, General MIDI's drums. Each note
//! where the item plays it, in the project's beats, inside the item.

use item::Item;
use midi_item::{MidiItem, TICKS_PER_QUARTER};
use project::ProjectState;
use time::Seconds;
use track::TrackId;

/// Folders whose notes are drums.
const DRUMS: [&str; 3] = ["drums", "percussion", "process"];
/// MIDI channel 10, 0-based.
const DRUM_CHANNEL: u8 = 9;

/// Whether `track`, or a folder it's in, is a kit's.
fn drums(state: &ProjectState, track: TrackId) -> bool {
    let mut at = state.tracks.get(track);
    while let Some(t) = at {
        if DRUMS.iter().any(|d| t.name.trim().eq_ignore_ascii_case(d)) {
            return true;
        }
        at = t.parent.and_then(|parent| state.tracks.get(parent));
    }
    false
}

fn notes_of(state: &ProjectState, item: &Item, content: &MidiItem) -> Vec<chart_reader::Heard> {
    let start = state.tempo.beats_at(Seconds(item.position)).0;
    let end = state.tempo.beats_at(Seconds(item.position + item.length)).0;
    let ticks = TICKS_PER_QUARTER as f64;
    content
        .notes
        .values()
        .filter(|n| !n.muted && n.channel != DRUM_CHANNEL)
        .map(|n| (start + n.start as f64 / ticks, (start + n.end() as f64 / ticks).min(end), n))
        .filter(|(from, to, _)| from < to)
        .map(|(from, to, n)| chart_reader::Heard {
            start: from,
            end: to,
            pitch: n.pitch,
            velocity: n.velocity,
        })
        .collect()
}

/// The notes `state` sounds, as above.
pub fn heard(state: &ProjectState) -> Vec<chart_reader::Heard> {
    state
        .items
        .all()
        .iter()
        .filter(|item| midi_conventions::Role::of(&item.data).is_none())
        .filter(|item| !state.mixer.strip(item.track).muted && !drums(state, item.track))
        .filter_map(|item| MidiItem::of(item).map(|content| notes_of(state, item, &content)))
        .flatten()
        .collect()
}
