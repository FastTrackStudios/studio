//! The engine's own readings, as values: the performance meter (old
//! `SESSION_PERF`, REAPER's meter: the engine and each track) and the audio
//! health (old `SESSION_AUDIO`: how the audio callback and the render ahead
//! kept up over the last two seconds, and what the audio sources hold).
//!
//! Neither is state anyone changes: the engine measures them and anyone
//! reads them (a window twice a second, an agent asking). They're never in
//! the project document or synced; they're the engine's, as its device
//! `audio_device::Status` is. The one rule here is [`PerformanceMeter::tracks_by`]:
//! the meter's sort and limit.
//!
//! Fields, units and meanings from `engine-listen/src/perf_meter.rs` and
//! `SESSION_AUDIO`'s answer (`engine-runtime`'s `AudioHealth`) at
//! `6985ad98f`. Of one core is 100 per core; `cpu_pct` is of all cores.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The performance meter: the engine as a whole, and every track of the
/// song it is playing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PerformanceMeter {
    /// Live sampler reads that found a missing chunk since process start.
    #[serde(default)]
    pub sampler_late_reads: u64,
    /// Counts up with every reading, so a reader knows it's new.
    pub version: u64,
    pub cores: u32,
    /// The engine's process, of all cores.
    pub cpu_pct: f64,
    /// The audio callback's render (RT CPU), of one core.
    pub rt_cpu_pct: f64,
    /// The render ahead's, of one core.
    pub ahead_cpu_pct: f64,
    /// The longest block of the last two seconds, against a block's time.
    pub rt_longest_ms: f64,
    pub block_ms: f64,
    /// Since the engine started: blocks over their budget, the device's
    /// xruns, the time it went without audio, and blocks the render ahead
    /// played short.
    pub overruns: u64,
    pub xruns: u64,
    pub gap_ms: f64,
    pub ahead_short: u64,
    /// The engine's disk reads and writes, bytes a second.
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    /// The engine's resident memory; the system's available and total.
    pub ram_bytes: u64,
    pub system_free_bytes: u64,
    pub system_total_bytes: u64,
    /// The song the tracks are of.
    pub song: String,
    /// Every track, in the song's order.
    pub tracks: Vec<TrackLoad>,
}

/// One track's load.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackLoad {
    /// The track's id, as the project numbers it.
    pub track: u64,
    pub name: String,
    /// Its place in the song.
    pub index: u32,
    /// Its effects, of one core: past 100 the track alone can't keep up.
    pub fx_cpu_pct: f64,
    /// Its items (read, resampled, stretched), of one core.
    pub media_cpu_pct: f64,
    pub fx_count: u32,
    /// Its effects' delay compensation, samples.
    pub pdc_samples: u32,
}

/// How the meter orders its tracks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackSort {
    /// The song's order.
    #[default]
    Song,
    /// Heaviest effects first.
    Fx,
    /// Heaviest items first.
    Media,
    /// Heaviest both together first.
    Cpu,
}

impl PerformanceMeter {
    /// Its tracks in `sort`'s order, the first `limit` of them (all when
    /// none). Ties keep the song's order.
    pub fn tracks_by(&self, sort: TrackSort, limit: Option<usize>) -> Vec<&TrackLoad> {
        let key = |track: &TrackLoad| match sort {
            TrackSort::Song => 0.0,
            TrackSort::Fx => track.fx_cpu_pct,
            TrackSort::Media => track.media_cpu_pct,
            TrackSort::Cpu => track.fx_cpu_pct + track.media_cpu_pct,
        };
        let mut tracks: Vec<&TrackLoad> = self.tracks.iter().collect();
        tracks.sort_by(|a, b| key(b).total_cmp(&key(a)));
        tracks.truncate(limit.unwrap_or(usize::MAX));
        tracks
    }
}

/// How the audio callback and the render ahead kept up over an interval
/// (the last two seconds). None before the device has played.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioHealth {
    /// Live sampler reads that found a missing chunk since process start.
    #[serde(default)]
    pub sampler_late_reads: u64,
    /// Blocks rendered, and the device's block, frames.
    pub blocks: u64,
    pub frames: u32,
    /// A block's budget, and its render's mean and worst, ms.
    pub budget_ms: f64,
    pub mean_ms: f64,
    pub peak_ms: f64,
    /// Blocks over their budget, and blocks the device called xruns.
    pub over_budget: u64,
    pub xruns: u64,
    /// Time the device went without audio from the engine, ms: what a
    /// listener hears as a dropout, whatever the render's timing says.
    pub gap_ms: f64,
    /// Rendered ahead of the playhead now, ms (0 off or at rest), and how
    /// far it aims to be.
    pub ahead_ms: f64,
    pub ahead_aim_ms: f64,
    /// Blocks that found less rendered ahead than they needed, and the
    /// times it started again (a locate, play, a changed live set).
    pub ahead_underruns: u64,
    pub ahead_restarts: u64,
    /// Edits to tracks rendered ahead that took it back to just past the
    /// playhead, and the time played from before an edit while its own
    /// frames came, ms.
    pub ahead_rewinds: u64,
    pub ahead_stale_ms: f64,
    /// Its render time over the audio it rendered: past 1 it can't keep up.
    pub ahead_load: f64,
    /// The graph's workers beside the real-time thread, and the priority
    /// they were given ("audio workgroup ×7", "SCHED_FIFO 59 ×3", or
    /// "normal (why) ×3": never left unsaid).
    #[serde(default)]
    pub workers: u32,
    #[serde(default)]
    pub worker_priority: String,
    /// The audio callback's own thread: what it was given ("the device's"
    /// where the device's thread is real-time already, as CoreAudio's is).
    #[serde(default)]
    pub audio_priority: String,
    /// Blocks in which the real-time thread waited for a worker's step once
    /// its own were done, and the longest such wait, ms.
    #[serde(default)]
    pub worker_waits: u64,
    #[serde(default)]
    pub worker_wait_max_ms: f64,
    pub memory: SourceMemory,
    /// The slowest render of the interval and where its time went.
    #[serde(default)]
    pub worst: Option<WorstBlock>,
}

