//! Waveform peaks: a piece of media summarised as `(max, min)` pairs per
//! window, at three resolutions, so a waveform is drawn at any zoom without
//! reading the audio. The ladder and the file's place are REAPER's
//! `.reapeaks` (old Studio's `.sessionpeaks` is the same bytes under its own
//! name: `dawfile-reaper/src/{reapeaks,sessionpeaks}.rs` at `6985ad98f`):
//! the finest level is `rate / 300` samples a peak (160 at 48 kHz), then
//! ×15 and ×20. Reading and writing the file is an implementation's; the
//! values, the ladder, which level a zoom draws from and where the file
//! goes are here.
use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Decoded;

/// The finest level's window at `rate`: `rate / 300` samples (147 at
/// 44.1 kHz, 320 at 96 kHz); 160 for a rate of 0.
pub fn fine_samples_per_peak(rate: u32) -> u32 {
    if rate == 0 { 160 } else { (rate / 300).max(1) }
}

/// The ladder at `rate`: the finest window, ×15, ×20 again.
pub fn ladder(rate: u32) -> [u32; 3] {
    let fine = fine_samples_per_peak(rate);
    [fine, fine * 15, fine * 300]
}

/// Unchanged samples for generated waveforms, or the exact signed
/// words already in a peak file. Normalize the latter only when read.
#[derive(Debug, Clone)]
pub enum PeakPairs {
    Samples(Vec<(f32, f32)>),
    Words(Vec<i16>),
}
impl PeakPairs {
    pub fn len(&self) -> usize {
        match self {
            Self::Samples(values) => values.len(),
            Self::Words(words) => words.len() / 2,
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn reserved_bytes(&self) -> usize {
        match self {
            Self::Samples(values) => values.capacity() * size_of::<(f32, f32)>(),
            Self::Words(words) => words.capacity() * size_of::<i16>(),
        }
    }
    #[inline]
    pub fn get(&self, index: usize) -> Option<(f32, f32)> {
        match self {
            Self::Samples(values) => values.get(index).copied(),
            Self::Words(words) => {
                let start = index.checked_mul(2)?;
                Some((f32::from(*words.get(start)?) / 32767., f32::from(*words.get(start + 1)?) / 32767.))
            }
        }
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (f32, f32)> + '_ {
        (0..self.len()).map(|i| self.get(i).unwrap_or_default())
    }
}
impl PartialEq for PeakPairs {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}
impl From<Vec<(f32, f32)>> for PeakPairs {
    fn from(values: Vec<(f32, f32)>) -> Self {
        Self::Samples(values)
    }
}
impl FromIterator<(f32, f32)> for PeakPairs {
    fn from_iter<I: IntoIterator<Item = (f32, f32)>>(values: I) -> Self {
        Self::Samples(values.into_iter().collect())
    }
}
// Keep the public wire representation unchanged, including for peers
// which do not know how the local peak file was encoded.
impl Serialize for PeakPairs {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
impl<'de> Deserialize<'de> for PeakPairs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::Samples)
    }
}

#[test]
fn stored_words_roundtrip_as_the_same_float_pairs() {
    let words = PeakPairs::Words(alloc::vec![i16::MIN, -123, 0, 17, 32767, 1]);
    let raw = PeakPairs::Samples(alloc::vec![
        (-32768. / 32767., -123. / 32767.),
        (0., 17. / 32767.),
        (1., 1. / 32767.)
    ]);
    assert_eq!(words, raw);
    assert_eq!(words.get(3), None);
    assert_eq!(words.reserved_bytes() * 2, raw.reserved_bytes());
    let saved = serde_json::to_vec(&words).unwrap();
    assert_eq!(saved, serde_json::to_vec(&raw).unwrap());
    assert_eq!(serde_json::from_slice::<PeakPairs>(&saved).unwrap(), raw);
}

/// One level: for each window, each channel's `(max, min)`, −1 to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeakLevel {
    pub samples_per_peak: u32,
    pub channels: u16,
    /// Window by window, channel by channel within each.
    #[schemars(with = "Vec<(f32,f32)>")]
    pub pairs: PeakPairs,
}

impl PeakLevel {
    /// `decoded`, in windows of `samples_per_peak` (the last one shorter).
    pub fn of(decoded: &Decoded, samples_per_peak: u32) -> PeakLevel {
        let window = samples_per_peak.max(1) as usize;
        let count = decoded.frames().div_ceil(window);
        let channels = decoded.channel_count();
        let mut pairs = Vec::with_capacity(count * channels);
        for peak in 0..count {
            for channel in 0..channels {
                let samples = decoded.channel(channel);
                let slice = &samples[peak * window..samples.len().min((peak + 1) * window)];
                let max = slice.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let min = slice.iter().copied().fold(f32::INFINITY, f32::min);
                pairs.push((max, min));
            }
        }
        PeakLevel {
            samples_per_peak: window as u32,
            channels: channels as u16,
            pairs: pairs.into(),
        }
    }

    /// How many windows.
    pub fn count(&self) -> usize {
        self.pairs.len() / usize::from(self.channels.max(1))
    }

