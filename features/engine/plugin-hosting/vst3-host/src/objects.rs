//! What a VST3 host must give its plug-ins: the host application (its
//! name), a component handler (the controller's own edits and restarts),
//! and a stream (state in and out). And a class id as text, both ways.

use std::{
    cell::RefCell,
    ffi::c_void,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use parameters::{Normalized, ParameterId};
use plugin_host::ParameterChange;
use vst3::{
    Class,
    Steinberg::{
        IBStream, IBStreamTrait, IBStream_::IStreamSeekMode_, TUID,
        Vst::{IComponentHandler, IComponentHandlerTrait, IHostApplication, IHostApplicationTrait, ParamID, ParamValue, RestartFlags_, String128},
        int32, int64, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, tresult,
    },
};

/// A class id as written after `vst3:`: its four words in hex, in the
/// order `uid(a, b, c, d)` gives them (the bytes differ on Windows).
pub fn class_id_text(id: &TUID) -> String {
    let bytes: [u8; 16] = id.map(|byte| byte as u8);
    let words: [u32; 4] = if cfg!(target_os = "windows") {
        let half = |at: usize| u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        [
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            (half(4) << 16) | half(6),
            u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        ]
    } else {
        [0, 4, 8, 12].map(|at| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]))
    };
    words.iter().map(|word| format!("{word:08X}")).collect()
}

/// The class id `text` names, if it's 32 hex digits.
pub fn class_id_of(text: &str) -> Option<TUID> {
    let text = text.trim();
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    let word = |at: usize| u32::from_str_radix(&text[at..at + 8], 16).ok();
    Some(vst3::uid(word(0)?, word(8)?, word(16)?, word(24)?))
}

/// The host, as a plug-in asks for it.
pub struct HostApplication;

impl Class for HostApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: the plug-in's out-parameter, 128 characters.
        let name = unsafe { &mut *name };
        for (to, from) in name.iter_mut().zip("Studio".encode_utf16().chain([0])) {
            *to = from as _;
        }
        kResultOk
    }

    unsafe fn createInstance(&self, _: *mut TUID, _: *mut TUID, made: *mut *mut c_void) -> tresult {
        // Messages and attribute lists aren't made for plug-ins yet: their
        // halves talk through the host only when both are in its reach.
        if !made.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *made = std::ptr::null_mut() };
        }
        kNotImplemented
    }
}

/// What the controller tells the host: its own edits (a person at its
/// editor), and that it must be restarted or its latency changed.
#[derive(Default)]
pub struct Told {
    pub changes: Mutex<Vec<ParameterChange>>,
    pub latency_changed: AtomicBool,
}

/// The component handler, telling [`Told`].
pub struct ComponentHandler(pub Arc<Told>);

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl ComponentHandler {
    fn tell(&self, change: ParameterChange) -> tresult {
        self.0.changes.lock().unwrap_or_else(PoisonError::into_inner).push(change);
        kResultOk
    }
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.tell(ParameterChange::Begin {
            parameter: ParameterId::Number(id),
        })
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.tell(ParameterChange::Value {
            parameter: ParameterId::Number(id),
            value: Normalized::new(value),
        })
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.tell(ParameterChange::End {
            parameter: ParameterId::Number(id),
        })
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        if flags & RestartFlags_::kLatencyChanged as int32 != 0 {
            self.0.latency_changed.store(true, Ordering::Release);
        }
        kResultOk
    }
}

/// Bytes a plug-in writes its state into or reads it from.
#[derive(Default)]
pub struct Stream {
    bytes: RefCell<Vec<u8>>,
    at: RefCell<usize>,
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl Stream {
    /// A stream to read `bytes` from.
    pub fn of(bytes: &[u8]) -> Stream {
        Stream {
            bytes: RefCell::new(bytes.to_vec()),
            at: RefCell::new(0),
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes.into_inner()
    }

    /// What's been written, copied.
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.borrow().clone()
    }

    /// Back to the start, to be read again.
    pub fn rewind(&self) {
        *self.at.borrow_mut() = 0;
    }
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, wanted: int32, read: *mut int32) -> tresult {
        let (bytes, mut at) = (self.bytes.borrow(), self.at.borrow_mut());
        let count = usize::try_from(wanted).unwrap_or(0).min(bytes.len().saturating_sub(*at));
        // SAFETY: the plug-in's buffer holds `wanted` bytes; `count` is no more.
        unsafe { std::ptr::copy_nonoverlapping(bytes[*at..].as_ptr(), buffer.cast::<u8>(), count) };
        *at += count;
        if !read.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *read = count as int32 };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, count: int32, written: *mut int32) -> tresult {
        let Ok(count) = usize::try_from(count) else { return kInvalidArgument };
        let (mut bytes, mut at) = (self.bytes.borrow_mut(), self.at.borrow_mut());
        // SAFETY: the plug-in's buffer holds `count` bytes.
        let from = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), count) };
        let end = *at + count;
        if bytes.len() < end {
            bytes.resize(end, 0);
        }
        bytes[*at..end].copy_from_slice(from);
        *at = end;
        if !written.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *written = count as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, position: int64, mode: int32, result: *mut int64) -> tresult {
        let len = self.bytes.borrow().len() as i64;
        let mut at = self.at.borrow_mut();
        let from = match mode as u32 {
            m if m == IStreamSeekMode_::kIBSeekSet as u32 => 0,
            m if m == IStreamSeekMode_::kIBSeekCur as u32 => *at as i64,
            m if m == IStreamSeekMode_::kIBSeekEnd as u32 => len,
            _ => return kInvalidArgument,
        };
        let Some(to) = from.checked_add(position).filter(|to| *to >= 0) else { return kResultFalse };
        *at = to as usize;
        if !result.is_null() {
            // SAFETY: the plug-in's out-parameter.
            unsafe { *result = to };
        }
        kResultOk
    }

    unsafe fn tell(&self, position: *mut int64) -> tresult {
        if position.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plug-in's out-parameter.
        unsafe { *position = *self.at.borrow() as int64 };
        kResultOk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_id_reads_back_as_itself() {
        let id = vst3::uid(0x46545356, 0x33474149, 0x4E44454C, 0x41590001);
        assert_eq!(class_id_text(&id), "46545356334741494E44454C41590001");
        assert_eq!(class_id_of("46545356334741494e44454c41590001"), Some(id));
        assert_eq!(class_id_of("not an id"), None);
    }

    #[test]
    fn a_stream_keeps_what_was_written_and_reads_it_back() {
        let stream = Stream::default();
        let mut bytes = *b"state bytes";
        let mut moved = 0;
        // SAFETY: our own buffer and outs.
        unsafe { stream.write(bytes.as_mut_ptr().cast(), 11, &mut moved) };
        assert_eq!(moved, 11);
        stream.rewind();
        let mut back = [0u8; 20];
        // SAFETY: our own buffer and outs; more asked than there is.
        unsafe { stream.read(back.as_mut_ptr().cast(), 20, &mut moved) };
        assert_eq!((moved, &back[..11]), (11, &b"state bytes"[..]));
        let mut at = 0;
        // SAFETY: our own outs.
        unsafe { stream.seek(-5, IStreamSeekMode_::kIBSeekEnd as int32, &mut at) };
        assert_eq!(at, 6);
        assert_eq!(stream.into_bytes(), b"state bytes");
    }
}
