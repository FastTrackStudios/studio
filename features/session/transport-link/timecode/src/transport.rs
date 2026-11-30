//! A local stand-in for `ignition-daw`'s `transport` module: only the
//! [`TransportSource`] trait, copied as is. The song transport that holds it
//! (`SourceTransport`, on the lighting song map) was not moved.

/// Where a musical position comes from, in seconds.
///
/// The engine wants a `Bars` per frame and does not care who computed
/// it; this is the seam. A source answers three questions — where, is
/// it moving, and has it gone away — and [`SourceTransport`] does the
/// rest. `seconds()` is `None` until the source has said anything.
// r[impl song.transport.sources] - one interface for the DAW, timecode and a tap clock
// r[impl song.transport.position-per-frame] - the engine is handed a position, not a source
pub trait TransportSource: Send {
    fn seconds(&self) -> Option<f64>;
    fn is_playing(&self) -> bool;
    /// Had a position, and lost it — the timecode stopped, the port
    /// went away. The player holds rather than running free.
    fn lost(&self) -> bool;
}