impl AudioHealth {
    /// Whether anyone heard a dropout in the interval.
    pub fn dropped_out(&self) -> bool {
        self.gap_ms > 0.0 || self.xruns > 0
    }
}

/// What the audio sources hold at the interval's end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SourceMemory {
    /// Distinct sources loaded (one per recording).
    pub sources: u32,
    /// Files mapped and their size: paged in around the playhead.
    pub mapped_files: u32,
    pub mapped_mb: f64,
    /// Proxies' decoded chunks, resident around the playhead.
    pub streamed_mb: f64,
    /// Media decoded whole.
    pub resident_mb: f64,
}

/// The slowest render of an interval, a device block or a chunk rendered
/// ahead, and where its time went, ms.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorstBlock {
    pub frames: u32,
    pub total_ms: f64,
    /// Getting the song's snapshot and the scratch: lock waits.
    pub snapshot_ms: f64,
    /// Waiting for the plugins.
    pub plugin_lock_ms: f64,
    /// Every track's items into its bus.
    pub items_ms: f64,
    /// Every track's effects.
    pub fx_ms: f64,
    pub slowest_fx_track: String,
    pub slowest_fx_ms: f64,
    pub slowest_items_track: String,
    pub slowest_items_ms: f64,
}

/// The JSON Schema of [`PerformanceMeter`].
pub fn meter_schema() -> schemars::Schema {
    schemars::schema_for!(PerformanceMeter)
}

/// The JSON Schema of [`AudioHealth`].
pub fn health_schema() -> schemars::Schema {
    schemars::schema_for!(AudioHealth)
}

#[cfg(test)]
mod tests {
    use alloc::{string::ToString, vec};

    use super::*;

    fn meter() -> PerformanceMeter {
        let track = |n: u32, fx, media| TrackLoad {
            track: u64::from(n),
            name: n.to_string(),
            index: n,
            fx_cpu_pct: fx,
            media_cpu_pct: media,
            ..TrackLoad::default()
        };
        PerformanceMeter {
            tracks: vec![track(0, 5.0, 1.0), track(1, 1.0, 9.0), track(2, 4.0, 4.0)],
            ..PerformanceMeter::default()
        }
    }

    fn order(tracks: Vec<&TrackLoad>) -> Vec<u32> {
        tracks.iter().map(|track| track.index).collect()
    }

    #[test]
    fn the_meter_sorts_heaviest_first_and_keeps_the_songs_order_by_default() {
        assert_eq!(order(meter().tracks_by(TrackSort::Song, None)), [0, 1, 2]);
        assert_eq!(order(meter().tracks_by(TrackSort::Fx, None)), [0, 2, 1]);
        assert_eq!(order(meter().tracks_by(TrackSort::Media, None)), [1, 2, 0]);
        assert_eq!(order(meter().tracks_by(TrackSort::Cpu, None)), [1, 2, 0]);
    }

    #[test]
    fn the_meter_gives_at_most_its_limit() {
        assert_eq!(order(meter().tracks_by(TrackSort::Cpu, Some(1))), [1]);
        assert_eq!(meter().tracks_by(TrackSort::Song, Some(0)).len(), 0);
    }

    #[test]
    fn a_dropout_is_a_gap_or_an_xrun() {
        assert!(!AudioHealth::default().dropped_out());
        assert!(
            AudioHealth {
                gap_ms: 3.0,
                ..AudioHealth::default()
            }
            .dropped_out()
        );
        assert!(
            AudioHealth {
                xruns: 1,
                ..AudioHealth::default()
            }
            .dropped_out()
        );
    }

    #[test]
    fn the_readings_read_as_json() {
        let sort: TrackSort = serde_json::from_str(r#""media""#).unwrap();
        assert_eq!(sort, TrackSort::Media);
        let health = AudioHealth {
            worst: Some(WorstBlock::default()),
            ..AudioHealth::default()
        };
        let back: AudioHealth = serde_json::from_str(&serde_json::to_string(&health).unwrap()).unwrap();
        assert_eq!(back, health);
        assert!(meter_schema().as_object().is_some() && health_schema().as_object().is_some());
    }
}
