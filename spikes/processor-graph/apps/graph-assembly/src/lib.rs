//! The spike's assembly, for tests only: the graph's format and clock. The
//! wiring of the toy processors into one graph (every media kind, fan-out,
//! fan-in, a send, a sidechain, delay compensation) is in
//! `tests/common/mod.rs`, next to the test sources it plays, and the
//! per-block overhead benchmark is `benches/overhead.rs`.

use processor::Format;
use time::SampleRate;

/// Buffers for blocks of up to 512 frames, stereo audio, 64 events per port.
pub const FORMAT: Format = Format { max_frames: 512, channels: 2, events: 64 };

/// The engine's clock.
pub const RATE: SampleRate = SampleRate(48_000);