    /// The `(max, min)` of `channel` in window `peak`; silence past the end.
    pub fn pair(&self, channel: usize, peak: usize) -> (f32, f32) {
        self.pairs.get(peak * usize::from(self.channels) + channel).unwrap_or((0.0, 0.0))
    }
}

/// A piece of media's peaks: every level of the ladder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MediaPeaks {
    /// The rate the windows count samples at.
    pub rate: u32,
    pub levels: Vec<PeakLevel>,
}

impl MediaPeaks {
    /// Every level of the ladder at `decoded`'s rate.
    pub fn of(decoded: &Decoded) -> MediaPeaks {
        MediaPeaks {
            rate: decoded.info.rate,
            levels: ladder(decoded.info.rate)
                .iter()
                .map(|window| PeakLevel::of(decoded, *window))
                .collect(),
        }
    }

    /// The level a view of `samples_per_pixel` draws from: the coarsest
    /// whose window still fits in a pixel, or the finest when zoomed in
    /// past it (`reapeaks.rs:434`).
    pub fn level_for(&self, samples_per_pixel: f64) -> Option<&PeakLevel> {
        self.levels
            .iter()
            .filter(|level| f64::from(level.samples_per_peak) <= samples_per_pixel)
            .max_by_key(|level| level.samples_per_peak)
            .or_else(|| self.levels.iter().min_by_key(|level| level.samples_per_peak))
    }
}

/// The folder peaks are written in, beside the media (as `Proxies`).
pub const PEAKS_FOLDER: &str = "Peaks";
/// What Studio calls its peaks files; the bytes are REAPER's `.reapeaks`.
pub const PEAKS_EXTENSION: &str = "sessionpeaks";
/// REAPER's own folder, which a reader also looks in.
pub const REAPER_PEAKS_FOLDER: &str = "peaks";

/// Where `media`'s peaks go: `Media/Bass.wav` → `Media/Peaks/Bass.wav.sessionpeaks`
/// (the whole name kept, so `Bass.wav` and `Bass.ogg` don't collide).
/// None for a path with no file name, or one already in a peaks folder.
pub fn peaks_path(media: &str) -> Option<String> {
    let (folder, name) = match media.rfind('/') {
        Some(at) => (&media[..at], &media[at + 1..]),
        None => ("", media),
    };
    if name.is_empty() {
        return None;
    }
    let parent = folder.rsplit('/').next().unwrap_or("");
    if parent == PEAKS_FOLDER || parent == REAPER_PEAKS_FOLDER {
        return None;
    }
    let mut path = String::new();
    if !folder.is_empty() {
        path.push_str(folder);
        path.push('/');
    }
    path.push_str(PEAKS_FOLDER);
    path.push('/');
    path.push_str(name);
    path.push('.');
    path.push_str(PEAKS_EXTENSION);
    Some(path)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn the_ladder_is_reapers() {
        assert_eq!(ladder(48_000), [160, 2_400, 48_000]);
        assert_eq!(ladder(44_100), [147, 2_205, 44_100]);
        assert_eq!(fine_samples_per_peak(0), 160);
        assert_eq!(fine_samples_per_peak(100), 1);
    }

    #[test]
    fn a_level_holds_each_windows_max_and_min_per_channel() {
        let decoded = Decoded::new(48_000, 48_000, vec![vec![0.1, -0.4, 0.3, 0.2, -0.1], vec![0.0; 5]]);
        let level = PeakLevel::of(&decoded, 2);
        assert_eq!((level.count(), level.channels), (3, 2));
        assert_eq!(level.pair(0, 0), (0.1, -0.4));
        assert_eq!(level.pair(0, 2), (-0.1, -0.1), "the last window is shorter");
        assert_eq!(level.pair(1, 1), (0.0, 0.0));
        assert_eq!(level.pair(0, 9), (0.0, 0.0));
    }

    #[test]
    fn a_zoom_draws_from_the_coarsest_level_that_fits() {
        let decoded = Decoded::new(48_000, 48_000, vec![vec![0.5; 100_000]]);
        let peaks = MediaPeaks::of(&decoded);
        let window = |spp| peaks.level_for(spp).unwrap().samples_per_peak;
        assert_eq!(
            (window(10.0), window(160.0), window(5_000.0), window(1e9)),
            (160, 160, 2_400, 48_000)
        );
        assert_eq!(peaks.levels[2].count(), 3);
    }

    #[test]
    fn peaks_go_in_a_peaks_folder_beside_the_media() {
        assert_eq!(peaks_path("Media/Bass.wav").as_deref(), Some("Media/Peaks/Bass.wav.sessionpeaks"));
        assert_eq!(peaks_path("Bass.wav").as_deref(), Some("Peaks/Bass.wav.sessionpeaks"));
        assert_eq!(peaks_path("Media/Peaks/Bass.wav.sessionpeaks"), None, "nothing caches a cache");
        assert_eq!(peaks_path("Media/peaks/x.reapeaks"), None);
        assert_eq!(peaks_path("Media/"), None);
    }
}
