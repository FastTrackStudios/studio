//! `com.fasttrackstudio.timeline-notes.draft/1`, the plug-in's half
//! (`docs/specs/clap-timeline-notes.md`).
//!
//! - **`init`** (main thread): the host, kept.
//! - **Activation** (main thread): ask the host for the extension; read
//!   the whole timeline if it has one; claim its playback, so what still
//!   arrives as events is live.
//! - **`changed`** (main thread, the host's call): read again. The read
//!   becomes the sampler's [`TrackDocument`] ([`document_of`]); a thread of
//!   its own annotates it into a schedule, which the audio thread adopts at
//!   a block boundary. Nothing here runs on, or waits for, the audio thread.
//!
//! A host without it: no document; everything plays live, on the patch's
//! live version.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use clap_extensions::timeline::{Control, Tempo, TempoShape};
use clap_extensions::timeline_notes::{
    HostTimelineNotesClient, NotesTimeline, PluginTimelineNotes, PluginTimelineNotesLookup, ReadRange, seconds_at,
};
use nice_plug::wrapper::clap::{clap_extension_state, clap_host, clap_plugin};
use sampler_bank::{DocCc, DocNote, TempoPoint, TrackDocument};

use crate::plugin::{Shared, SignalClap};

/// The round-robin seed of a document read from the host: fixed, so a
/// track plays the same take every time, from any start.
pub const SEED: u64 = 0x5167_A15A_3D0C_0001;

/// A ramp is played as steps this long (QN), each with the tempo that
/// makes it last exactly what the ramp's integral says: every step's
/// boundary lands on the host's own seconds.
const RAMP_STEP_QN: f64 = 1.0 / 64.0;

/// The tempo map as the sampler's document takes it: steps. A step's
/// tempo is its span over the host's seconds for it, so the document's
/// QN→seconds agrees with the host's at every point, ramps included.
fn steps_of(tempo: &[Tempo]) -> Vec<TempoPoint> {
    let mut out = Vec::new();
    for (i, point) in tempo.iter().enumerate() {
        match (point.shape, tempo.get(i + 1)) {
            (TempoShape::Ramp, Some(next)) if next.qn > point.qn => {
                let mut qn = point.qn;
                while qn < next.qn - 1e-12 {
                    let to = (qn + RAMP_STEP_QN).min(next.qn);
                    let seconds = seconds_at(tempo, to) - seconds_at(tempo, qn);
                    out.push(TempoPoint {
                        qn,
                        bpm: 60.0 * (to - qn) / seconds,
                    });
                    qn = to;
                }
            }
            _ => out.push(TempoPoint {
                qn: point.qn,
                bpm: point.bpm,
            }),
        }
    }
    out
}

/// The timeline's program changes, `(qn, program)` on any channel: where
/// the rig switches patch.
#[must_use]
pub fn programs_of(timeline: &NotesTimeline) -> Vec<(f64, u8)> {
    timeline
        .ctrls
        .iter()
        .filter_map(|c| match c.control {
            Control::Program(program) => Some((c.qn, program)),
            Control::Cc { .. } | Control::PitchBend(_) | Control::ChannelPressure(_) | Control::PolyPressure { .. } => None,
        })
        .collect()
}

/// The typed articulations of a timeline read's notes (version 2), by the
/// document's note index (the same order as the read's).
#[must_use]
pub fn typed_of(timeline: &NotesTimeline) -> Vec<crate::articulation::Typed> {
    timeline
        .notes
        .iter()
        .enumerate()
        .filter_map(|(note, n)| {
            let name = timeline.articulations.get(usize::from(n.articulation?))?;
            Some(crate::articulation::Typed { note, name: name.clone() })
        })
        .collect()
}

/// The sampler's document of a timeline read: its notes (channel = line),
/// its CCs (articulation switches among them: CC58, UACC), the tempo map
/// as steps. Pitch bend, pressure, programs and note expressions aren't
/// played by the sampler yet and are left out.
#[must_use]
pub fn document_of(timeline: &NotesTimeline, seed: u64) -> TrackDocument {
    TrackDocument {
        version: timeline.revision,
        seed,
        notes: timeline
            .notes
            .iter()
            .map(|n| DocNote {
                start_qn: n.start_qn,
                end_qn: n.end_qn,
                chan: n.channel,
                pitch: n.key,
                vel: n.velocity,
            })
            .collect(),
        ccs: timeline
            .ctrls
            .iter()
            .filter_map(|c| match c.control {
                Control::Cc { controller, value } => Some(DocCc {
                    qn: c.qn,
                    chan: c.channel,
                    cc: controller,
                    val: value,
                }),
                Control::PitchBend(_) | Control::ChannelPressure(_) | Control::PolyPressure { .. } | Control::Program(_) => None,
            })
            .collect(),
        tempo: steps_of(&timeline.tempo),
        auto_divisi: false,
    }
}

