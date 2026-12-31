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
//! decides where spans, events and metrics go. [`privacy`] (the `choice`
//! feature, which `setup` turns on) is the person's choice about it.
#![cfg_attr(not(feature = "choice"), no_std)]

/// Held by a test that spawns a process, and by a test that needs a port nobody
/// listens on: a child holds a copy of every open socket between `fork` and
/// `exec`, so a listener dropped in that window would still answer (it flaked
/// 4 runs in 40 before this).
#[cfg(all(test, feature = "setup"))]
// layout:allow(static) the tests of one process share it; a lock is the point
pub(crate) static SPAWN_AND_SOCKETS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(feature = "setup")]
pub mod crash;
#[cfg(feature = "setup")]
pub mod hitch;
#[cfg(feature = "choice")]
pub mod privacy;
#[cfg(feature = "setup")]
pub mod setup;
#[cfg(feature = "setup")]
pub mod withheld;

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
    /// Continuous gaps heard since the output opened, including short Guard feeds.
    pub const OUTPUT_DROPOUTS: &str = "gauge.output_dropouts";

    // ── a song on another machine, a listener every ten seconds, split by
    // `end` ("home" or "away") and `route` ("direct" or "relay") ──
    /// From home making a frame to it being heard, in milliseconds.
    pub const REMOTE_DELAY_MS: &str = "histogram.remote_delay_ms";
    /// There and back on the line, in milliseconds.
    pub const REMOTE_ROUND_TRIP_MS: &str = "histogram.remote_round_trip_ms";
    /// Times the sound broke off because none had come in time.
    pub const REMOTE_BREAKS: &str = "monotonic_counter.remote_breaks";
    /// Frames of silence those took.
    pub const REMOTE_LATE_FRAMES: &str = "monotonic_counter.remote_late_frames";
    /// Frames played twice rather than run dry.
    pub const REMOTE_REPEATED_FRAMES: &str = "monotonic_counter.remote_repeated_frames";
    /// Frames home couldn't send in time.
    pub const REMOTE_MISSED_FRAMES: &str = "monotonic_counter.remote_missed_frames";

    // ── the lights: what their safety rules held back since the last
    // report, a fixture for a frame counted once; nothing held, no event ──
    /// Flashes over the strobe ceiling.
    pub const LIGHT_FLASHES_HELD: &str = "monotonic_counter.light_flashes_held";
    /// Moving heads asked to point where they may not, stopped at the edge.
    pub const LIGHT_HEADS_STOPPED: &str = "monotonic_counter.light_heads_stopped";
    /// Moving heads kept dark: past a keep-out zone, or with nowhere to point.
    pub const LIGHT_HEADS_DARK: &str = "monotonic_counter.light_heads_dark";

    // ── the song, worked on: one event per operation, split by its
    // `outcome` (and, failed, its `error.reason`) ──
    /// Songs prepared by the golden template (`outcome`: `prepared`,
    /// `unchanged`, `failed`).
    pub const SONG_PREPARES: &str = "monotonic_counter.song_prepares";
    /// How long preparing a song took, in milliseconds.
    pub const SONG_PREPARE_MS: &str = "histogram.song_prepare_ms";
    /// Another copy of a song brought into it (`outcome`: `merged`,
    /// `refused`).
    pub const SONG_COPIES_MERGED: &str = "monotonic_counter.song_copies_merged";
    /// Tracks recoloured by their names (a rename, or a song built from names).
    pub const TRACKS_RECOLOURED: &str = "monotonic_counter.tracks_recoloured";

    // ── who works on what (`session::claims`) ──
    /// Claims taken (`strength`: `soft`, `hard`).
    pub const SESSION_CLAIMS: &str = "monotonic_counter.session_claims";
    /// Edits refused for somebody else's claim or their hand on the control.
    pub const SESSION_CLAIMS_REFUSED: &str = "monotonic_counter.session_claims_refused";
    /// Claims ended by somebody other than their holder.
    pub const SESSION_CLAIMS_BROKEN: &str = "monotonic_counter.session_claims_broken";

    // ── a screen: one event a second from each window (the guide's
    // `observability/screens.md`), histograms because several windows
    // report, split by `platform`, never by person ──
    /// Time from showing a large edit to syncing its recovery file.
    pub const UI_RECOVERY_MS: &str = "histogram.ui_recovery_ms";
    /// Displayed history keys awaiting a disk confirmation.
    pub const UI_DOCUMENT_LAG_STEPS: &str = "histogram.ui_document_lag_steps";
    /// Age in milliseconds of the oldest unconfirmed history key.
    pub const UI_DOCUMENT_LAG_MS: &str = "histogram.ui_document_lag_ms";
    /// Frames the window drew in the last second.
    pub const UI_FRAMES: &str = "histogram.ui_frames";
    /// The usual time between frames, in milliseconds (the median).
    pub const UI_FRAME_MS: &str = "histogram.ui_frame_ms";
    /// Time between frames at the 95th percentile.
    pub const UI_FRAME_P95_MS: &str = "histogram.ui_frame_p95_ms";
    /// Presents per second, including intervals when the window didn't draw.
    pub const UI_FPS: &str = "histogram.ui_fps";
    /// Root component renders per second.
    pub const UI_RENDERS_PER_SECOND: &str = "histogram.ui_renders_per_second";
    /// Incoming session messages per second.
    pub const UI_MESSAGES_PER_SECOND: &str = "histogram.ui_messages_per_second";
    /// 99 in 100 frames came sooner than this, in milliseconds.
    pub const UI_FRAME_P99_MS: &str = "histogram.ui_frame_p99_ms";
    /// The longest time between frames, in milliseconds.
    pub const UI_FRAME_MAX_MS: &str = "histogram.ui_frame_max_ms";
    /// Frames that took half again as long as usual: each a visible stutter.
    pub const UI_LONG_FRAMES: &str = "histogram.ui_long_frames";
    /// How many times the window's root re-rendered.
    pub const UI_RENDERS: &str = "histogram.ui_renders";
    /// Frames (messages) the window took in from the session.
    pub const UI_MESSAGES_IN: &str = "histogram.ui_messages_in";

    // ── the arrangement, inside the screen's report: its canvas's frames
    // and the view's own work, what a slow arrangement frame is made of ──
    /// Frames the arrangement's canvas painted.
    pub const UI_ARRANGEMENT_PAINTED: &str = "histogram.ui_arrangement_painted";
    /// Frames it drew from what the last one drew (nothing moved).
    pub const UI_ARRANGEMENT_REUSED: &str = "histogram.ui_arrangement_reused";
    /// How long painting it usually took, in milliseconds (the median).
    pub const UI_ARRANGEMENT_PAINT_MS: &str = "histogram.ui_arrangement_paint_ms";
    /// The longest it took, in milliseconds.
    pub const UI_ARRANGEMENT_PAINT_MAX_MS: &str = "histogram.ui_arrangement_paint_max_ms";
    /// Pages it recorded: what its frames couldn't take from what they kept.
    pub const UI_ARRANGEMENT_PAGES_RECORDED: &str = "histogram.ui_arrangement_pages_recorded";
    /// Pages it placed from a recording at another size, stretched, to record on a later frame.
    pub const UI_ARRANGEMENT_PAGES_STRETCHED: &str = "histogram.ui_arrangement_pages_stretched";
    /// Waveform columns it read from peaks.
    pub const UI_ARRANGEMENT_WAVE_COLUMNS: &str = "histogram.ui_arrangement_wave_columns";
    /// Times the arrangement view rendered.
    pub const UI_ARRANGEMENT_RENDERS: &str = "histogram.ui_arrangement_renders";
    /// How long a render usually took, in milliseconds (the median).
    pub const UI_ARRANGEMENT_RENDER_MS: &str = "histogram.ui_arrangement_render_ms";
    /// The longest render, in milliseconds.
    pub const UI_ARRANGEMENT_RENDER_MAX_MS: &str = "histogram.ui_arrangement_render_max_ms";
    /// The longest its geometry took to publish, in milliseconds.
    pub const UI_ARRANGEMENT_PUBLISH_MAX_MS: &str = "histogram.ui_arrangement_publish_max_ms";
    /// Times its canvas's lanes were laid out again (an edit, never a move of the view).
    pub const UI_ARRANGEMENT_LANES_BUILT: &str = "histogram.ui_arrangement_lanes_built";

    // ── the mixer, inside the screen's report: its canvas's frames ──
    /// Frames the mixer's canvas painted.
    pub const UI_MIXER_PAINTED: &str = "histogram.ui_mixer_painted";
    /// Frames it drew from what the last one drew.
    pub const UI_MIXER_REUSED: &str = "histogram.ui_mixer_reused";
    /// How long painting it usually took, in milliseconds (the median).
    pub const UI_MIXER_PAINT_MS: &str = "histogram.ui_mixer_paint_ms";
    /// The longest it took, in milliseconds.
    pub const UI_MIXER_PAINT_MAX_MS: &str = "histogram.ui_mixer_paint_max_ms";
    /// Strip pages it recorded (a strip new on screen, or changed).
    pub const UI_MIXER_PAGES_RECORDED: &str = "histogram.ui_mixer_pages_recorded";

    // ── the MIDI editor, inside the screen's report: its canvas's frames ──
    /// Frames the MIDI editor's canvas painted.
    pub const UI_MIDI_PAINTED: &str = "histogram.ui_midi_painted";
    /// Frames it drew from what the last one drew.
    pub const UI_MIDI_REUSED: &str = "histogram.ui_midi_reused";
    /// How long painting it usually took, in milliseconds (the median).
    pub const UI_MIDI_PAINT_MS: &str = "histogram.ui_midi_paint_ms";
    /// The longest it took, in milliseconds.
    pub const UI_MIDI_PAINT_MAX_MS: &str = "histogram.ui_midi_paint_max_ms";
    /// Pages it recorded (a note, a key or a row new on screen, or changed).
    pub const UI_MIDI_PAGES_RECORDED: &str = "histogram.ui_midi_pages_recorded";

    // ── the audio editor, inside the screen's report: its lanes' frames ──
    /// Frames its lanes were painted afresh.
    pub const UI_AUDIO_PAINTED: &str = "histogram.ui_audio_painted";
    /// How long painting them usually took, in milliseconds (the median).
    pub const UI_AUDIO_PAINT_MS: &str = "histogram.ui_audio_paint_ms";
    /// The longest it took, in milliseconds.
    pub const UI_AUDIO_PAINT_MAX_MS: &str = "histogram.ui_audio_paint_max_ms";

    /// Every name above, for the test that keeps them unique and well formed.
    pub const ALL: &[&str] = &[
        ENGINE_STARTS,
        ENGINE_START_MS,
        SESSION_CLAIMS,
        SESSION_CLAIMS_REFUSED,
        SESSION_CLAIMS_BROKEN,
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
        OUTPUT_DROPOUTS,
        REMOTE_DELAY_MS,
        REMOTE_ROUND_TRIP_MS,
        REMOTE_BREAKS,
        REMOTE_LATE_FRAMES,
        REMOTE_REPEATED_FRAMES,
        REMOTE_MISSED_FRAMES,
        LIGHT_FLASHES_HELD,
        LIGHT_HEADS_STOPPED,
        LIGHT_HEADS_DARK,
        SONG_PREPARES,
        SONG_PREPARE_MS,
        SONG_COPIES_MERGED,
        TRACKS_RECOLOURED,
        UI_FRAMES,
        UI_RECOVERY_MS,
        UI_DOCUMENT_LAG_STEPS,
        UI_DOCUMENT_LAG_MS,
        UI_FRAME_MS,
        UI_FRAME_P95_MS,
        UI_FPS,
        UI_RENDERS_PER_SECOND,
        UI_MESSAGES_PER_SECOND,
        UI_FRAME_P99_MS,
        UI_FRAME_MAX_MS,
        UI_LONG_FRAMES,
        UI_RENDERS,
        UI_MESSAGES_IN,
        UI_ARRANGEMENT_PAINTED,
        UI_ARRANGEMENT_REUSED,
        UI_ARRANGEMENT_PAINT_MS,
        UI_ARRANGEMENT_PAINT_MAX_MS,
        UI_ARRANGEMENT_PAGES_RECORDED,
        UI_ARRANGEMENT_PAGES_STRETCHED,
        UI_ARRANGEMENT_WAVE_COLUMNS,
        UI_ARRANGEMENT_RENDERS,
        UI_ARRANGEMENT_RENDER_MS,
        UI_ARRANGEMENT_RENDER_MAX_MS,
        UI_ARRANGEMENT_PUBLISH_MAX_MS,
        UI_ARRANGEMENT_LANES_BUILT,
        UI_MIXER_PAINTED,
        UI_MIXER_REUSED,
        UI_MIXER_PAINT_MS,
        UI_MIXER_PAINT_MAX_MS,
        UI_MIXER_PAGES_RECORDED,
        UI_MIDI_PAINTED,
        UI_MIDI_REUSED,
        UI_MIDI_PAINT_MS,
        UI_MIDI_PAINT_MAX_MS,
        UI_MIDI_PAGES_RECORDED,
        UI_AUDIO_PAINTED,
        UI_AUDIO_PAINT_MS,
        UI_AUDIO_PAINT_MAX_MS,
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
