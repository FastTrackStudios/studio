//! A synthetic legato patch whose every timing can be read off the audio:
//! the proof patch for `timeline-notes.draft/1` (`docs/specs/clap-timeline-notes.md`).
//!
//! - **Transitions** (`Leg`, up and down, every interval 1–12, every
//!   lower note): a quiet tone from the sample's first frame to its
//!   measured arrival ([`TRANSITION_ARRIVAL_MS`]), then one frame at −1
//!   (the arrival spike), then silence. The first frame of the tone heard
//!   is where the transition started; the spike is where the note arrived.
//! - **Sustains** (`Sus`): silence with one frame at +0.5 at their measured
//!   arrival ([`SUSTAIN_ARRIVAL_MS`]): where a fresh note is heard.
//! - Every zone is rooted on its own note (one file shared by all), so no
//!   voice is resampled and every spike stays on its frame.
//!
//! The legato engine's velocity zones say 333 ms (slow, velocities 0–64)
//! and 100 ms (fast); the live version's transition is
//! [`LIVE_TRANSITION_MS`]. [`write`] lays it out in a folder.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The patch's sample rate.
pub const RATE: u32 = 48_000;
/// Where in a transition sample the new pitch arrives (ms).
pub const TRANSITION_ARRIVAL_MS: u32 = 250;
/// Where in a sustain sample its attack is heard (ms).
pub const SUSTAIN_ARRIVAL_MS: u32 = 20;
/// The live version's transition: key to arrival (ms).
pub const LIVE_TRANSITION_MS: u32 = 40;
/// The transition tone's level before its arrival.
pub const TONE: f32 = 0.25;

/// The patch on disk.
#[derive(Debug, Clone)]
pub struct LegatoPatch {
    pub folder: PathBuf,
    /// The library spec (zones, articulations, legato engine, live).
    pub spec: PathBuf,
}

fn frames(ms: u32) -> usize {
    (u64::from(ms) * u64::from(RATE) / 1000) as usize
}

fn wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| format!("{}: {e}", path.display()))?;
    for sample in samples {
        writer.write_sample(*sample).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())
}

/// The patch, written into `folder` (made if missing; its files replaced).
///
/// # Errors
///
/// When a file can't be written.
pub fn write(folder: &Path) -> Result<LegatoPatch, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let arrival = frames(TRANSITION_ARRIVAL_MS);
    let mut transition: Vec<f32> = (0..arrival)
        .map(|i| (i as f32 / RATE as f32 * 440.0 * std::f32::consts::TAU).sin() * TONE)
        .collect();
    transition.push(-1.0);
    transition.extend(std::iter::repeat_n(0.0, frames(50)));
    wav(&folder.join("transition.wav"), &transition)?;
    let mut sustain = vec![0.0f32; frames(2_000)];
    sustain[frames(SUSTAIN_ARRIVAL_MS)] = 0.5;
    wav(&folder.join("sustain.wav"), &sustain)?;

    let mut zones = String::new();
    for key in 0..=127u8 {
        let _ = writeln!(
            zones,
            "    {{ file sustain.wav, key_min {key}, key_max {key}, root_key {key}, articulation Sus, arrival_ms {SUSTAIN_ARRIVAL_MS} }}"
        );
    }
    for named in 24..=108u8 {
        for interval in 1..=12u8 {
            for direction in ["up", "down"] {
                let _ = writeln!(
                    zones,
                    "    {{ file transition.wav, key_min {named}, key_max {named}, root_key {named}, articulation Leg, direction {direction}, interval {interval}, arrival_ms {TRANSITION_ARRIVAL_MS} }}"
                );
            }
        }
    }
    let spec = format!(
        r#"name ProofLegato
articulations (
    {{ id Sus, label Sustain, kind @Sustain, rr 1 }}
    {{ id Leg, label Legato,  kind @Legato,  rr 1, directional true }}
)
legato_engine {{
    expressive {{
        zones (
            {{vel_range (0 64),   label slow, delay_ms 333}}
            {{vel_range (65 127), label fast, delay_ms 100}}
        )
    }}
    low_latency {{
        zones ( {{vel_range (0 127), label fast, delay_ms 100}} )
    }}
}}
live {{ transition_ms {LIVE_TRANSITION_MS} }}
zones (
{zones})
"#
    );
    let path = folder.join("library.styx");
    std::fs::write(&path, spec).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(LegatoPatch {
        folder: folder.to_path_buf(),
        spec: path,
    })
}

/// The level of the arrival spikes in `left`: its most negative sample
/// (every gain the engine applies scales tone and spike alike).
fn spike_level(left: &[f32]) -> f32 {
    left.iter().fold(0.0f32, |low, x| low.min(*x)).abs()
}

/// Where in `audio` (interleaved stereo, left read) each transition
/// arrived: the frames of its spikes (below half the deepest; the tone
/// before one is a quarter of it).
#[must_use]
pub fn arrivals(audio: &[f32]) -> Vec<usize> {
    let left: Vec<f32> = audio.iter().step_by(2).copied().collect();
    let level = spike_level(&left);
    let mut out = Vec::new();
    if level == 0.0 {
        return out;
    }
    let mut i = 0;
    while i < left.len() {
        if left[i] < -0.5 * level {
            // The spike's own frame: the most negative of its run.
            let mut best = i;
            while i < left.len() && left[i] < -0.3 * level {
                if left[i] < left[best] {
                    best = i;
                }
                i += 1;
            }
            out.push(best);
        }
        i += 1;
    }
    out
}

/// Where each transition's tone started: the first frame of the stretch
/// of sound that ends in each arrival spike.
#[must_use]
pub fn transition_starts(audio: &[f32]) -> Vec<usize> {
    let left: Vec<f32> = audio.iter().step_by(2).copied().collect();
    let level = spike_level(&left);
    arrivals(audio)
        .into_iter()
        .map(|arrival| {
            // Back from the spike while the tone sounds (a silent gap of
            // more than 2 ms ends it: the tone crosses zero for a frame or
            // two, never longer).
            let quiet = frames(2).max(1);
            let mut start = arrival;
            let mut silent = 0;
            let mut i = arrival;
            while i > 0 {
                i -= 1;
                // Tone (a quarter of the spike), not a sustain's spike.
                if left[i].abs() > level * 1e-4 && left[i] < 0.4 * level {
                    start = i;
                    silent = 0;
                } else {
                    silent += 1;
                    if silent > quiet {
                        break;
                    }
                }
            }
            start
        })
        .collect()
}
