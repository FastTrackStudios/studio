//! The seam between the ports ([`crate::MidiPorts`]) and what lists and
//! opens them: the computer's own MIDI ([`crate::system`], through midir)
//! or one made in a test ([`crate::fake`]). Everything above it (ids,
//! settings, slots, queues, stamps, the sender) is the same code for both.

use midi_device::MidiDeviceError;

use crate::naming::Naming;

/// What each message that arrives is handed to, on the driver's thread.
pub(crate) type Hear = Box<dyn FnMut(&[u8]) + Send>;

/// An open input: its messages reach its [`Hear`] until it's dropped.
pub(crate) type OpenInput = Box<dyn Send>;

/// An open output, closed when it's dropped.
pub(crate) trait OpenOutput: Send {
    /// Send `message` now.
    fn send(&mut self, message: &[u8]) -> Result<(), MidiDeviceError>;
}

/// An input port that's there, to be opened.
pub(crate) trait InputPort {
    /// Open it as `client`, handing each message to `hear`.
    fn open(&self, client: &str, connection: &str, hear: Hear) -> Result<OpenInput, MidiDeviceError>;
}

/// An output port that's there, to be opened.
pub(crate) trait OutputPort {
    /// Open it as `client`.
    fn open(&self, client: &str, connection: &str) -> Result<Box<dyn OpenOutput>, MidiDeviceError>;
}

/// A port a listing found.
pub(crate) struct Found<P: ?Sized> {
    /// The driver's handle on it while it's plugged in.
    pub handle: String,
    pub naming: Naming,
    pub port: Box<P>,
}

/// The ports there now, in the driver's order.
pub(crate) struct Listing {
    pub inputs: Vec<Found<dyn InputPort>>,
    pub outputs: Vec<Found<dyn OutputPort>>,
}

/// What lists the ports.
pub(crate) trait Driver: Send + Sync {
    /// The ports there now, those our own client `client` made left out.
    fn list(&self, client: &str) -> Result<Listing, MidiDeviceError>;
}
