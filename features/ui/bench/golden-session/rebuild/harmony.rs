//! The song's harmony, bar by bar, read from the bass the session plays:
//! each bar's strongest pitch class (YIN over the bass's playing audio,
//! weighted by loudness), fitted to D minor (the key the owner's guitar
//! plan names: "the song's notes, D minor: D, F, A"). What the keys and
//! synth parts follow.
//!
//! Read on a machine with the audio and kept as `fixture/harmony.txt`, so
//! a rebuild without the audio writes the same parts.

use std::{collections::BTreeMap, path::Path};

use audio_item::AudioItem;
use pitch_detection_dsp::{YinConfig, YinDetector, hz_to_midi};
use project::{ProjectState, lanes::Owner};

/// A bar at 160 BPM in 4/4, seconds.
pub const BAR: f64 = 1.5;

/// Where the song starts (the IN region) and ends (OUT's end), seconds.
pub const SONG: (f64, f64) = (1.5, 277.5);

/// The file the harmony is kept in, in the fixture folder.
pub const FILE: &str = "harmony.txt";

/// D natural minor's pitch classes, in order from D.
const D_MINOR: [u8; 7] = [2, 4, 5, 7, 9, 10, 0];

/// How many bars the song has.
pub fn bars() -> usize {
    ((SONG.1 - SONG.0) / BAR).round() as usize
}

/// A chord: its root's pitch class and whether it's minor (a diminished
/// triad on E is read as E minor's root with a flat fifth: rare here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub root: u8,
    pub quality: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Major,
    Minor,
    Diminished,
}

impl Chord {
    /// The triad's pitch classes from the root.
    pub fn intervals(self) -> [u8; 3] {
        match self.quality {
            Quality::Major => [0, 4, 7],
            Quality::Minor => [0, 3, 7],
            Quality::Diminished => [0, 3, 6],
        }
    }

    /// Its name, spelt in D minor (B♭, not A♯).
    pub fn name(self) -> String {
        const NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];
        let suffix = match self.quality {
            Quality::Major => "",
            Quality::Minor => "m",
            Quality::Diminished => "dim",
        };
        format!("{}{suffix}", NAMES[usize::from(self.root % 12)])
    }

    fn parse(name: &str) -> Option<Chord> {
        const NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];
        let (root, quality) = if let Some(root) = name.strip_suffix("dim") {
            (root, Quality::Diminished)
        } else if let Some(root) = name.strip_suffix('m') {
            (root, Quality::Minor)
        } else {
            (name, Quality::Major)
        };
        let root = NAMES.iter().position(|n| *n == root)? as u8;
        Some(Chord { root, quality })
    }
}

/// The chord D minor builds on pitch class `root` (C♯ is A major's third:
/// read as A, the dominant).
pub fn in_d_minor(root: u8) -> Chord {
    let root = if root == 1 { 9 } else { root };
    let quality = match root {
        2 | 7 | 9 => Quality::Minor,
        4 => Quality::Diminished,
        5 | 10 | 0 => Quality::Major,
        // Off the scale: the nearest scale note's chord.
        other => return in_d_minor(nearest_in_d_minor(other)),
    };
    Chord { root, quality }
}

fn nearest_in_d_minor(pc: u8) -> u8 {
    *D_MINOR
        .iter()
        .min_by_key(|scale| {
            (i16::from(**scale) - i16::from(pc))
                .rem_euclid(12)
                .min((i16::from(pc) - i16::from(**scale)).rem_euclid(12))
        })
        .unwrap_or(&2)
}

