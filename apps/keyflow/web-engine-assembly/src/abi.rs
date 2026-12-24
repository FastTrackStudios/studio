//! The worklet's way in: plain functions over the module's memory.
//!
//! The worklet's scope has `WebAssembly` and little else (no `fetch`, no
//! `TextEncoder` in every browser), so there are no bindings: the page writes
//! bytes into the engine's inbox ([`inbox`]) and calls a function that
//! reads them; what comes back is bytes left in the outbox ([`outbox`],
//! [`outbox_len`]) or a pointer into the module's memory (samples, the
//! report). Everything runs on the worklet's one thread; the engine lives
//! in a thread-local. `web/engine/js/keyflow-processor.js` speaks it:
//!
//! - `start(rate)` once; 0 if it started;
//! - `piano()`, the inbox holding the `.signalpack`; 0 if it loaded, else
//!   why in the outbox;
//! - `follow()`, the inbox holding a [`Follow`](keyflow_playback::Follow) as
//!   JSON; 0 and the media still to come as a JSON array of ids in the
//!   outbox, else 1 and why;
//! - `decoded()`: how many of the piano's samples the last `piano()` or
//!   `follow()` decoded; `decode_ahead()`, now and then between blocks: one
//!   more, if nothing sounds, and 1 while there may be more to do;
//! - `media_begin(channels, frames)`, the media's id in the inbox;
//!   `media_write(channel, at, count)`, the inbox holding `count` `f32`s;
//!   `media_end()`; 0 if each went well, else 1 and why in the outbox;
//! - `play(seconds)`, `stop()`, `mix(piano)`;
//! - `strike()`, the inbox holding the pitches (a byte each) to be heard for a
//!   moment;
//! - `render(frames)`, then `left()` and `right()`: where the block's
//!   samples are;
//! - `report()`: a pointer to [`Report::numbers`](crate::Report::numbers).

use std::cell::RefCell;

use crate::KeyflowEngine;

thread_local! {
    static ENGINE: RefCell<Option<KeyflowEngine>> = const { RefCell::new(None) };
    static INBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTBOX: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static REPORT: RefCell<[f64; 8]> = const { RefCell::new([0.0; 8]) };
}

fn with<R>(work: impl FnOnce(&mut KeyflowEngine) -> R) -> Option<R> {
    ENGINE.with_borrow_mut(|engine| engine.as_mut().map(work))
}

fn answer(result: Result<Vec<u8>, String>) -> u32 {
    match result {
        Ok(bytes) => {
            OUTBOX.set(bytes);
            0
        }
        Err(why) => {
            OUTBOX.set(why.into_bytes());
            1
        }
    }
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
    match KeyflowEngine::new(rate) {
        Ok(engine) => {
            ENGINE.set(Some(engine));
            0
        }
        Err(why) => answer(Err(why.to_string())),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn piano() -> u32 {
    // Taken, not copied: the pack is 14 MB.
    let pack = INBOX.take();
    answer(
        with(|engine| engine.install_piano(pack).map(|()| Vec::new()).map_err(|why| why.to_string()))
            .unwrap_or_else(|| Err("not started".to_owned())),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn follow() -> u32 {
    let json = INBOX.with_borrow(|inbox| String::from_utf8_lossy(inbox).into_owned());
    let followed = with(|engine| engine.follow_json(&json).map_err(|why| why.to_string())).unwrap_or_else(|| Err("not started".to_owned()));
    answer(followed.and_then(|missing| serde_json::to_vec(&missing).map_err(|why| why.to_string())))
}

#[unsafe(no_mangle)]
pub extern "C" fn decoded() -> u32 {
    with(|engine| engine.decoded() as u32).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn decode_ahead() -> u32 {
    with(|engine| u32::from(engine.decode_ahead())).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn media_begin(channels: u32, frames: u32) {
    let id = INBOX.with_borrow(|inbox| String::from_utf8_lossy(inbox).into_owned());
    with(|engine| engine.media_begin(id, channels as usize, frames as usize));
}

#[unsafe(no_mangle)]
pub extern "C" fn media_write(channel: u32, at: u32, count: u32) -> u32 {
    let samples: Vec<f32> = INBOX.with_borrow(|inbox| {
        inbox
            .chunks_exact(4)
            .take(count as usize)
            .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .collect()
    });
    answer(
        with(|engine| {
            engine
                .media_write(channel as usize, at as usize, &samples)
                .map(|()| Vec::new())
                .map_err(|why| why.to_string())
        })
        .unwrap_or_else(|| Err("not started".to_owned())),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn media_end() -> u32 {
    answer(
        with(|engine| engine.media_end().map(|()| Vec::new()).map_err(|why| why.to_string()))
            .unwrap_or_else(|| Err("not started".to_owned())),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn play(seconds: f64) {
    with(|engine| engine.play(seconds));
}

#[unsafe(no_mangle)]
pub extern "C" fn stop() {
    with(|engine| engine.stop());
}

#[unsafe(no_mangle)]
pub extern "C" fn mix(piano: f32) {
    with(|engine| engine.mix(piano));
}

#[unsafe(no_mangle)]
pub extern "C" fn strike() {
    INBOX.with_borrow(|inbox| with(|engine| engine.strike(inbox)));
}

#[unsafe(no_mangle)]
pub extern "C" fn render(frames: u32) {
    with(|engine| engine.render(frames));
}

#[unsafe(no_mangle)]
pub extern "C" fn left() -> *const f32 {
    with(|engine| engine.left().as_ptr()).unwrap_or(core::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn right() -> *const f32 {
    with(|engine| engine.right().as_ptr()).unwrap_or(core::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn report() -> *const f64 {
    let numbers = with(KeyflowEngine::report).map(|report| report.numbers()).unwrap_or_default();
    REPORT.with_borrow_mut(|slot| {
        *slot = numbers;
        slot.as_ptr()
    })
}