/// The host's half of CLAP's `clap.state` (`clap/ext/state.h`).
#[repr(C)]
struct HostState {
    mark_dirty: Option<unsafe extern "C" fn(*const clap_host)>,
}

impl Shared {
    /// What the project saves of this plug-in changed (main thread): a host
    /// not told closes the project without asking, the change gone.
    pub(crate) fn tell_state_changed(&self) {
        let host = self.host();
        if host.is_null() {
            return;
        }
        // SAFETY: the host's own pointer, valid while the plug-in is, on its
        // main thread; `clap.state` is this struct of one function in every
        // CLAP 1.x.
        unsafe {
            let Some(extension) = (*host).get_extension else { return };
            let state = extension(host, c"clap.state".as_ptr()).cast::<HostState>();
            if let Some(mark_dirty) = state.as_ref().and_then(|state| state.mark_dirty) {
                mark_dirty(host);
            }
        }
    }

    /// Activation (main thread): find the host's side, read, claim.
    pub(crate) fn activate_timeline(self: &Arc<Self>) {
        let host = self.host();
        // SAFETY: the host's own pointer, on its main thread (activate).
        let client = (!host.is_null()).then(|| unsafe { HostTimelineNotesClient::query(host) }).flatten();
        self.set_client(client);
        self.status.version.store(client.map_or(0, |c| c.version()), Ordering::Relaxed);
        let Some(client) = client else {
            tracing::info!(timeline.offered = false, "no timeline-notes.draft/1: everything plays live");
            return;
        };
        tracing::info!(
            timeline.offered = true,
            timeline.revision = client.revision(),
            "timeline-notes.draft/1 offered"
        );
        self.read_timeline();
    }

    /// Read the whole timeline if it moved since the last read, hand it to
    /// the annotator, and claim its playback. Main thread.
    pub(crate) fn read_timeline(self: &Arc<Self>) {
        let Some(client) = self.client() else { return };
        let revision = client.revision();
        if revision == 0 {
            self.clear_document();
            return;
        }
        if revision == self.read_revision() {
            return;
        }
        let read = match client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)) {
            Ok(read) => read,
            Err(e) => {
                tracing::warn!(timeline.revision = revision, error = %e, "timeline-notes.draft/1: no read");
                return;
            }
        };
        self.set_read_revision(read.revision);
        self.status.revision.store(read.revision, Ordering::Relaxed);
        self.status
            .notes
            .store(u32::try_from(read.notes.len()).unwrap_or(u32::MAX), Ordering::Relaxed);
        let notes = read.notes.len();
        let document = document_of(&read, SEED);
        let typed = typed_of(&read);
        let programs = programs_of(&read);
        let to = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("signal-clap-annotate".into())
            .spawn(move || to.set_document(crate::plugin::Read { document, typed, programs }));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no annotator thread");
        }
        if !self.claimed() {
            self.set_claimed(client.set_playback_claimed(true));
        }
        self.status.claimed.store(self.claimed(), Ordering::Relaxed);
        tracing::info!(
            timeline.revision = read.revision,
            timeline.notes = notes,
            timeline.claimed = self.claimed(),
            "timeline read"
        );
    }

    /// Give the playback back (deactivation). Main thread.
    pub(crate) fn release_timeline(&self) {
        if self.claimed()
            && let Some(client) = self.client()
        {
            self.set_claimed(false);
            // The host keeps sending the timeline's events either way.
            let _ = client.set_playback_claimed(false);
        }
    }
}

impl PluginTimelineNotes for Shared {
    /// The host's word that the timeline changed: read it again (the range
    /// is a hint; the sampler re-annotates the whole document, which is
    /// what makes any start the same render).
    fn changed(&self, revision: u64, from_qn: f64, to_qn: f64) {
        tracing::debug!(timeline.revision = revision, from_qn, to_qn, "timeline changed");
        if let Some(shared) = self.myself() {
            shared.read_timeline();
        }
    }
}

/// Finds the plug-in's [`Shared`] from the `clap_plugin` the host calls.
pub struct Lookup;

impl PluginTimelineNotesLookup for Lookup {
    unsafe fn lookup(plugin: *const clap_plugin) -> Option<Arc<dyn PluginTimelineNotes>> {
        // SAFETY: the host's call, with nice-plug's `clap_plugin` for us.
        let state = unsafe { clap_extension_state::<SignalClap>(plugin) }?;
        state.downcast::<Shared>().ok().map(|s| s as Arc<dyn PluginTimelineNotes>)
    }
}
