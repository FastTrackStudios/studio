//! A rendered file measured as REAPER's render statistics measure it: its
//! peaks over time ([`Slicer`], a slice at a time, which slices clip), and
//! its loudness by EBU R128 / ITU-R BS.1770-4 through `dsp-core`'s
//! `LoudnessMeter` (the `ebur128` crate): momentary and short-term
//! loudness over time and at their loudest, read every 100 ms, integrated
//! loudness and its range ([`file_stats`]). And the master's meter while it
//! renders ([`meter_after`]).

use dsp_core::audio::loudness::LoudnessMeter;
use render::{FileStats, Meter, SILENCE, Series};

/// How often momentary and short-term loudness are read for their
/// loudest: EBU Tech 3341's 10 Hz.
const READ_EVERY_S: f64 = 0.1;

/// A file of `length_s` cut into slices: about a thousand, none under
/// 10 ms (what a window a few thousand pixels wide draws).
#[must_use]
pub fn slice_seconds(length_s: f64) -> f64 {
    (length_s / 1000.0).max(0.01)
}

/// Decibels of an amplitude, the floor for nothing.
fn db(level: f64) -> f64 {
    if level > 0.0 && level.is_finite() {
        (20.0 * level.log10()).max(SILENCE)
    } else {
        SILENCE
    }
}

/// A reading, or the floor where there's nothing to read.
fn floored(lufs: f64) -> f64 {
    if lufs.is_finite() && lufs > SILENCE { lufs } else { SILENCE }
}

/// Peaks of interleaved audio, a slice at a time, fed in blocks of any
/// size: each channel's highest and lowest sample per slice, and the
/// slices holding a sample over full scale.
pub struct Slicer {
    channels: usize,
    frames_per_slice: usize,
    in_slice: usize,
    current: Vec<[f32; 2]>,
    series: Series,
}

impl Slicer {
    /// Slices `slice_s` long at `rate`, of `channels` channels.
    #[must_use]
    pub fn new(rate: u32, channels: usize, slice_s: f64) -> Slicer {
        Slicer {
            channels: channels.max(1),
            frames_per_slice: ((slice_s * f64::from(rate)) as usize).max(1),
            in_slice: 0,
            current: vec![[f32::MIN, f32::MAX]; channels.max(1)],
            series: Series {
                slice_s,
                ..Series::default()
            },
        }
    }

    /// `samples` (interleaved) more.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.channels) {
            for (side, sample) in self.current.iter_mut().zip(frame) {
                side[0] = side[0].max(*sample);
                side[1] = side[1].min(*sample);
            }
            self.in_slice += 1;
            if self.in_slice == self.frames_per_slice {
                self.close();
            }
        }
    }

    /// The slice under way, ended.
    fn close(&mut self) {
        if self.in_slice == 0 {
            return;
        }
        let index = self.series.peaks.len() as u32;
        if self.current.iter().any(|side| side[0] > 1.0 || side[1] < -1.0) {
            self.series.clipped.push(index);
        }
        self.series
            .peaks
            .push(std::mem::replace(&mut self.current, vec![[f32::MIN, f32::MAX]; self.channels]));
        self.in_slice = 0;
    }

    /// The series so far, the slice under way included (as the window
    /// draws it while it renders).
    #[must_use]
    pub fn so_far(&self) -> Series {
        let mut series = self.series.clone();
        if self.in_slice > 0 {
            if self.current.iter().any(|side| side[0] > 1.0 || side[1] < -1.0) {
                series.clipped.push(series.peaks.len() as u32);
            }
            series.peaks.push(self.current.clone());
        }
        series
    }

    /// Every slice, the last one ended where the audio ends.
    #[must_use]
    pub fn finish(mut self) -> Series {
        self.close();
        self.series
    }
}

/// The meter after `block` (interleaved, `channels` channels): each
/// channel's level in the block, the highest so far, and whether anything
/// has gone over full scale.
#[must_use]
pub fn meter_after(meter: &Meter, block: &[f32], channels: usize) -> Meter {
    let channels = channels.max(1);
    let mut highest = vec![0.0_f32; channels];
    for frame in block.chunks_exact(channels) {
        for (high, sample) in highest.iter_mut().zip(frame) {
            *high = high.max(sample.abs());
        }
    }
    let level_db: Vec<f64> = highest.iter().map(|level| db(f64::from(*level))).collect();
    let hold_db = level_db
        .iter()
        .enumerate()
        .map(|(n, now)| meter.hold_db.get(n).copied().unwrap_or(SILENCE).max(*now))
        .collect();
    Meter {
        level_db,
        hold_db,
        clipped: meter.clipped || highest.iter().any(|level| *level > 1.0),
    }
}

