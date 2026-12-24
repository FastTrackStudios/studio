//! The worklet's module: plain wasm exports, no bindgen. The worklet's
//! scope has no `fetch`, no `TextDecoder` and no dynamic `import()`, so the
//! glue (`js/signal_processor.js`) is a dozen lines of `WebAssembly`
//! calls, and the same module runs under node for the null tests.
//!
//! | export | what |
//! |---|---|
//! | `sig_alloc(len) -> ptr`, `sig_free(ptr, len)` | memory the page writes a string or a file into |
//! | `sig_init(rate, max_frames)` | the context's rate and the longest block |
//! | `sig_buffer(n) -> ptr` | `max_frames` floats: 0 the input, 1 left out, 2 right out |
//! | `sig_asset(path, path_len, bytes, len)` | a file a block names (a capture, an IR), as the page fetched it |
//! | `sig_command(json, len) -> 0 \| 1` | a control call ([`Command`]); its reply (or why not) at `sig_reply()` |
//! | `sig_reply() -> ptr`, `sig_reply_len()` | the last reply, JSON |
//! | `sig_process(frames)` | one block, the buffers in place |
//!
//! One rig per module instance; the page makes one worklet node per rig.

use std::{cell::RefCell, sync::Arc};

use signal_rig_link::Command;

use crate::command;
use crate::effects::Assets;
use crate::rig::WebRig;

/// The module's one rig and its buffers.
struct State {
    assets: Arc<Assets>,
    rig: Option<WebRig>,
    rate: u32,
    max_frames: u32,
    buffers: [Vec<f32>; 3],
    reply: String,
}

thread_local! {
    // layout:allow(static) a wasm module's exports reach their instance's one rig through it: the worklet has one thread
    static STATE: RefCell<State> = RefCell::new(State {
        assets: Arc::new(Assets::default()),
        rig: None,
        rate: 48_000,
        max_frames: 128,
        buffers: [vec![0.0; 128], vec![0.0; 128], vec![0.0; 128]],
        reply: String::new(),
    });
}

/// # Safety
///
/// Called by the glue only.
#[unsafe(no_mangle)]
pub extern "C" fn sig_alloc(len: usize) -> *mut u8 {
    let mut bytes = Vec::<u8>::with_capacity(len.max(1));
    let ptr = bytes.as_mut_ptr();
    std::mem::forget(bytes);
    ptr
}

/// # Safety
///
/// `ptr` from [`sig_alloc`] with the same `len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sig_free(ptr: *mut u8, len: usize) {
    // SAFETY: the glue hands back what sig_alloc gave, with its length.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len.max(1)) });
}

#[unsafe(no_mangle)]
pub extern "C" fn sig_init(rate: u32, max_frames: u32) {
    STATE.with_borrow_mut(|state| {
        state.rate = rate;
        state.max_frames = max_frames.max(1);
        state.buffers = std::array::from_fn(|_| vec![0.0; state.max_frames as usize]);
        state.rig = None;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sig_buffer(n: u32) -> *mut f32 {
    STATE.with_borrow_mut(|state| {
        state
            .buffers
            .get_mut(n as usize)
            .map_or(std::ptr::null_mut(), |buffer| buffer.as_mut_ptr())
    })
}

/// # Safety
///
/// Both ranges written by the glue into [`sig_alloc`]ed memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sig_asset(path: *const u8, path_len: usize, bytes: *const u8, len: usize) {
    // SAFETY: the glue wrote these ranges.
    let (path, bytes) = unsafe { (std::slice::from_raw_parts(path, path_len), std::slice::from_raw_parts(bytes, len)) };
    let path = String::from_utf8_lossy(path).into_owned();
    STATE.with_borrow(|state| state.assets.insert(path, bytes.to_vec()));
}

/// # Safety
///
/// The range written by the glue into [`sig_alloc`]ed memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sig_command(json: *const u8, len: usize) -> u32 {
    // SAFETY: the glue wrote this range.
    let text = unsafe { std::slice::from_raw_parts(json, len) };
    STATE.with_borrow_mut(|state| {
        let outcome = serde_json::from_slice::<Command>(text)
            .map_err(|why| why.to_string())
            .and_then(|command| run(state, command));
        let (ok, reply) = match outcome {
            Ok(value) => (1, value),
            Err(why) => (0, serde_json::json!({ "error": why })),
        };
        state.reply = reply.to_string();
        ok
    })
}

fn run(state: &mut State, command: Command) -> Result<serde_json::Value, String> {
    match command {
        Command::Load { rig } => {
            // The old rig goes first: its memory is the new one's.
            state.rig = None;
            let patches = crate::rig::patches_of(&rig.to_string())?;
            let loaded = WebRig::load(&patches, state.assets.clone(), state.rate, state.max_frames).map_err(|why| why.to_string())?;
            let reply = command::loaded(loaded.control());
            state.rig = Some(loaded);
            Ok(reply)
        }
        Command::Unload => {
            state.rig = None;
            state.assets.clear();
            Ok(serde_json::Value::Null)
        }
        Command::Wanted { rig } => Ok(serde_json::json!(Assets::wanted(&crate::rig::patches_of(&rig.to_string())?))),
        other => {
            let rig = state.rig.as_ref().ok_or("no rig is loaded")?;
            command::control(rig.control(), other)
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sig_reply() -> *const u8 {
    STATE.with_borrow(|state| state.reply.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn sig_reply_len() -> usize {
    STATE.with_borrow(|state| state.reply.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn sig_process(frames: u32) {
    STATE.with_borrow_mut(|state| {
        let frames = (frames as usize).min(state.max_frames as usize);
        let [input, left, right] = &mut state.buffers;
        match state.rig.as_mut() {
            Some(rig) => rig.process(&input[..frames], &mut left[..frames], &mut right[..frames]),
            None => {
                left[..frames].fill(0.0);
                right[..frames].fill(0.0);
            }
        }
    });
}
