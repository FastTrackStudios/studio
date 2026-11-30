//! WDL's simple windowed pitch shifter (REAPER's "Simple windowed" stretch)
//! as a `stretch-abi` engine: a window crossed by a read head at the pitch,
//! crossfaded where it wraps, then resampled by the tempo. Cheap and of low
//! latency, with the artefacts of its kind (a flutter at the window's rate
//! on sustained tones); for practice and previews, not the final mix.
//!
//! Pull, not push: a voice reads its source in [`shifter::MAX_INPUT`]-frame
//! blocks while its output queue is short of a request. Every buffer is
//! made in `create`; `seek` and `render` allocate nothing.

pub mod shifter;

use core::ffi::{CStr, c_void};
use stretch_abi::{ABI_VERSION, StretchInfo, StretchSource, StretchVTable, caps};

use shifter::{MAX_INPUT, Shifter};

const ID: &CStr = c"fts.stretch.windowed";
const NAME: &CStr = c"FTS Simple Windowed";
const VENDOR: &CStr = c"FastTrackStudios";
const VERSION: &CStr = c"0.1.0";

/// WDL's quality 0: a 50 ms window, a 25 ms fade.
pub const QUALITY: usize = 0;

/// The most output frames one pass of [`Voice::render`] asks the queue for.
const PIECE: usize = 1024;

struct Voice {
    shifter: Shifter,
    /// The next source frame to read.
    cursor: i64,
    left: Vec<f32>,
    right: Vec<f32>,
    interleaved: Vec<f32>,
}

impl Voice {
    fn new(sample_rate: f64) -> Self {
        Self {
            shifter: Shifter::new(sample_rate.max(8_000.0), QUALITY),
            cursor: 0,
            left: vec![0.0; MAX_INPUT],
            right: vec![0.0; MAX_INPUT],
            interleaved: vec![0.0; MAX_INPUT * 2],
        }
    }

    fn seek(&mut self, source_frame: f64) {
        self.shifter.reset();
        self.cursor = source_frame.floor() as i64;
    }

    /// One block of source into the shifter.
    fn feed(&mut self, ratio: f64, shift: f64, source: &StretchSource) {
        // SAFETY: the host's source is valid for the call that gave it.
        unsafe { source.read_frames(self.cursor, &mut self.left, &mut self.right) };
        for ((frame, &l), &r) in self
            .interleaved
            .chunks_exact_mut(2)
            .zip(&self.left)
            .zip(&self.right)
        {
            frame[0] = l;
            frame[1] = r;
        }
        self.shifter.buffer_done(&self.interleaved, shift, ratio);
        self.cursor += MAX_INPUT as i64;
    }

    fn render(
        &mut self,
        out_left: &mut [f32],
        out_right: &mut [f32],
        ratio: f64,
        pitch_semitones: f32,
        source: &StretchSource,
    ) {
        let shift = 2f64.powf(f64::from(pitch_semitones) / 12.0);
        let frames = out_left.len().min(out_right.len());
        let mut done = 0;
        while done < frames {
            let want = (frames - done).min(PIECE);
            // Enough blocks for `want` (the first few of a seek fill the
            // window and give nothing): bounded, whatever the ratio.
            let mut fed = 0;
            while self.shifter.available() < want && fed < 256 {
                self.feed(ratio, shift, source);
                fed += 1;
            }
            let got = self.shifter.get_samples(
                &mut out_left[done..done + want],
                &mut out_right[done..done + want],
            );
            if got < want {
                out_left[done + got..done + want].fill(0.0);
                out_right[done + got..done + want].fill(0.0);
            }
            done += want;
        }
    }
}

unsafe extern "C" fn info() -> StretchInfo {
    StretchInfo {
        abi_version: ABI_VERSION,
        capabilities: caps::TIME_STRETCH | caps::PITCH_SHIFT | caps::STEREO_PHASE_LOCK,
        id: ID.as_ptr(),
        name: NAME.as_ptr(),
        vendor: VENDOR.as_ptr(),
        version: VERSION.as_ptr(),
    }
}

unsafe extern "C" fn create(sample_rate: f64) -> *mut c_void {
    Box::into_raw(Box::new(Voice::new(sample_rate))).cast::<c_void>()
}

unsafe extern "C" fn destroy(handle: *mut c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<Voice>()) });
    }
}

unsafe extern "C" fn seek(
    handle: *mut c_void,
    source_frame: f64,
    _ratio: f64,
    _pitch_semitones: f32,
    _source: StretchSource,
) {
    if handle.is_null() {
        return;
    }
    let voice = unsafe { &mut *(handle.cast::<Voice>()) };
    voice.seek(source_frame);
}

unsafe extern "C" fn render(
    handle: *mut c_void,
    out_left: *mut f32,
    out_right: *mut f32,
    frames: usize,
    ratio: f64,
    pitch_semitones: f32,
    source: StretchSource,
) {
    if handle.is_null() || out_left.is_null() || out_right.is_null() || frames == 0 {
        return;
    }
    let voice = unsafe { &mut *(handle.cast::<Voice>()) };
    let l = unsafe { core::slice::from_raw_parts_mut(out_left, frames) };
    let r = unsafe { core::slice::from_raw_parts_mut(out_right, frames) };
    voice.render(l, r, ratio, pitch_semitones, &source);
}

unsafe extern "C" fn latency_frames(_handle: *const c_void) -> usize {
    // The tempo path skips the window's half: output aligns with the seek.
    0
}

static VTABLE: StretchVTable = StretchVTable {
    abi_version: ABI_VERSION,
    info,
    create,
    destroy,
    seek,
    render,
    latency_frames,
};

/// This engine's vtable, for a host that links it in
/// (`stretch_abi::Engine::from_static`).
#[must_use]
pub fn vtable() -> &'static StretchVTable {
    &VTABLE
}

/// The symbol a host loading this engine as a library looks for. Only with
/// the `plugin` feature (the cdylib build): every engine exports the same
/// name, so two linked into one binary would collide.
#[cfg(feature = "plugin")]
#[unsafe(no_mangle)]
pub extern "C" fn daw_stretch_vtable() -> *const StretchVTable {
    &raw const VTABLE
}

#[cfg(test)]
mod tests;
