//! Every metric the graph reports, by name, in one list. Each is a field on
//! an event (see [`GraphController::report`](crate::GraphController::report)),
//! split by `processor`; the prefix says what kind of instrument it is. In
//! an app these join the app's own list (daw-lite's `telemetry::metric`
//! uses the same names).

/// Blocks run since the last report.
pub const PROCESSOR_BLOCKS: &str = "monotonic_counter.processor_blocks";
/// Blocks that took longer than they last, since the last report. Each is a glitch.
pub const PROCESSOR_BLOCKS_OVER_BUDGET: &str = "monotonic_counter.processor_blocks_over_budget";
/// The share of each block's time used, on average.
pub const PROCESSOR_LOAD_PERCENT: &str = "gauge.processor_load_percent";
/// The same for the single worst block.
pub const PROCESSOR_PEAK_LOAD_PERCENT: &str = "gauge.processor_peak_load_percent";
pub const PROCESSOR_BLOCK_P50_US: &str = "gauge.processor_block_p50_us";
pub const PROCESSOR_BLOCK_P99_US: &str = "gauge.processor_block_p99_us";
pub const PROCESSOR_BLOCK_MAX_US: &str = "gauge.processor_block_max_us";
/// The latency the processor declared.
pub const PROCESSOR_LATENCY_FRAMES: &str = "gauge.processor_latency_frames";
/// How far the graph's outputs are behind its sources.
pub const GRAPH_LATENCY_FRAMES: &str = "gauge.graph_latency_frames";

/// All of them.
pub const ALL: [&str; 9] = [
    PROCESSOR_BLOCKS,
    PROCESSOR_BLOCKS_OVER_BUDGET,
    PROCESSOR_LOAD_PERCENT,
    PROCESSOR_PEAK_LOAD_PERCENT,
    PROCESSOR_BLOCK_P50_US,
    PROCESSOR_BLOCK_P99_US,
    PROCESSOR_BLOCK_MAX_US,
    PROCESSOR_LATENCY_FRAMES,
    GRAPH_LATENCY_FRAMES,
];

#[cfg(test)]
mod tests {
    #[test]
    fn every_name_is_unique_and_says_its_instrument() {
        for (n, name) in super::ALL.iter().enumerate() {
            assert!(!super::ALL[..n].contains(name), "{name} is listed twice");
            assert!(["monotonic_counter.", "gauge."].iter().any(|kind| name.starts_with(kind)), "{name}");
        }
    }
}