/// Each bar's chord, read from the bass's playing audio under `song`
/// (the source song's folder). A bar with nothing pitched keeps the chord
/// before it (the first, D minor).
///
/// # Errors
/// A bass file doesn't read.
pub fn read(project: &ProjectState, song: &Path) -> Result<Vec<Chord>, String> {
    let bass = project
        .tracks
        .all()
        .iter()
        .find(|track| track.name == "Bass" && track.parent.is_none())
        .map(|track| track.id)
        .ok_or("no Bass folder")?;
    let parts: Vec<_> = project
        .tracks
        .all()
        .iter()
        .filter(|track| track.parent == Some(bass))
        .map(|track| track.id)
        .collect();
    let mut weights: Vec<[f64; 12]> = vec![[0.0; 12]; bars()];
    let mut loaded: BTreeMap<String, (Vec<f32>, u32)> = BTreeMap::new();
    for item in project.items.all().iter().filter(|item| parts.contains(&item.track) && !item.muted) {
        let Some(audio) = AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND) else {
            continue;
        };
        // Only where the track's comp plays this item's lane.
        let windows: Vec<(f64, f64)> = match (item.lane, project.compings.get(Owner::Track(item.track))) {
            (Some(lane), Some(comping)) => comping
                .segments()
                .iter()
                .filter(|segment| segment.lane == lane)
                .map(|segment| (segment.start.max(item.position), segment.end.min(item.end())))
                .filter(|(start, end)| end > start)
                .collect(),
            _ => vec![(item.position, item.end())],
        };
        if windows.is_empty() {
            continue;
        }
        if !loaded.contains_key(&audio.source.0) {
            let file = song.join(&audio.source.0);
            let samples = audio_files::load_mono_f32(&file, None, audio_files::ResampleQuality::default())
                .map_err(|why| format!("{}: {why}", file.display()))?;
            loaded.insert(audio.source.0.clone(), samples);
        }
        let (samples, rate) = &loaded[&audio.source.0];
        let rate_hz = f64::from(*rate);
        let mut yin = YinDetector::new(
            rate_hz,
            YinConfig {
                window: 4096,
                threshold: 0.15,
                min_hz: 30.0,
                max_hz: 400.0,
            },
        );
        let window = yin.window();
        let hop = window / 2;
        for (start, end) in windows {
            let mut at = start;
            while at + window as f64 / rate_hz <= end {
                let source = item.offset + (at - item.position) * item.rate;
                let first = (source * rate_hz) as usize;
                if let Some(frame) = samples.get(first..first + window) {
                    let frame: Vec<f64> = frame.iter().map(|s| f64::from(*s)).collect();
                    let found = yin.detect(&frame);
                    if let Some(hz) = found.f0_hz.filter(|_| found.aperiodicity < 0.2 && found.rms > 1e-3) {
                        let bar = ((at - SONG.0) / BAR).floor();
                        if bar >= 0.0 && (bar as usize) < weights.len() {
                            let pc = (hz_to_midi(hz).round() as i64).rem_euclid(12) as usize;
                            weights[bar as usize][pc] += found.rms;
                        }
                    }
                }
                at += hop as f64 / rate_hz;
            }
        }
    }
    let mut chords = Vec::with_capacity(weights.len());
    let mut last = in_d_minor(2);
    for bar in weights {
        let total: f64 = bar.iter().sum();
        let strongest = (0..12u8)
            .max_by(|a, b| bar[usize::from(*a)].total_cmp(&bar[usize::from(*b)]))
            .unwrap_or(2);
        if total > 0.0 {
            last = in_d_minor(strongest);
        }
        chords.push(last);
    }
    Ok(chords)
}

/// The harmony as the fixture keeps it: a line a bar.
pub fn to_text(chords: &[Chord]) -> String {
    let mut text = String::from(
        "# Unbreakable's harmony, a bar a line (160 BPM, 4/4, from 1.5 s): each bar's strongest\n\
         # pitch class in the bass's playing audio, as D minor's chord on it. Made by `just golden`\n\
         # where the audio is; read from here where it isn't.\n",
    );
    for (bar, chord) in chords.iter().enumerate() {
        text.push_str(&format!("{} {:.1} {}\n", bar + 1, SONG.0 + bar as f64 * BAR, chord.name()));
    }
    text
}

/// The harmony from its text.
///
/// # Errors
/// A line that isn't `<bar> <seconds> <chord>`.
pub fn from_text(text: &str) -> Result<Vec<Chord>, String> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            line.split_whitespace()
                .nth(2)
                .and_then(Chord::parse)
                .ok_or_else(|| format!("a harmony line that isn't one: {line}"))
        })
        .collect()
}
