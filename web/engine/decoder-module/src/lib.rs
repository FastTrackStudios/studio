//! The media decoder of the page's workers (`web/engine/js/decoder-worker.js`):
//! `media-pieces` over a file the worker reads by byte range.
//!
//! - `room(len)`: where to write a file's extension, before `open`;
//! - `open(file, bytes, extension_len)`: the file the worker calls `file`,
//!   `bytes` long; how many frames it has, or -1 when it's no sound file;
//! - `rate(file)`, `channels(file)`;
//! - `read(file, from, frames)`: where those frames are, interleaved `f32`;
//! - `close(file)`.
//!
//! The worker gives it one function, `read_at(file, offset, into, len)`: the
//! file's bytes copied into the module's memory, how many, or -1.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Error, Read, Result, Seek, SeekFrom};

use media_pieces::{MediaSource, Pieces};

#[link(wasm_import_module = "worker")]
unsafe extern "C" {
    fn read_at(file: u32, offset: f64, into: *mut u8, len: u32) -> i32;
}

/// A file of the worker's, read where it's asked to.
struct File {
    id: u32,
    at: u64,
    len: u64,
}

impl Read for File {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let len = (self.len.saturating_sub(self.at)).min(into.len() as u64) as u32;
        if len == 0 {
            return Ok(0);
        }
        // SAFETY: the worker writes at most `len` bytes at `into`, which has room for them.
        let read = unsafe { read_at(self.id, self.at as f64, into.as_mut_ptr(), len) };
        let read = usize::try_from(read).map_err(|_| Error::other("the file couldn't be read"))?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = to.ok_or_else(|| Error::other("before the file's start"))?;
        Ok(self.at)
    }
}

impl MediaSource for File {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

thread_local! {
    static FILES: RefCell<BTreeMap<u32, Pieces>> = const { RefCell::new(BTreeMap::new()) };
    static ROOM: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static SOUND: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

fn of<R>(file: u32, ask: impl FnOnce(&mut Pieces) -> R) -> Option<R> {
    FILES.with_borrow_mut(|files| files.get_mut(&file).map(ask))
}

#[unsafe(no_mangle)]
pub extern "C" fn room(len: u32) -> *mut u8 {
    ROOM.with_borrow_mut(|room| {
        room.resize(len as usize, 0);
        room.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn open(file: u32, bytes: f64) -> f64 {
    let extension = ROOM.with_borrow(|room| String::from_utf8_lossy(room).into_owned());
    let source = File {
        id: file,
        at: 0,
        len: bytes as u64,
    };
    match Pieces::open(source, Some(&extension)) {
        Ok(pieces) => {
            let frames = pieces.frames();
            FILES.with_borrow_mut(|files| files.insert(file, pieces));
            frames as f64
        }
        Err(_) => -1.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rate(file: u32) -> u32 {
    of(file, |pieces| pieces.rate()).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn channels(file: u32) -> u32 {
    of(file, |pieces| u32::from(pieces.channels())).unwrap_or(0)
}

/// Null when they couldn't be read.
#[unsafe(no_mangle)]
pub extern "C" fn read(file: u32, from: f64, frames: u32) -> *const f32 {
    let read = of(file, |pieces| {
        SOUND.with_borrow_mut(|sound| {
            sound.resize(frames as usize * usize::from(pieces.channels()), 0.0);
            pieces.read(from as u64, sound).ok().map(|()| sound.as_ptr())
        })
    });
    read.flatten().unwrap_or(core::ptr::null())
}

#[unsafe(no_mangle)]
pub extern "C" fn close(file: u32) {
    FILES.with_borrow_mut(|files| files.remove(&file));
}
