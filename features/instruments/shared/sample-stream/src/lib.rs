//! The sampler's files: the `.signalpack` format, its decoded-sample cache,
//! the RAM budget and streaming. A plain audio file is read and written by
//! `audio-files`.
//!
//! - `budget`: the process-wide preload RAM budget.
//! - `engine-core`: opens a pack from bytes and decodes it (the wasm half: no
//!   mmap, no threads, no encoders).
//! - `engine-native`: mapped packs, parallel preload, the streamer's threads,
//!   the stream cache on disk, and writing packs. `engine` is its other name.

// Moved from today's `fts-sample` as it was. The lints below are the old
// code's; each stays allowed rather than rewritten:
// A restored test builds a one-element `Vec<Range>` on purpose (a list of one range).
#![cfg_attr(test, allow(clippy::single_range_in_vec_init))]

// ── Sample-engine file layer (moved from signal-sampler's `engine/`) ─────────
//
// The audio-file half of the sampler engine: RAM budgeting, the decoded-sample
// cache + .signalpack access, the FLAC seek index, chunked streaming, and the
// on-disk stream cache. Voice/playback types stay in signal-sampler; these
// modules are re-exported there as `signal_sampler::engine::{budget, cache,
// flac_index, stream, stream_cache}`.
#[cfg(feature = "budget")]
pub mod budget;
#[cfg(feature = "engine-core")]
pub mod cache;
#[cfg(feature = "engine-core")]
pub mod flac_index;
/// Which bytes of an Ogg proxy hold which second — what streaming it from
/// elsewhere fetches by.
#[cfg(feature = "engine-core")]
pub mod ogg_index;
/// An Ogg Vorbis stream decoded a window at a time — the session's
/// proxies, streamed (see the module docs).
#[cfg(feature = "engine-core")]
pub mod ogg_stream;
/// A file that arrives in pieces, readable where it has landed — the
/// bytes of a proxy streamed from elsewhere.
#[cfg(feature = "engine-core")]
pub mod sparse;
#[cfg(feature = "engine-core")]
pub mod stream;
#[cfg(feature = "engine-native")]
pub mod stream_cache;
/// The browser's streamer queue — the wasm stand-in for the native streamer
/// thread pool (see the module docs; W13 of browser-keys-rig.md). Rides the
/// same feature gate as `stream`, whose types it queues.
#[cfg(all(feature = "engine-core", target_arch = "wasm32"))]
pub mod stream_wasm;

mod error;

pub use error::SamplerError;
