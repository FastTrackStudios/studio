//! Signal's state as one blob, the same in every host.
//!
//! The values (`SignalState`, the chain it plays, its layers, blocks and
//! macros) are the `signal` contract's; this crate names them by their old
//! names inside itself (`Preset` is `signal::Chain`, `LaneSpec`
//! `signal::Layer`, `BlockSpec` `signal::Block`) and writes and reads the
//! blob: JSON, so a preset is readable and diffable.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

pub(crate) use signal::{
    Block as BlockSpec, Chain as Preset, Layer as LaneSpec, LayerSend as SendSpec, Macro as MacroSpec, MacroMode,
    MacroTarget, MidiHit as MidiHitSpec, Phase, PhaseTrim, SignalState, StateError, Trigger as TriggerSpec,
};

/// A state as a blob, and back.
pub trait StateBlob: Sized {
    /// The blob: JSON.
    fn to_blob(&self) -> Vec<u8>;

    /// Read a blob [`to_blob`](Self::to_blob) wrote.
    ///
    /// # Errors
    ///
    /// [`StateError`] if it isn't one, or is newer than this build.
    fn from_blob(blob: &[u8]) -> Result<Self, StateError>;
}

impl StateBlob for SignalState {
    fn to_blob(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    fn from_blob(blob: &[u8]) -> Result<Self, StateError> {
        let state: Self = serde_json::from_slice(blob).map_err(|e| {
            let mut why = String::new();
            let _ = fmt::write(&mut why, format_args!("{e}"));
            StateError::Parse(why)
        })?;
        state.check_version()
    }
}
