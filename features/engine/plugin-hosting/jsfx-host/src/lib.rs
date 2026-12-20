//! REAPER's JSFX effects, run by ysfx (vendored in `ysfx/`, Apache-2.0, on
//! WDL's EEL2: its FTS-PATCH.md says from where): a JSFX file loaded,
//! compiled and run in double precision as REAPER runs it, its sliders read
//! and set, its MIDI in and out, and its state (the slider values and what its
//! `@serialize` section writes) saved and restored.
//!
//! A [`Jsfx`] is one effect. It isn't `Sync`: one thread at a time calls it,
//! as one plug-in instance is.

mod ffi;
pub mod folders;
mod host;
mod sound;
pub mod state;

use std::{
    ffi::{CStr, CString},
    path::{Path, PathBuf},
    ptr::NonNull,
    sync::{Mutex, PoisonError},
};

pub use host::JsfxHost;
pub use state::JsfxState;

/// The most sliders a JSFX has.
pub const MAX_SLIDERS: u32 = ffi::YSFX_MAX_SLIDERS;
/// The most audio channels a JSFX has in or out.
pub const MAX_CHANNELS: u32 = ffi::YSFX_MAX_CHANNELS;

/// Why a JSFX couldn't be loaded or compiled, in words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsfxError {
    #[error("{path}: couldn't load it: {why}")]
    Load { path: String, why: String },
    #[error("{path}: couldn't compile it: {why}")]
    Compile { path: String, why: String },
}

/// One of a JSFX's sliders.
#[derive(Debug, Clone, PartialEq)]
pub struct Slider {
    /// Zero-based (`slider1` is 0).
    pub index: u32,
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// Its step; 0 for any value.
    pub step: f64,
    /// A list of named values (`slider1:0<0,2,1{A,B,C}>`).
    pub is_enum: bool,
}

/// A MIDI message at a frame of the block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiEvent {
    pub offset: u32,
    pub bytes: Vec<u8>,
}

/// Where the song is for a block.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Transport {
    pub playing: bool,
    pub tempo: f64,
    /// Seconds.
    pub position: f64,
    /// Quarter notes.
    pub beats: f64,
    pub signature: (u32, u32),
}

/// What a JSFX's header says: read without compiling its code, so a
/// folder of them is listed quickly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Its `desc:` line.
    pub name: String,
    pub author: String,
    /// Its `in_pin` and `out_pin` lines (`none`: 0).
    pub inputs: u32,
    pub outputs: u32,
}

impl Header {
    /// The header of the JSFX at `path`, its `import` lines looked for in
    /// `imports`.
    ///
    /// # Errors
    ///
    /// It wasn't found, or isn't a JSFX.
    pub fn read(path: &Path, imports: Option<&Path>) -> Result<Header, JsfxError> {
        let jsfx = Jsfx::open(path, imports, None)?;
        Ok(Header {
            name: jsfx.name(),
            author: jsfx.author(),
            inputs: jsfx.inputs,
            outputs: jsfx.outputs,
        })
    }
}

/// One JSFX effect, loaded and compiled.
pub struct Jsfx {
    fx: NonNull<ffi::ysfx_t>,
    config: NonNull<ffi::ysfx_config_t>,
    path: PathBuf,
    inputs: u32,
    outputs: u32,
    /// Interleaving scratch, double precision as REAPER runs it.
    ins: Vec<Vec<f64>>,
    outs: Vec<Vec<f64>>,
}

// SAFETY: ysfx keeps no thread-local state; an effect moved to another
// thread is used from that thread alone (`Jsfx` isn't `Sync`).
unsafe impl Send for Jsfx {}

/// One JSFX read at a time in the whole process. WDL's preprocessor, which
/// reading runs, fills its function table (`EEL2_PreProcessor::m_ftab`, a
/// C++ static) on first use with no lock, so two reads at once corrupted it:
/// a crash in 11 test runs out of 20. REAPER reads on one thread.
// layout:allow(static) guards WDL EEL2's own process-wide table
static READING: Mutex<()> = Mutex::new(());

/// ysfx's messages, dropped: a load's or compile's failure is told by its result.
unsafe extern "C" fn quiet(_userdata: isize, _level: u32, _message: *const core::ffi::c_char) {}

