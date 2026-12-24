//! The performance meter and the audio health (`performance-meter`'s
//! values) from what the engine measures: each processor's block meter
//! (`architect::rt`), the whole graph's, how late the device woke the
//! real-time thread, and the device's xruns.
//!
//! The engine hands over [`Reading`]s, one per meter, each said to be the
//! graph's, the wake-up lateness, or part of a track ([`Part`]); these are
//! pure functions of them, so they're tested without a device.
//!
//! What isn't measured is 0: the process's CPU of all cores, disk and
//! memory, the render ahead (the engine doesn't render ahead), the audio
//! sources' memory. A meter counts from the engine's start, so the
//! health's interval is from the last reading ([`Health`] keeps it), and
//! its worst block is the worst since start.

use architect::rt::BlockStats;
use performance_meter::{AudioHealth, PerformanceMeter, TrackLoad};

/// What a meter measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The whole block: everything the real-time thread did.
    Graph,
    /// How late the device woke the thread, against a block's time.
    Lateness,
    /// One of a track's effects.
    Effect { track: u64 },
    /// One of a track's players (its items read, resampled, stretched)
    /// or its fader.
    Media { track: u64 },
    /// The transport, the metronome, an outlet, the master: no track's.
    Other,
}

/// One meter's numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub part: Part,
    pub stats: BlockStats,
    pub latency_frames: u32,
}

/// The device as it's running.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Device {
    /// Frames in a block, and the rate.
    pub block_frames: u32,
    pub rate_hz: u32,
    /// Xruns since it opened.
    pub xruns: u64,
}

impl Device {
    /// A block's time, ms.
    pub fn block_ms(&self) -> f64 {
        if self.rate_hz == 0 {
            0.0
        } else {
            f64::from(self.block_frames) / f64::from(self.rate_hz) * 1_000.0
        }
    }
}

/// A track of the song, in its order.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub id: u64,
    pub name: String,
}

fn of(readings: &[Reading], part: Part) -> Option<BlockStats> {
    readings.iter().find(|reading| reading.part == part).map(|reading| reading.stats)
}

/// The performance meter: the graph's load and the device's counts, and
/// each track's effects and media, of one core (a block's load is its
/// time against the block's: 100 is all of one core's time).
pub fn meter(version: u64, song: &str, tracks: &[Track], readings: &[Reading], device: Device, cores: u32) -> PerformanceMeter {
    let graph = of(readings, Part::Graph).unwrap_or_default();
    let loads = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let effects = readings.iter().filter(|r| r.part == Part::Effect { track: track.id });
            let media = readings.iter().filter(|r| r.part == Part::Media { track: track.id });
            TrackLoad {
                track: track.id,
                name: track.name.clone(),
                index: u32::try_from(index).unwrap_or(u32::MAX),
                fx_cpu_pct: effects.clone().map(|r| r.stats.load_percent).sum(),
                media_cpu_pct: media.map(|r| r.stats.load_percent).sum(),
                fx_count: u32::try_from(effects.clone().count()).unwrap_or(u32::MAX),
                // A track's effects are in series: their delays add up.
                pdc_samples: effects.map(|r| r.latency_frames).sum(),
            }
        })
        .collect();
    PerformanceMeter {
        version,
        cores,
        rt_cpu_pct: graph.load_percent,
        rt_longest_ms: graph.max_micros / 1_000.0,
        block_ms: device.block_ms(),
        overruns: graph.over_budget,
        xruns: device.xruns,
        song: song.to_string(),
        tracks: loads,
        ..PerformanceMeter::default()
    }
}

/// The graph's workers as the health reads them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Workers {
    pub count: u32,
    /// What they were given, said as the health says it.
    pub priority: String,
    /// The audio callback's thread's.
    pub audio_priority: String,
    /// Blocks, all told, the real-time thread waited for a worker.
    pub waits: u64,
    /// The longest wait since the last reading, ns.
    pub longest_wait_ns: u64,
}

/// The counts the last health reading ended at.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Health {
    blocks: u64,
    total_micros: f64,
    over_budget: u64,
    late_wakes: u64,
    xruns: u64,
    worker_waits: u64,
}

impl Health {
    /// How the real-time thread kept up since the last reading, and the
    /// counts to start the next from; `None` when no block ran in it.
    /// A wake later than a whole block is a dropout: the xruns are the
    /// device's or the late wakes, whichever counted more.
    pub fn read(self, readings: &[Reading], device: Device) -> (Option<AudioHealth>, Health) {
        self.read_with(readings, device, &Workers::default())
    }

