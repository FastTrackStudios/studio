//! The computer's MIDI ports as a window knows them: what a strip whose
//! port isn't there says so by.

use dioxus::prelude::*;
use mixer::ListedPorts;
use mixer_view_model::Strip as Track;

/// The MIDI ports there are now, given by the window (it asks its engine);
/// none while nobody knows them.
#[derive(Clone, Copy, PartialEq)]
pub struct MidiPortsHere(pub Signal<Option<ListedPorts>>);

/// `strips`, each told whether its MIDI ports are here (read, so the
/// strips are drawn again when one comes or goes). As they are in a panel
/// with no window to know the ports.
pub fn use_missing_ports(strips: &mut [Track]) {
    if let Some(MidiPortsHere(listed)) = try_use_context::<MidiPortsHere>() {
        mixer_view_model::input::mark_missing(strips, listed.read().as_ref());
    }
}
