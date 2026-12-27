//! A render as it goes, then as it went: what the Render window shows live
//! and what an agent polls ([`RenderReport`]), each file's measurements
//! over time ([`Series`]) and as numbers ([`FileStats`], REAPER's render
//! statistics: peak, clips, the loudest momentary and short-term loudness,
//! integrated loudness and its range), and the format line
//! ([`format_line`]). Values only: the engine measures them.

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Channels, FileType, Format, RenderMix, Sample};

/// Which render, by its number (from 1, per engine).
pub type RenderId = u64;

/// Where a render is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// Rendering file `file` (by index in [`RenderReport::files`]).
    Running { file: usize },
    /// Every file written.
    Finished,
    /// Stopped by a failure: the file being written is left unwritten.
    Failed { why: String },
    /// Stopped when asked: the file being written is left unwritten.
    Cancelled,
}

impl Phase {
    /// Whether the render is still going.
    #[must_use]
    pub fn running(&self) -> bool {
        matches!(self, Phase::Running { .. })
    }
}

/// The master as the render meters it, per channel (one for mono), dBFS:
/// the level of what was just rendered, the highest since the render
/// started, and whether anything went over full scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Meter {
    pub level_db: Vec<f64>,
    pub hold_db: Vec<f64>,
    pub clipped: bool,
}

impl Meter {
    /// Nothing heard yet, on `channels` channels.
    #[must_use]
    pub fn silent(channels: usize) -> Meter {
        Meter {
            level_db: alloc::vec![crate::SILENCE; channels],
            hold_db: alloc::vec![crate::SILENCE; channels],
            clipped: false,
        }
    }
}

/// One file's audio over time, a slice at a time ([`Series::slice_s`]
/// seconds each, the last one shorter): each channel's highest and lowest
/// sample (linear, −1 to 1 and past it when it clips), which slices clip,
/// and, once the file is measured, its momentary (400 ms) and short-term
/// (3 s) loudness at each slice's end, LUFS.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Series {
    pub slice_s: f64,
    /// Per slice, per channel: `[highest, lowest]`.
    pub peaks: Vec<Vec<[f32; 2]>>,
    /// The slices holding a sample over full scale, by index.
    pub clipped: Vec<u32>,
    #[serde(default)]
    pub momentary: Vec<f32>,
    #[serde(default)]
    pub short_term: Vec<f32>,
}

/// A file's measurements (REAPER's render statistics), each by EBU R128 /
/// ITU-R BS.1770-4 where it's loudness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileStats {
    /// The highest sample, dBFS (past 0 when it clips).
    pub peak_dbfs: f64,
    /// The highest inter-sample peak, dBTP (4× oversampled).
    pub true_peak_dbtp: f64,
    /// Samples over full scale.
    pub clips: u64,
    /// The loudest momentary (400 ms) loudness, LUFS.
    pub max_momentary_lufs: f64,
    /// The loudest short-term (3 s) loudness, LUFS.
    pub max_short_term_lufs: f64,
    /// Integrated loudness, LUFS (gated).
    pub integrated_lufs: f64,
    /// Loudness range, LU, and where it lies: from `range_low_lufs` to
    /// `range_low_lufs + range_lu`.
    pub range_lu: f64,
    pub range_low_lufs: f64,
}

/// A region or a marker inside a file, its times from the file's start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileMark {
    pub name: String,
    pub at_s: f64,
    /// A region's end; none for a marker.
    #[serde(default)]
    pub end_s: Option<f64>,
}

/// One file of a render.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileReport {
    /// Offline effects that passed dry, including track and song position.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub losses: Vec<String>,
    /// Where it's written, from the song's folder (`Renders/Song.wav`).
    pub path: String,
    /// Its length, seconds.
    pub length_s: f64,
    /// Its audio over time: growing while it renders (at the mix's rate,
    /// before normalising), then the written file's, measured.
    pub series: Series,
    /// Once written, what it measures.
    #[serde(default)]
    pub stats: Option<FileStats>,
    /// The song's regions and markers over it.
    #[serde(default)]
    pub marks: Vec<FileMark>,
}