/// The loudness range's low end, LUFS: the 10th percentile of the
/// short-term readings gated as EBU Tech 3342 gates them (−70 LUFS, then
/// 20 LU under their mean). None when nothing passes the gates.
fn range_low(short_term: &[f64]) -> Option<f64> {
    let heard: Vec<f64> = short_term.iter().copied().filter(|lufs| *lufs > -70.0).collect();
    if heard.is_empty() {
        return None;
    }
    let mean = 10.0 * (heard.iter().map(|lufs| 10_f64.powf(lufs / 10.0)).sum::<f64>() / heard.len() as f64).log10();
    let mut gated: Vec<f64> = heard.into_iter().filter(|lufs| *lufs >= mean - 20.0).collect();
    gated.sort_by(f64::total_cmp);
    let at = ((gated.len() - 1) as f64 * 0.10).round() as usize;
    gated.get(at).copied()
}

/// A written file (interleaved, `channels` channels, at `rate`) measured:
/// its series (peaks, clipping, and momentary and short-term loudness at
/// each slice's end) and its statistics.
#[must_use]
pub fn file_stats(samples: &[f32], channels: usize, rate: u32) -> (Series, FileStats) {
    let channels = channels.max(1);
    let frames = samples.len() / channels;
    let length_s = frames as f64 / f64::from(rate.max(1));
    let slice_s = slice_seconds(length_s);
    let mut slicer = Slicer::new(rate, channels, slice_s);
    slicer.push(samples);
    let mut series = slicer.finish();

    // A mono file is one channel to BS.1770: its other side silent.
    let (left, right): (Vec<f32>, Vec<f32>) = samples
        .chunks_exact(channels)
        .map(|frame| (frame[0], if channels > 1 { frame[1] } else { 0.0 }))
        .unzip();
    let mut meter = LoudnessMeter::new();
    meter.update(f64::from(rate));
    let per_slice = ((slice_s * f64::from(rate)) as usize).max(1);
    let per_read = ((READ_EVERY_S * f64::from(rate)) as usize).max(1);
    let (mut max_m, mut max_s) = (SILENCE, SILENCE);
    let mut short_terms: Vec<f64> = Vec::new();
    let mut at = 0;
    while at < frames {
        // To the next read or slice end, whichever comes first.
        let next_read = (at / per_read + 1) * per_read;
        let next_slice = (at / per_slice + 1) * per_slice;
        let to = next_read.min(next_slice).min(frames);
        meter.process_f32(&left[at..to], &right[at..to]);
        if to.is_multiple_of(per_read) || to == frames {
            // A window not yet full reads as what it holds: not counted
            // toward the loudest until it's full.
            if to as f64 >= 0.4 * f64::from(rate) {
                max_m = max_m.max(floored(meter.momentary()));
            }
            if to as f64 >= 3.0 * f64::from(rate) {
                max_s = max_s.max(floored(meter.short_term()));
                short_terms.push(floored(meter.short_term()));
            }
        }
        if to.is_multiple_of(per_slice) || to == frames {
            series.momentary.push(floored(meter.momentary()) as f32);
            series.short_term.push(floored(meter.short_term()) as f32);
        }
        at = to;
    }
    // A file under 3 s: its short-term loudness is what it holds.
    if short_terms.is_empty() && frames > 0 {
        max_s = floored(meter.short_term());
    }
    let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    let range_lu = meter.loudness_range();
    let range_lu = if range_lu.is_finite() { range_lu } else { 0.0 };
    let integrated = floored(meter.integrated());
    let stats = FileStats {
        peak_dbfs: db(f64::from(peak)),
        true_peak_dbtp: floored(meter.true_peak_dbtp()),
        clips: samples.iter().filter(|s| s.abs() > 1.0).count() as u64,
        max_momentary_lufs: max_m,
        max_short_term_lufs: max_s,
        integrated_lufs: integrated,
        range_lu,
        range_low_lufs: range_low(&short_terms).unwrap_or(integrated),
    };
    (series, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Stereo, `seconds` long, each frame `f(n)` on both sides.
    fn stereo(seconds: f64, f: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..(seconds * f64::from(RATE)) as usize).flat_map(|n| [f(n), f(n)]).collect()
    }

    fn sine(hz: f64, dbfs: f64) -> impl Fn(usize) -> f32 {
        let peak = 10_f64.powf(dbfs / 20.0);
        move |n| (peak * (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin()) as f32
    }

    /// EBU Tech 3341 case 1: a 1 kHz stereo sine at −23 dBFS is −23.0 LUFS
    /// momentary, short-term and integrated (±0.1), with no range.
    #[test]
    fn a_minus_23_dbfs_1_khz_sine_reads_minus_23_lufs_everywhere() {
        let (series, stats) = file_stats(&stereo(20.0, sine(1000.0, -23.0)), 2, RATE);
        for (name, lufs) in [
            ("max M", stats.max_momentary_lufs),
            ("max S", stats.max_short_term_lufs),
            ("I", stats.integrated_lufs),
        ] {
            assert!((lufs + 23.0).abs() <= 0.1, "{name}: {lufs}");
        }
        assert!(stats.range_lu.abs() <= 0.1, "a steady tone has no range: {}", stats.range_lu);
        assert!((stats.peak_dbfs + 23.0).abs() < 0.01, "{}", stats.peak_dbfs);
        assert_eq!(stats.clips, 0);
        assert_eq!(series.peaks.len(), 1000, "a thousand slices of 20 ms");
        assert_eq!(series.momentary.len(), 1000);
        assert!(
            (series.short_term[999] + 23.0).abs() <= 0.1,
            "the last slice's short-term: {}",
            series.short_term[999]
        );
    }

    /// EBU Tech 3341 case 2: −33 dBFS is −33.0 LUFS.
    #[test]
    fn a_minus_33_dbfs_sine_reads_minus_33_lufs() {
        let (_, stats) = file_stats(&stereo(20.0, sine(1000.0, -33.0)), 2, RATE);
        assert!((stats.integrated_lufs + 33.0).abs() <= 0.1, "{}", stats.integrated_lufs);
    }

    /// EBU Tech 3342 case 1: 20 s at −20 LUFS then 20 s at −30 has a
    /// loudness range of 10 LU (±1), from about −30 to −20.
    #[test]
    fn ten_lu_apart_is_a_range_of_ten() {
        let quiet = sine(1000.0, -30.0);
        let loud = sine(1000.0, -20.0);
        let half = 20 * RATE as usize;
        let (_, stats) = file_stats(&stereo(40.0, |n| if n < half { loud(n) } else { quiet(n) }), 2, RATE);
        assert!((stats.range_lu - 10.0).abs() <= 1.0, "{}", stats.range_lu);
        assert!(
            (stats.range_low_lufs + 30.0).abs() <= 1.0,
            "it starts at the quiet part: {}",
            stats.range_low_lufs
        );
        assert!((stats.max_momentary_lufs + 20.0).abs() <= 0.1 && (stats.max_short_term_lufs + 20.0).abs() <= 0.1);
    }

    /// A sine at +6 dBFS (float, past full scale): its peak reads +6, every
    /// sample over full scale is a clip, and every slice clips.
    #[test]
    fn what_goes_over_full_scale_is_counted_and_marked() {
        let samples = stereo(1.0, sine(100.0, 6.0));
        let over = samples.iter().filter(|s| s.abs() > 1.0).count() as u64;
        let (series, stats) = file_stats(&samples, 2, RATE);
        assert!((stats.peak_dbfs - 6.0).abs() < 0.01, "{}", stats.peak_dbfs);
        assert_eq!(stats.clips, over);
        assert!(over > 0);
        assert!(
            stats.true_peak_dbtp >= stats.peak_dbfs - 0.01,
            "the true peak is at least the sample peak"
        );
        assert_eq!(
            series.clipped.len(),
            series.peaks.len(),
            "a 100 Hz cycle is 10 ms: every slice holds a crest"
        );
    }

    /// A mono file is one channel: a −23 dBFS 1 kHz sine is 3 dB quieter
    /// than the same tone on two channels (BS.1770 sums the channels).
    #[test]
    fn a_mono_file_is_one_channel() {
        let mono: Vec<f32> = (0..20 * RATE as usize).map(sine(1000.0, -23.0)).collect();
        let (series, stats) = file_stats(&mono, 1, RATE);
        assert!((stats.integrated_lufs + 26.0).abs() <= 0.1, "{}", stats.integrated_lufs);
        assert_eq!(series.peaks[0].len(), 1, "one channel's peaks");
    }

    /// Slices fed in blocks of any size come out the same as fed at once,
    /// and the slice under way shows while it renders.
    #[test]
    fn slices_dont_depend_on_the_blocks_theyre_fed_in() {
        let samples = stereo(1.0, sine(50.0, -6.0));
        let mut whole = Slicer::new(RATE, 2, 0.1);
        whole.push(&samples);
        let mut blocks = Slicer::new(RATE, 2, 0.1);
        for block in samples.chunks(2 * 777) {
            blocks.push(block);
        }
        assert_eq!(blocks.so_far().peaks.len(), 10);
        assert_eq!(whole.finish(), blocks.finish());
        let mut partway = Slicer::new(RATE, 2, 0.1);
        partway.push(&samples[..2 * 7_000]);
        assert_eq!(partway.so_far().peaks.len(), 2, "one whole slice and the one under way");
    }

    /// The meter: each block's level, the highest held, and a clip kept.
    #[test]
    fn the_meter_holds_its_highest_and_remembers_a_clip() {
        let loud = meter_after(&Meter::silent(2), &[0.5, 0.25, 1.5, 0.0], 2);
        assert!(
            (loud.level_db[0] - 3.52).abs() < 0.01 && (loud.level_db[1] + 12.04).abs() < 0.01,
            "{loud:?}"
        );
        assert!(loud.clipped);
        let quiet = meter_after(&loud, &[0.1, 0.1], 2);
        assert!((quiet.level_db[0] + 20.0).abs() < 0.01);
        assert_eq!(quiet.hold_db, loud.hold_db, "the highest held");
        assert!(quiet.clipped, "and the clip remembered");
    }
}
