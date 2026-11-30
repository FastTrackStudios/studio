//! Telemetry for the whole of Studio, in two parts.
//!
//! [`metric`] is every metric's name, in one list. A metric is a field on a
//! `tracing` event and its name is the field's name, so a misspelt name
//! would quietly start a new metric. Using these constants makes that a
//! compile error, and makes this file the answer to "what do we measure?".
//!
//! ```ignore
//! tracing::info!({ metric::ENGINE_STARTS } = 1_u64, "engine started");
//! ```
//!
//! [`setup`] (the `setup` feature, apps only) is the one function that
//! decides where spans, events and metrics go.
#![cfg_attr(not(feature = "setup"), no_std)]

#[cfg(feature = "setup")]
pub mod setup;

/// Every metric. The prefix is the kind: `monotonic_counter.` only goes up,
/// `counter.` goes up and down, `gauge.` is a reading, `histogram.` is a
/// spread of values. A new metric is a constant here, and a line in [`ALL`].
pub mod metric {
    // ── the engine process ──
    /// Times the engine process started.
    pub const ENGINE_STARTS: &str = "monotonic_counter.engine_starts";
    /// From `main` to ready: telemetry set up and the engine built, in milliseconds.
    pub const ENGINE_START_MS: &str = "histogram.engine_start_ms";

    // ── the real-time thread: one event per meter every few seconds, split
    // by its `processor` field (a processor's name, "graph" for the whole
    // block, or "wake-up lateness") ──
    /// Blocks run since the last report.
    pub const PROCESSOR_BLOCKS: &str = "monotonic_counter.processor_blocks";
    /// Blocks that took longer than they last, since the last report. Each is a glitch.
    pub const PROCESSOR_BLOCKS_OVER_BUDGET: &str = "monotonic_counter.processor_blocks_over_budget";
    /// The share of each block's time used, on average.
    pub const PROCESSOR_LOAD_PERCENT: &str = "gauge.processor_load_percent";
    /// The same for the single worst block.
    pub const PROCESSOR_PEAK_LOAD_PERCENT: &str = "gauge.processor_peak_load_percent";
    /// Half the blocks took less than this, in microseconds.
    pub const PROCESSOR_BLOCK_P50_US: &str = "gauge.processor_block_p50_us";
    /// 99 in 100 blocks took less than this, in microseconds.
    pub const PROCESSOR_BLOCK_P99_US: &str = "gauge.processor_block_p99_us";
    /// The longest block, in microseconds.
    pub const PROCESSOR_BLOCK_MAX_US: &str = "gauge.processor_block_max_us";
    /// The latency the processor declared.
    pub const PROCESSOR_LATENCY_FRAMES: &str = "gauge.processor_latency_frames";
    /// How far the graph's outputs are behind its sources.
    pub const GRAPH_LATENCY_FRAMES: &str = "gauge.graph_latency_frames";
    /// Glitches the audio device reported, since the last report.
    pub const DEVICE_XRUNS: &str = "monotonic_counter.device_xruns";

    /// Every name above, for the test that keeps them unique and well formed.
    pub const ALL: &[&str] = &[
        ENGINE_STARTS,
        ENGINE_START_MS,
        PROCESSOR_BLOCKS,
        PROCESSOR_BLOCKS_OVER_BUDGET,
        PROCESSOR_LOAD_PERCENT,
        PROCESSOR_PEAK_LOAD_PERCENT,
        PROCESSOR_BLOCK_P50_US,
        PROCESSOR_BLOCK_P99_US,
        PROCESSOR_BLOCK_MAX_US,
        PROCESSOR_LATENCY_FRAMES,
        GRAPH_LATENCY_FRAMES,
        DEVICE_XRUNS,
    ];
}

#[cfg(test)]
mod tests {
    use super::metric::ALL;

    #[test]
    fn every_metric_name_is_unique_and_says_its_kind() {
        for (n, name) in ALL.iter().enumerate() {
            let (kind, rest) = name.split_once('.').unwrap_or_else(|| panic!("{name} has no kind"));
            assert!(
                ["monotonic_counter", "counter", "gauge", "histogram"].contains(&kind),
                "{name}: unknown kind {kind}"
            );
            assert!(
                !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'),
                "{name}"
            );
            assert!(!ALL[n + 1..].contains(name), "{name} is listed twice");
        }
    }
}