/// A render, live and after: what was asked, its files, where it is, how
/// long it took and how fast, and the master's meter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RenderReport {
    pub id: RenderId,
    /// What was asked.
    pub request: RenderMix,
    /// The format as a line: `WAV: 24bit PCM, 48000Hz, 2ch, 2304kbps`.
    pub format: String,
    /// The song's folder, which the files' paths are from.
    pub folder: String,
    pub files: Vec<FileReport>,
    pub phase: Phase,
    /// How far through, 0 to 1, by frames.
    pub progress: f64,
    /// Seconds since it started (to when it stopped, once it has).
    pub elapsed_s: f64,
    /// Seconds of audio rendered.
    pub rendered_s: f64,
    pub meter: Meter,
    /// Where the report is kept beside the files, once it's finished
    /// (`Renders/Song.render.json`), from the song's folder.
    #[serde(default)]
    pub saved: Option<String>,
}

impl RenderReport {
    /// How many times faster than playing it: rendered seconds over
    /// elapsed. None before anything is rendered.
    #[must_use]
    pub fn realtime(&self) -> Option<f64> {
        (self.elapsed_s > 0.0 && self.rendered_s > 0.0).then(|| self.rendered_s / self.elapsed_s)
    }

    /// The report without its series (each file's audio over time): what
    /// an agent polling for progress and the numbers wants, a few hundred
    /// bytes instead of hundreds of kilobytes.
    #[must_use]
    pub fn without_series(self) -> RenderReport {
        self.with_series_of(None)
    }

    /// The report with file `keep`'s series alone (none: no file's).
    #[must_use]
    pub fn with_series_of(mut self, keep: Option<usize>) -> RenderReport {
        for (n, file) in self.files.iter_mut().enumerate() {
            if Some(n) != keep {
                file.series = Series {
                    slice_s: file.series.slice_s,
                    ..Series::default()
                };
            }
        }
        self
    }

    /// The status line: `Rendering 2 of 3, 41%`, `Finished in 0:35 (7.9x
    /// realtime)`, `Failed: why`, `Cancelled after 0:12`.
    #[must_use]
    pub fn status(&self) -> String {
        let taken = clock(self.elapsed_s);
        match &self.phase {
            Phase::Running { file } => {
                let percent = (self.progress.clamp(0.0, 1.0) * 100.0) as u32;
                if self.files.len() > 1 {
                    format!("Rendering {} of {}, {percent}%", file + 1, self.files.len())
                } else {
                    format!("Rendering, {percent}%")
                }
            }
            Phase::Finished => match self.realtime() {
                Some(times) => format!("Finished in {taken} ({}x realtime)", tenths(times)),
                None => format!("Finished in {taken}"),
            },
            Phase::Failed { why } => format!("Failed: {why}"),
            Phase::Cancelled => format!("Cancelled after {taken}"),
        }
    }
}

/// Seconds as `m:ss`.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let whole = if seconds.is_finite() && seconds > 0.0 {
        (seconds + 0.5) as u64
    } else {
        0
    };
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// A number to one place (`7.9`), without `f64::round` (not in `core`).
fn tenths(n: f64) -> String {
    let tenths = if n.is_finite() && n > 0.0 { (n * 10.0 + 0.5) as u64 } else { 0 };
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The format as REAPER's render window says it: `WAV: 24bit PCM,
/// 48000Hz, 2ch, 2304kbps` (`32bit FP` for float).
#[must_use]
pub fn format_line(format: Format) -> String {
    let kind = match format.file_type {
        FileType::Wav => "WAV",
        FileType::Aiff => "AIFF",
        FileType::Flac => "FLAC",
    };
    let (bits, sample) = match format.sample {
        Sample::Int16 => (16, "PCM"),
        Sample::Int24 => (24, "PCM"),
        Sample::Int32 => (32, "PCM"),
        Sample::Float32 => (32, "FP"),
    };
    let channels = match format.channels {
        Channels::Mono => 1,
        Channels::Stereo => 2,
    };
    let kbps = u64::from(format.sample_rate) * bits * channels / 1000;
    format!("{kind}: {bits}bit {sample}, {}Hz, {channels}ch, {kbps}kbps", format.sample_rate)
}
