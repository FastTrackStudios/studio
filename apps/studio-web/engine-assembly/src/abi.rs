//! The worklet's way in: plain functions over the module's memory.
//!
//! The worklet's scope has `WebAssembly` and little else (no `fetch`, no
//! `TextDecoder` in every browser), so there are no bindings: the page
//! writes bytes into the engine's inbox ([`inbox`]) and calls a function
//! that reads them; what comes back is a pointer into the module's memory
//! (samples) or bytes left in the outbox ([`outbox`], [`outbox_len`]).
//! Everything runs on the worklet's one thread; the engine lives in a
//! thread-local.
//!
//! The protocol (`web/engine/js/engine-processor.js` speaks it):
//! - `start(rate)` once;
//! - `describe(channels, frames, source_rate)`, the media's id in the inbox;
//! - `forget()`, the media's id in the inbox;
//! - `land(chunk)`, the inbox holding the id's length (u32), the id, padding
//!   to 4 bytes, then the chunk's interleaved `f32` samples;
//! - `command()`, the inbox holding a [`Command`](crate::Command) as JSON;
//!   0 if it ran, 1 if refused (the refusal as JSON in the outbox);
//! - `wants_instruments()`: the instruments its tracks play that aren't in,
//!   as JSON `["name", …]` in the outbox;
//! - `instrument()`, the inbox holding the name's length (u32), the name,
//!   then the `.signalpack`'s bytes; 0 if it's played, 1 if not (why, as
//!   JSON in the outbox);
//! - `clock_at(frame)` before the first block: the context's frame;
//! - `render(frames)`, then `left()` and `right()`: where the block's
//!   samples are;
//! - `wants()`: the chunks to fetch, as JSON `[["id", chunk], …]` in the
//!   outbox; `report()`: a [`Report`](crate::Report) as JSON in the outbox.

use std::cell::RefCell;

use crate::WebEngine;
use ::media;

thread_local! {
    static ENGINE: RefCell<Option<WebEngine>> = const { RefCell::new(None) };
    static INBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn with<R>(work: impl FnOnce(&mut WebEngine) -> R) -> Option<R> {
    ENGINE.with_borrow_mut(|engine| engine.as_mut().map(work))
}

fn reply(bytes: Vec<u8>) -> u32 {
    let len = bytes.len() as u32;
    OUTBOX.set(bytes);
    len
}

/// Make room for `len` bytes from the page: where to write them.
#[unsafe(no_mangle)]
pub extern "C" fn inbox(len: u32) -> *mut u8 {
    INBOX.with_borrow_mut(|inbox| {
        inbox.resize(len as usize, 0);
        inbox.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn outbox() -> *const u8 {
    OUTBOX.with_borrow(|outbox| outbox.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn outbox_len() -> u32 {
    OUTBOX.with_borrow(|outbox| outbox.len() as u32)
}

/// Start the engine at `rate` Hz. 0 if it started.
#[unsafe(no_mangle)]
pub extern "C" fn start(rate: u32) -> u32 {
    match WebEngine::new(rate) {
        Ok(engine) => {
            ENGINE.set(Some(engine));
            0
        }
        Err(why) => reply(why.to_string().into_bytes()).max(1),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn describe(channels: u32, frames: f64, source_rate: u32) {
    let id = media::MediaId(INBOX.with_borrow(|inbox| String::from_utf8_lossy(inbox).into_owned()));
    // Refused as the project's next change is, which says why.
    let _ = with(|engine| engine.describe(id, channels as u16, frames as u64, source_rate));
}

/// Let go of the media the inbox names, and all of it that landed.
#[unsafe(no_mangle)]
pub extern "C" fn forget() {
    let id = media::MediaId(INBOX.with_borrow(|inbox| String::from_utf8_lossy(inbox).into_owned()));
    with(|engine| engine.media.forget(&id));
}

#[unsafe(no_mangle)]
pub extern "C" fn land(chunk: u32) {
    let parsed = INBOX.with_borrow(|inbox| {
        let len = u32::from_le_bytes(inbox.get(..4)?.try_into().ok()?) as usize;
        let id = String::from_utf8_lossy(inbox.get(4..4 + len)?).into_owned();
        let from = (4 + len).div_ceil(4) * 4;
        let samples: Box<[f32]> = inbox
            .get(from..)?
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect();
        Some((id, samples))
    });
    if let Some((id, samples)) = parsed {
        with(|engine| engine.media.land(&media::MediaId(id), u64::from(chunk), samples));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn command() -> u32 {
    let json = INBOX.with_borrow(|inbox| String::from_utf8_lossy(inbox).into_owned());
    match with(|engine| engine.command_json(&json)) {
        Some(Ok(())) => 0,
        Some(Err(refused)) => {
            reply(serde_json::to_vec(&refused).unwrap_or_default());
            1
        }
        None => 1,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn wants_instruments() -> u32 {
    let wanted = with(|engine| serde_json::to_vec(&engine.instruments_wanted()).unwrap_or_default());
    reply(wanted.unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn instrument() -> u32 {
    // Taken, not copied: a pack is tens of megabytes.
    let mut inbox = INBOX.take();
    let name = inbox
        .first_chunk()
        .map(|len| 4 + u32::from_le_bytes(*len) as usize)
        .and_then(|end| Some((end, String::from_utf8_lossy(inbox.get(4..end)?).into_owned())));
    let Some((end, name)) = name else { return 1 };
    inbox.drain(..end);
    match with(|engine| engine.install_instrument(&name, inbox)) {
        Some(Ok(())) => 0,
        Some(Err(refused)) => {
            reply(serde_json::to_vec(&refused).unwrap_or_default());
            1
        }
        None => 1,
    }
}

/// Start the engine's clock at the audio context's `frame` (before its
/// first block), so a ping stamped with the context's time is in it.
#[unsafe(no_mangle)]
pub extern "C" fn clock_at(frame: f64) {
    with(|engine| engine.start_clock_at(frame as u64));
}

#[unsafe(no_mangle)]
pub extern "C" fn render(frames: u32) {
    with(|engine| engine.render(frames));
}

#[unsafe(no_mangle)]
pub extern "C" fn left() -> *const f32 {
    with(|engine| engine.left().as_ptr()).unwrap_or(core::ptr::null())
}

/// Where input `channel`'s next block goes (`MAX_FRAMES` floats), or null
/// past `INPUT_CHANNELS`. The worklet copies its input there before `render`.
#[unsafe(no_mangle)]
pub extern "C" fn input(channel: u32) -> *mut f32 {
    with(|engine| {
        engine
            .input_mut(channel as usize)
            .map_or(core::ptr::null_mut(), <[f32]>::as_mut_ptr)
    })
    .unwrap_or(core::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn right() -> *const f32 {
    with(|engine| engine.right().as_ptr()).unwrap_or(core::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn wants() -> u32 {
    let wants = with(|engine| engine.media.wants()).unwrap_or_default();
    let list: Vec<(&str, u64)> = wants.iter().map(|(id, chunk)| (id.0.as_str(), *chunk)).collect();
    reply(serde_json::to_vec(&list).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn report() -> u32 {
    let report = with(|engine| engine.report());
    reply(report.and_then(|report| serde_json::to_vec(&report).ok()).unwrap_or_default())
}
