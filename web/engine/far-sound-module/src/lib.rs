//! The loudspeaker of a song played on another computer, in the page's
//! `AudioWorklet` (`web/engine/js/far-sound-processor.js`): the same buffer
//! an installed Session has in its device's callback (`sound-stream`).
//!
//! - `player(rate, least, most, catches_up, begins)`: a new one, in place of any
//!   before; `buffer(least, most, catches_up, begins)`: longer or shorter;
//! - `inbox(len)`: where to write a packet (`sound_stream::bare`), and
//!   `give()` once it's there;
//! - `fill(here, frames)`: where the next frames are, interleaved, the first
//!   being the context's frame `here`;
//! - `heard()`: where [`HEARD`] numbers are: whether anything was heard yet,
//!   the last frame heard and what has gone wrong.

use std::cell::RefCell;

use sound_stream::{Buffer, Feed, Hearing, Speaker, bare, speaker};

const HEARD: usize = bare::HEARD;

#[derive(Default)]
struct Room {
    playing: Option<(Feed, Speaker, Hearing)>,
    inbox: Vec<u8>,
    sound: Vec<f32>,
    heard: [f64; HEARD],
}

thread_local! {
    static ROOM: RefCell<Room> = RefCell::default();
}

fn held(least: u32, most: u32, catches_up: u32, begins: u32) -> Buffer {
    Buffer {
        least: least as usize,
        // A page's script from before this was said says 0.
        begins: begins.max(least) as usize,
        most: most as usize,
        catches_up: catches_up != 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn player(rate: u32, least: u32, most: u32, catches_up: u32, begins: u32) {
    ROOM.with_borrow_mut(|room| room.playing = Some(speaker(rate, held(least, most, catches_up, begins))));
}

#[unsafe(no_mangle)]
pub extern "C" fn buffer(least: u32, most: u32, catches_up: u32, begins: u32) {
    ROOM.with_borrow_mut(|room| {
        if let Some((feed, ..)) = &mut room.playing {
            feed.set_buffer(held(least, most, catches_up, begins));
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn inbox(len: u32) -> *mut u8 {
    ROOM.with_borrow_mut(|room| {
        room.inbox.resize(len as usize, 0);
        room.inbox.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn give() {
    ROOM.with_borrow_mut(|room| {
        if let (Some((feed, ..)), Some(packet)) = (&mut room.playing, bare::read(&room.inbox)) {
            feed.give(packet);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn fill(here: f64, frames: u32) -> *const f32 {
    ROOM.with_borrow_mut(|room| {
        room.sound.clear();
        room.sound.resize(frames as usize * 2, 0.0);
        if let Some((_, speaker, _)) = &mut room.playing {
            speaker.fill(here as u64, &mut room.sound);
        }
        room.sound.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn heard() -> *const f64 {
    ROOM.with_borrow_mut(|room| {
        room.heard = room
            .playing
            .as_ref()
            .map_or([0.0; HEARD], |(.., hearing)| bare::heard(hearing.moment(), hearing.counts()));
        room.heard.as_ptr()
    })
}
