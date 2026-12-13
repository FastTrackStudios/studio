//! The open song's tempo is the transport's, and its own click silences
//! the metronome.
//!
//! The metronome clicks on the project's tempo map (`Mix::follow`), but the
//! transport's own `bpm` is what tempo-synced delays, modulation, MIDI clock
//! and plug-ins read. A song opened (by hand, from a setlist, switched to)
//! or its tempo edited sets the transport's tempo to the song's opening one.
//! A song with a click of its own (a Click track, or the click as MIDI)
//! turns the metronome off, so two clicks never play at once; one without
//! turns it back on only if it was the song's click that turned it off.

use std::sync::{Mutex, PoisonError};

use project::ProjectState;
use transport::{MAX_BPM, MIN_BPM, Transport as _, TransportAction};
use transport_engine::TransportController;

/// What the last song asked of the transport.
#[derive(Default)]
struct Asked {
    bpm: Option<f64>,
    /// Whether the song had its own click, and whether that turned the
    /// metronome off.
    click: Option<bool>,
    silenced: bool,
}

/// Follows the open song for the transport.
pub(crate) struct SongTransport {
    transport: TransportController,
    asked: Mutex<Asked>,
}

impl SongTransport {
    pub(crate) fn new(transport: TransportController) -> SongTransport {
        SongTransport { transport, asked: Mutex::new(Asked::default()) }
    }

    /// The project changed: its tempo and its click, told to the transport
    /// only when they changed.
    pub(crate) fn follow(&self, project: &ProjectState) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let bpm = opening_bpm(project);
        if asked.bpm != Some(bpm) {
            asked.bpm = Some(bpm);
            if let Err(why) = self.transport.execute(TransportAction::SetTempo { bpm }) {
                tracing::warn!(%why, bpm, "the song's tempo isn't the transport's");
            }
        }
        let click = has_its_own_click(project);
        if asked.click != Some(click) {
            asked.click = Some(click);
            let on = match (click, asked.silenced) {
                (true, _) if self.transport.sent().metronome => Some(false),
                (false, true) => Some(true),
                _ => None,
            };
            if let Some(on) = on {
                asked.silenced = !on;
                if let Err(why) = self.transport.execute(TransportAction::SetMetronome { on }) {
                    tracing::warn!(%why, on, "the metronome wasn't set for the song's click");
                }
            }
        }
    }
}

/// The song's tempo at its start, in the transport's range.
fn opening_bpm(project: &ProjectState) -> f64 {
    project.tempo.tempo_at(time::Seconds(0.0)).clamp(MIN_BPM, MAX_BPM)
}

/// Whether the song plays a click of its own: the click as MIDI
/// (`midi_conventions::Role::Click`), or a track named for the click with
/// something on it.
pub(crate) fn has_its_own_click(project: &ProjectState) -> bool {
    project.tracks.all().iter().any(|track| {
        let mut items = project.items.on(track.id);
        let named = track.name.to_lowercase().contains("click");
        if named {
            return items.next().is_some();
        }
        items.any(|item| item.kind == midi_item::KIND && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Click))
    })
}
