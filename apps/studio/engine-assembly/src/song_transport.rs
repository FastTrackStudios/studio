//! The open song's tempo and meter are the transport's, and its own click
//! silences the metronome.
//!
//! The metronome clicks on the project's tempo map (`Mix::follow`), but the
//! transport's own `bpm` is what tempo-synced delays, modulation, MIDI clock
//! and plug-ins read. A song opened (by hand, from a setlist, switched to)
//! or its tempo edited sets the transport's tempo to the song's opening one,
//! and its meter to the song's opening time signature (what plug-ins read);
//! its tempo changes are followed on from there
//! (`TransportController::follow`), so all of them go through them.
//! A song with a click of its own (a Click track, or the click as MIDI)
//! turns the metronome off, so two clicks never play at once; one without
//! turns it back on only if it was the song's click that turned it off.

use std::sync::{Mutex, PoisonError};

use project::ProjectState;
use transport::{MAX_BPM, MIN_BPM, Meter, Transport as _, TransportAction};
use transport_engine::TransportController;

/// What the last song asked of the transport.
#[derive(Default)]
struct Asked {
    bpm: Option<f64>,
    meter: Option<Meter>,
    /// Whether the song had its own click, and whether that turned the
    /// metronome off.
    click: Option<bool>,
    silenced: bool,
    /// The next song is open while this one plays out: nothing is told
    /// until it lands ([`SongTransport::land`]).
    waits: bool,
    /// Another song is coming in: its tempo and meter are the transport's
    /// even when they're the last song's, one set by hand since going.
    another: bool,
}

/// Follows the open song for the transport.
pub(crate) struct SongTransport {
    transport: TransportController,
    asked: Mutex<Asked>,
}

impl SongTransport {
    pub(crate) fn new(transport: TransportController) -> SongTransport {
        SongTransport {
            transport,
            asked: Mutex::new(Asked::default()),
        }
    }

    /// The song that plays keeps its tempo, meter and click while the next
    /// one is opened.
    pub(crate) fn wait(&self) {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).waits = true;
    }

    /// Another song is being opened (or won't be, after all).
    pub(crate) fn opens(&self, another: bool) {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).another = another;
    }

    /// The next song comes in, `project`: its tempo, meter and click.
    pub(crate) fn land(&self, project: &ProjectState) {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).waits = false;
        self.follow(project);
    }

    /// A clock may have changed the transport without changing the song.
    pub(crate) fn resume(&self, project: &ProjectState) {
        self.opens(true);
        self.follow(project);
    }

    /// The project changed: its tempo and its click, told to the transport
    /// only when they changed.
    #[tracing::instrument(skip_all, name = "song_transport.follow")]
    pub(crate) fn follow(&self, project: &ProjectState) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if asked.waits {
            return;
        }
        self.transport.follow(&project.tempo);
        let sent = std::mem::take(&mut asked.another).then(|| self.transport.sent());
        let bpm = opening_bpm(project);
        if asked.bpm != Some(bpm) || sent.as_ref().is_some_and(|sent| sent.bpm != bpm) {
            asked.bpm = Some(bpm);
            if let Err(why) = self.transport.execute(TransportAction::SetTempo { bpm }) {
                tracing::warn!(%why, bpm, "the song's tempo isn't the transport's");
            }
        }
        let meter = opening_meter(project);
        if asked.meter != Some(meter) || sent.as_ref().is_some_and(|sent| sent.meter != meter) {
            asked.meter = Some(meter);
            if let Err(why) = self.transport.execute(TransportAction::SetMeter {
                numerator: meter.numerator,
                denominator: meter.denominator,
            }) {
                tracing::warn!(%why, ?meter, "the song's meter isn't the transport's");
            }
        }
        let click = chart_playback::has_its_own_click(project);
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

/// The song's time signature at its start, or 4/4 when it's one the
/// transport can't take.
fn opening_meter(project: &ProjectState) -> Meter {
    let signature = project.tempo.signature_at(time::Seconds(0.0));
    let meter = Meter {
        numerator: u16::try_from(signature.numerator).unwrap_or(0),
        denominator: u16::try_from(signature.denominator).unwrap_or(0),
    };
    if meter.is_playable() { meter } else { Meter::COMMON }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two songs at one tempo, the first sped up by hand: the second plays
    /// at its own.
    #[test]
    fn a_tempo_set_by_hand_ends_with_its_song() {
        let (transport, _processor) =
            transport_engine::transport(transport::TransportState::new(time::SampleRate::constant(48_000), 120.0));
        let song = SongTransport::new(transport.clone());
        let project = ProjectState::default();
        song.follow(&project);
        let own = transport.sent().bpm;
        transport.execute(TransportAction::SetTempo { bpm: own + 6.0 }).unwrap();
        song.follow(&project);
        assert_eq!(transport.sent().bpm, own + 6.0, "an edit leaves it");
        song.opens(true);
        song.follow(&project);
        assert_eq!(transport.sent().bpm, own);
    }
}
