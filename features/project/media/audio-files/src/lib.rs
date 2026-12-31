//! Reading and writing audio files: the one library for it. The sampler's
//! packs, their cache and their streaming are `sample-stream`'s.
//!
//! - [`probe`] (always there): a WAVE file's rate, channels, depth and length
//!   from its header, no sample decoded.
//! - `write`: [`write_wav_f32`] and [`wave`], a seekable reader and writer of
//!   PCM with 64-bit positions (RIFF, RF64, BW64 and Wave64).
//! - `load`: a whole file decoded, at another rate if asked: [`load_audio`]
//!   (stereo `f64`), [`load_mono_f32`], [`load_planar_f32`], and
//!   [`decode_bytes`] for one already in memory.

pub mod probe;
#[cfg(any(feature = "write", feature = "load"))]
pub mod wave;

#[cfg(feature = "load")]
mod load;
#[cfg(feature = "write")]
mod write;

mod error;

pub use error::AudioFileError;
pub use probe::{probe, AudioInfo, WavFormat};

#[cfg(feature = "load")]
pub use load::{
    decode_bytes, decode_bytes_at, load_audio, load_audio_async, load_mono_f32, load_planar_f32, AudioData, LoadedAudio, ResampleQuality,
};
#[cfg(feature = "write")]
pub use write::write_wav_f32;