fn text(pointer: *const core::ffi::c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: ysfx gives NUL-terminated strings it keeps alive.
    unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned()
}

impl Jsfx {
    /// The JSFX at `path`, loaded and compiled. `imports` is where its
    /// `import` lines are looked for (REAPER's Effects folder); `data`, where
    /// its files are (REAPER's Data folder).
    ///
    /// # Errors
    ///
    /// It wasn't found, isn't a JSFX, or didn't compile.
    pub fn load(path: &Path, imports: Option<&Path>, data: Option<&Path>) -> Result<Jsfx, JsfxError> {
        let jsfx = Jsfx::open(path, imports, data)?;
        // SAFETY: a live, loaded effect.
        if !unsafe { ffi::ysfx_compile(jsfx.fx(), 0) } {
            return Err(JsfxError::Compile {
                path: path.display().to_string(),
                why: "its code has an error".into(),
            });
        }
        Ok(jsfx)
    }

    /// The JSFX at `path` read (its header, its imports), not compiled.
    fn open(path: &Path, imports: Option<&Path>, data: Option<&Path>) -> Result<Jsfx, JsfxError> {
        let shown = path.display().to_string();
        let load_failed = |why: &str| JsfxError::Load {
            path: shown.clone(),
            why: why.into(),
        };
        let c_path = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| load_failed("a NUL in its path"))?;
        // SAFETY: a fresh config, freed by `Drop` (or below on failure).
        let config = NonNull::new(unsafe { ffi::ysfx_config_new() }).ok_or_else(|| load_failed("no memory"))?;
        // SAFETY: a live config; the strings live for the calls, ysfx copies them.
        unsafe {
            ffi::ysfx_set_log_reporter(config.as_ptr(), quiet);
            ffi::ysfx_register_builtin_audio_formats(config.as_ptr());
            for (root, set) in [
                (imports, ffi::ysfx_set_import_root as unsafe extern "C" fn(_, _)),
                (data, ffi::ysfx_set_data_root),
            ] {
                if let Some(root) = root.and_then(|root| CString::new(root.as_os_str().as_encoded_bytes()).ok()) {
                    set(config.as_ptr(), root.as_ptr());
                }
            }
        }
        // SAFETY: a live config, which the effect takes its own reference to.
        let fx = NonNull::new(unsafe { ffi::ysfx_new(config.as_ptr()) });
        let Some(fx) = fx else {
            // SAFETY: ours, unused.
            unsafe { ffi::ysfx_config_free(config.as_ptr()) };
            return Err(load_failed("no memory"));
        };
        let jsfx = Jsfx {
            fx,
            config,
            path: path.to_path_buf(),
            inputs: 0,
            outputs: 0,
            ins: Vec::new(),
            outs: Vec::new(),
        };
        // A panic can't happen while it's held (a C call), so a poisoned lock is still sound.
        let reading = READING.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: a live effect; the path lives for the call.
        let read = unsafe { ffi::ysfx_load_file(fx.as_ptr(), c_path.as_ptr(), 0) };
        drop(reading);
        if !read {
            return Err(load_failed("not found, or not a JSFX"));
        }
        let mut jsfx = jsfx;
        // SAFETY: a live, loaded effect (its header read).
        (jsfx.inputs, jsfx.outputs) = unsafe { (ffi::ysfx_get_num_inputs(fx.as_ptr()), ffi::ysfx_get_num_outputs(fx.as_ptr())) };
        Ok(jsfx)
    }

    fn fx(&self) -> *mut ffi::ysfx_t {
        self.fx.as_ptr()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its `desc:` line.
    pub fn name(&self) -> String {
        // SAFETY: a live effect.
        text(unsafe { ffi::ysfx_get_name(self.fx()) })
    }

    /// Its `//author:` line.
    pub fn author(&self) -> String {
        // SAFETY: a live effect.
        text(unsafe { ffi::ysfx_get_author(self.fx()) })
    }

    /// Its `in_pin` count (2 when it says none, as REAPER plays it).
    pub fn inputs(&self) -> u32 {
        self.inputs
    }

    pub fn outputs(&self) -> u32 {
        self.outputs
    }

    /// Whether it has a `@serialize` section: its state holds what it writes.
    pub fn serializes(&self) -> bool {
        // SAFETY: a live effect.
        unsafe { ffi::ysfx_has_section(self.fx(), ffi::YSFX_SECTION_SERIALIZE) }
    }

    /// Its sliders, in order.
    pub fn sliders(&self) -> Vec<Slider> {
        (0..MAX_SLIDERS)
            // SAFETY: a live effect, `index` within its range.
            .filter(|&index| unsafe { ffi::ysfx_slider_exists(self.fx(), index) })
            .map(|index| {
                let mut range = ffi::ysfx_slider_range_t::default();
                // SAFETY: a live effect, an existing slider, a range to fill.
                unsafe { ffi::ysfx_slider_get_range(self.fx(), index, &mut range) };
                Slider {
                    index,
                    // SAFETY: as above.
                    name: text(unsafe { ffi::ysfx_slider_get_name(self.fx(), index) }),
                    default: range.def,
                    min: range.min,
                    max: range.max,
                    step: range.inc,
                    // SAFETY: as above.
                    is_enum: unsafe { ffi::ysfx_slider_is_enum(self.fx(), index) },
                }
            })
            .collect()
    }

    pub fn slider(&self, index: u32) -> f64 {
        // SAFETY: a live effect; ysfx bounds the index.
        unsafe { ffi::ysfx_slider_get_value(self.fx(), index) }
    }

    /// Set slider `index` to `value`, its `@slider` run before the next block.
    pub fn set_slider(&mut self, index: u32, value: f64) {
        // SAFETY: a live effect; ysfx bounds the index.
        unsafe { ffi::ysfx_slider_set_value(self.fx(), index, value, true) };
    }

    /// Ready to play at `rate`, in blocks up to `max_frames`: its `@init`
    /// run (its sliders and `@serialize` state kept).
    pub fn start(&mut self, rate: f64, max_frames: u32) {
        let frames = max_frames as usize;
        // REAPER runs a JSFX over its track's channels whatever its pins
        // say (a stereo track's two at least): room for them all.
        let channels = self.inputs.max(self.outputs).max(2) as usize;
        self.ins = vec![vec![0.0; frames]; channels];
        self.outs = vec![vec![0.0; frames]; channels];
        // SAFETY: a live, compiled effect.
        unsafe {
            ffi::ysfx_set_sample_rate(self.fx(), rate);
            ffi::ysfx_set_block_size(self.fx(), max_frames);
            ffi::ysfx_set_midi_capacity(self.fx(), 1024, true);
            ffi::ysfx_init(self.fx());
        }
    }

    /// Its delay (`pdc_delay`), in frames.
    pub fn latency(&self) -> u32 {
        // SAFETY: a live effect.
        let frames = unsafe { ffi::ysfx_get_pdc_delay(self.fx()) };
        if frames.is_finite() && frames > 0.0 {
            frames.round() as u32
        } else {
            0
        }
    }

    /// One block of `frames` over the track's channels, `ins` in and `outs`
    /// out, as REAPER runs a JSFX: its code reads and writes the channels
    /// its pins name, and a channel past its output pins passes through
    /// from its input as it was (a JSFX with `out_pin:none` changes no
    /// sound); `midi` in at their frames, and the MIDI it sends back. Call
    /// [`start`](Self::start) first; `frames` is at most its `max_frames`.
    pub fn process(
        &mut self,
        ins: &[&[f32]],
        outs: &mut [&mut [f32]],
        frames: usize,
        midi: &[MidiEvent],
        transport: Option<Transport>,
    ) -> Vec<MidiEvent> {
        let frames = frames.min(self.ins.first().or(self.outs.first()).map_or(0, Vec::len));
        if let Some(transport) = transport {
            let info = ffi::ysfx_time_info_t {
                tempo: transport.tempo,
                playback_state: if transport.playing {
                    ffi::YSFX_PLAYBACK_PLAYING
                } else {
                    ffi::YSFX_PLAYBACK_STOPPED
                },
                time_position: transport.position,
                beat_position: transport.beats,
                time_signature: [transport.signature.0, transport.signature.1],
            };
            // SAFETY: a live effect, the info read for the call.
            unsafe { ffi::ysfx_set_time_info(self.fx(), &info) };
        }
        for event in midi {
            let message = ffi::ysfx_midi_event_t {
                bus: 0,
                offset: event.offset,
                size: event.bytes.len() as u32,
                data: event.bytes.as_ptr(),
            };
            // SAFETY: a live effect; ysfx copies the message.
            unsafe { ffi::ysfx_send_midi(self.fx(), &message) };
        }
        let (in_count, out_count) = (ins.len().min(self.ins.len()), outs.len().min(self.outs.len()));
        for (channel, into) in self.ins.iter_mut().enumerate() {
            let from = ins.get(channel).copied().unwrap_or(&[]);
            for (k, sample) in into[..frames].iter_mut().enumerate() {
                *sample = from.get(k).copied().map_or(0.0, f64::from);
            }
        }
        let in_channels: Vec<*const f64> = self.ins.iter().map(|channel| channel.as_ptr()).collect();
        let out_channels: Vec<*mut f64> = self.outs.iter_mut().map(|channel| channel.as_mut_ptr()).collect();
        // SAFETY: a live, started effect; each channel holds at least `frames`.
        unsafe {
            ffi::ysfx_process_double(
                self.fx(),
                in_channels.as_ptr(),
                out_channels.as_ptr(),
                in_count as u32,
                out_count as u32,
                frames as u32,
            )
        };
        // Back to the graph's single precision, as REAPER's render rounds its
        // double mix into a 32-bit file.
        for (from, into) in self.outs.iter().take(out_count).zip(outs.iter_mut()) {
            for (sample, out) in from[..frames].iter().zip(into.iter_mut()) {
                *out = *sample as f32;
            }
        }
        let mut sent = Vec::new();
        let mut event = ffi::ysfx_midi_event_t {
            bus: 0,
            offset: 0,
            size: 0,
            data: std::ptr::null(),
        };
        // SAFETY: a live effect filling `event`; its data lives until the next call.
        while unsafe { ffi::ysfx_receive_midi(self.fx(), &mut event) } {
            // SAFETY: `size` bytes at `data`, ysfx's until the next receive.
            let bytes = unsafe { std::slice::from_raw_parts(event.data, event.size as usize) }.to_vec();
            sent.push(MidiEvent {
                offset: event.offset,
                bytes,
            });
        }
        sent
    }

    /// Its state: every slider's value, and what its `@serialize` writes.
    pub fn save(&self) -> JsfxState {
        // SAFETY: a live effect; the state is ours, freed below.
        let state = unsafe { ffi::ysfx_save_state(self.fx()) };
        let Some(state) = NonNull::new(state) else {
            return JsfxState::default();
        };
        // SAFETY: ysfx's state: `slider_count` sliders, `data_size` bytes.
        let saved = unsafe {
            let s = state.as_ref();
            let sliders = if s.sliders.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(s.sliders, s.slider_count as usize)
            };
            let data = if s.data.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(s.data, s.data_size)
            };
            JsfxState {
                sliders: sliders.iter().map(|slider| (slider.index, slider.value)).collect(),
                data: data.to_vec(),
            }
        };
        // SAFETY: ours, done with.
        unsafe { ffi::ysfx_state_free(state.as_ptr()) };
        saved
    }

    /// Back to `state`: its sliders set, its `@serialize` read.
    pub fn restore(&mut self, state: &JsfxState) -> bool {
        let mut sliders: Vec<ffi::ysfx_state_slider_t> = state
            .sliders
            .iter()
            .map(|&(index, value)| ffi::ysfx_state_slider_t { index, value })
            .collect();
        let mut data = state.data.clone();
        let mut raw = ffi::ysfx_state_t {
            sliders: sliders.as_mut_ptr(),
            slider_count: sliders.len() as u32,
            data: if data.is_empty() { std::ptr::null_mut() } else { data.as_mut_ptr() },
            data_size: data.len(),
        };
        // SAFETY: a live effect reading a state that lives for the call.
        unsafe { ffi::ysfx_load_state(self.fx(), &mut raw) }
    }
}

impl Drop for Jsfx {
    fn drop(&mut self) {
        // SAFETY: ours: the effect first, then the config it held a reference to.
        unsafe {
            ffi::ysfx_free(self.fx.as_ptr());
            ffi::ysfx_config_free(self.config.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests;
