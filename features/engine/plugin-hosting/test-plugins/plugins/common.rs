//! What the test plug-ins share: a value read on both threads, an editor
//! that opens no window, and the state format (a tag and the values).

use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use clack_extensions::gui::{GuiConfiguration, GuiSize, Window};
use clack_plugin::{
    prelude::PluginError,
    stream::{InputStream, OutputStream},
};

/// An `f64` read and written from either thread.
pub struct Shared(AtomicU64);

impl Shared {
    pub fn new(value: f64) -> Shared {
        Shared(AtomicU64::new(value.to_bits()))
    }

    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn set(&self, value: f64) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// An editor that draws nothing: the test plug-ins must never draw on the
/// machine's display. It takes a host's window to be put in, or a floating
/// one of its own, says it was made and shown, and holds a fixed size; a
/// host's editor path runs end to end.
#[derive(Default)]
pub struct Editor {
    pub made: AtomicBool,
    pub shown: AtomicBool,
}

impl Editor {
    pub fn is_api_supported(_configuration: GuiConfiguration) -> bool {
        true
    }

    pub fn create(&self) -> Result<(), PluginError> {
        if self.made.swap(true, Ordering::AcqRel) {
            return Err(PluginError::Message("already made"));
        }
        Ok(())
    }

    pub fn destroy(&self) {
        self.made.store(false, Ordering::Release);
        self.shown.store(false, Ordering::Release);
    }

    pub fn size() -> GuiSize {
        GuiSize { width: 320, height: 200 }
    }

    /// Put in the host's window: nothing is drawn in it.
    pub fn set_parent(_window: Window) -> Result<(), PluginError> {
        Ok(())
    }

    /// Shown: whether it was hidden before.
    pub fn show(&self) -> Result<bool, PluginError> {
        if !self.made.load(Ordering::Acquire) {
            return Err(PluginError::Message("not made"));
        }
        Ok(!self.shown.swap(true, Ordering::AcqRel))
    }

    pub fn hide(&self) -> Result<(), PluginError> {
        self.shown.store(false, Ordering::Release);
        Ok(())
    }
}

/// A state: `tag`, then each value as little-endian `f64` bits.
pub fn save(output: &mut OutputStream, tag: &[u8; 4], values: &[f64]) -> Result<(), PluginError> {
    output.write_all(tag)?;
    for value in values {
        output.write_all(&value.to_le_bytes())?;
    }
    Ok(())
}

/// The values of a state [`save`] wrote with `tag`; refused otherwise.
pub fn load<const N: usize>(input: &mut InputStream, tag: &[u8; 4]) -> Result<[f64; N], PluginError> {
    let mut read = [0; 4];
    input.read_exact(&mut read)?;
    if &read != tag {
        return Err(PluginError::Message("not this plug-in's state"));
    }
    let mut values = [0.0; N];
    for value in &mut values {
        let mut bytes = [0; 8];
        input.read_exact(&mut bytes)?;
        *value = f64::from_le_bytes(bytes);
    }
    Ok(values)
}