    /// [`read`](Self::read), with what the graph's workers cost the
    /// real-time thread in the interval and the priority they run at.
    pub fn read_with(self, readings: &[Reading], device: Device, workers: &Workers) -> (Option<AudioHealth>, Health) {
        let graph = of(readings, Part::Graph).unwrap_or_default();
        let late = of(readings, Part::Lateness).unwrap_or_default();
        let now = Health {
            blocks: graph.blocks,
            total_micros: graph.mean_micros * graph.blocks as f64,
            over_budget: graph.over_budget,
            late_wakes: late.over_budget,
            xruns: device.xruns,
            worker_waits: workers.waits,
        };
        let blocks = now.blocks.saturating_sub(self.blocks);
        if blocks == 0 {
            return (None, now);
        }
        let health = AudioHealth {
            blocks,
            frames: device.block_frames,
            budget_ms: device.block_ms(),
            mean_ms: (now.total_micros - self.total_micros).max(0.0) / blocks as f64 / 1_000.0,
            peak_ms: graph.max_micros / 1_000.0,
            over_budget: now.over_budget.saturating_sub(self.over_budget),
            xruns: now
                .xruns
                .saturating_sub(self.xruns)
                .max(now.late_wakes.saturating_sub(self.late_wakes)),
            workers: workers.count,
            worker_priority: workers.priority.clone(),
            audio_priority: workers.audio_priority.clone(),
            worker_waits: now.worker_waits.saturating_sub(self.worker_waits),
            worker_wait_max_ms: workers.longest_wait_ns as f64 / 1e6,
            ..AudioHealth::default()
        };
        (Some(health), now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(blocks: u64, load_percent: f64, mean_micros: f64, max_micros: f64, over_budget: u64) -> BlockStats {
        BlockStats {
            blocks,
            load_percent,
            mean_micros,
            max_micros,
            over_budget,
            ..BlockStats::default()
        }
    }

    fn reading(part: Part, stats: BlockStats, latency_frames: u32) -> Reading {
        Reading {
            part,
            stats,
            latency_frames,
        }
    }

    const DEVICE: Device = Device {
        block_frames: 480,
        rate_hz: 48_000,
        xruns: 0,
    };

    #[test]
    fn each_track_s_effects_and_media_add_up_and_its_effects_delays_too() {
        let readings = [
            reading(Part::Graph, stats(100, 30.0, 3_000.0, 9_000.0, 2), 0),
            reading(Part::Effect { track: 1 }, stats(100, 10.0, 0.0, 0.0, 0), 64),
            reading(Part::Effect { track: 1 }, stats(100, 5.0, 0.0, 0.0, 0), 32),
            reading(Part::Media { track: 1 }, stats(100, 2.0, 0.0, 0.0, 0), 0),
            reading(Part::Media { track: 2 }, stats(100, 7.0, 0.0, 0.0, 0), 0),
            reading(Part::Other, stats(100, 50.0, 0.0, 0.0, 0), 0),
        ];
        let tracks = [
            Track {
                id: 1,
                name: "Kick".into(),
            },
            Track {
                id: 2,
                name: "Bass".into(),
            },
        ];
        let meter = meter(4, "Song", &tracks, &readings, DEVICE, 8);
        assert_eq!(
            (meter.rt_cpu_pct, meter.rt_longest_ms, meter.block_ms, meter.overruns),
            (30.0, 9.0, 10.0, 2)
        );
        let kick = &meter.tracks[0];
        assert_eq!(
            (kick.fx_cpu_pct, kick.media_cpu_pct, kick.fx_count, kick.pdc_samples),
            (15.0, 2.0, 2, 96)
        );
        assert_eq!(
            (meter.tracks[1].index, meter.tracks[1].media_cpu_pct, meter.tracks[1].fx_count),
            (1, 7.0, 0)
        );
        assert_eq!(meter.tracks_by(performance_meter::TrackSort::Cpu, Some(1))[0].name, "Kick");
    }

    #[test]
    fn the_health_is_of_the_blocks_since_the_last_reading() {
        let at = |blocks, mean, over, late, xruns| {
            (
                [
                    reading(Part::Graph, stats(blocks, 0.0, mean, 12_000.0, over), 0),
                    reading(Part::Lateness, stats(blocks, 0.0, 0.0, 0.0, late), 0),
                ],
                Device { xruns, ..DEVICE },
            )
        };
        let (readings, device) = at(100, 2_000.0, 1, 0, 0);
        let (first, health) = Health::default().read(&readings, device);
        let first = first.expect("blocks ran");
        assert_eq!(
            (first.blocks, first.mean_ms, first.budget_ms, first.over_budget),
            (100, 2.0, 10.0, 1)
        );
        // 100 more blocks averaging 4 ms: the mean of all 200 is 3 ms.
        let (readings, device) = at(200, 3_000.0, 4, 2, 1);
        let (second, health) = health.read(&readings, device);
        let second = second.unwrap();
        assert_eq!((second.blocks, second.mean_ms, second.over_budget, second.xruns), (100, 4.0, 3, 2));
        assert!(second.dropped_out());
        assert_eq!(health.read(&readings, device).0, None, "nothing ran since");
    }

    /// The workers' waits are the interval's, their longest wait in ms, and
    /// what priority they run at is said as given.
    #[test]
    fn the_workers_waits_are_of_the_interval_and_their_priority_is_said() {
        let readings = |blocks| [reading(Part::Graph, stats(blocks, 0.0, 1_000.0, 2_000.0, 0), 0)];
        let workers = |waits, longest_wait_ns| Workers {
            count: 3,
            priority: "time-constraint ×3".into(),
            audio_priority: "the device's".into(),
            waits,
            longest_wait_ns,
        };
        let (first, health) = Health::default().read_with(&readings(100), DEVICE, &workers(7, 250_000));
        let first = first.unwrap();
        assert_eq!((first.workers, first.worker_waits, first.worker_wait_max_ms), (3, 7, 0.25));
        assert_eq!(
            (first.worker_priority.as_str(), first.audio_priority.as_str()),
            ("time-constraint ×3", "the device's")
        );
        let (second, _) = health.read_with(&readings(200), DEVICE, &workers(10, 40_000));
        let second = second.unwrap();
        assert_eq!((second.worker_waits, second.worker_wait_max_ms), (3, 0.04));
    }
}
