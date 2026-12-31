//! Audio's waveform: its media's peaks ([`media::MediaPeaks`]), the part of
//! them an item (or a song's reference clip) plays, as the points a lane
//! draws, and [`PeaksWave`], what the canvas keeps a chunk at a time.
//!
//! A waveform is drawn as old Studio and REAPER draw it, mirrored about
//! the item's middle: each point the loudest any channel gets in its
//! slice of time, 0 to 1. The points are spread evenly across the item, as
//! many as [`points_for`] its width: about one a pixel, on a ladder of
//! powers of two, so a zoom changes them only when the item's width
//! doubles or halves (its zoom bucket), and in between the drawn shape
//! stretches.

use audio_item::warp::Warp;
use media::MediaPeaks;

/// The fewest and most points a waveform has.
pub const MIN_POINTS: usize = 16;
pub const MAX_POINTS: usize = 1_024;

/// How many points an item `width` pixels wide draws: its zoom bucket.
pub fn points_for(width: f32) -> usize {
    let width = if width.is_finite() { width.max(1.0) as usize } else { 1 };
    width.next_power_of_two().clamp(MIN_POINTS, MAX_POINTS)
}

/// `points` amplitudes, 0 to 1, across an item that plays `length` seconds
/// of `peaks`' media from `offset` seconds into it at play rate `rate`:
/// each the loudest any channel reaches in its slice, read from the
/// coarsest level that still gives every slice a peak. Past the media's
/// end, 0.
pub fn waveform(peaks: &MediaPeaks, offset: f64, length: f64, rate: f64, points: usize) -> Vec<f32> {
    let points = points.max(1);
    let mut out = vec![0.0; points];
    columns(peaks, (&Warp::straight(offset, rate), false), 0.0, length / points as f64, &mut out);
    out
}

/// The loudest any channel of `peaks`' media reaches (0 to 1) over each
/// of `out.len()` columns `step` seconds of the item wide, the first `from`
/// seconds into an item that plays its media as `warp` says (its offset
/// and rate, its stretch markers, backwards): each read from the coarsest level that still gives every
/// column a peak. Past the media's end, 0, or its start again when it's
/// `looped`, as it sounds. What the arrangement's canvas keeps a chunk at a
/// time (`arrangement_canvas::Waves`).
pub fn columns(peaks: &MediaPeaks, (warp, looped): (&Warp, bool), from: f64, step: f64, out: &mut [f32]) {
    let hz = f64::from(peaks.rate);
    let straight = warp.is_straight();
    let per_column = (step * warp.rate * hz).max(f64::MIN_POSITIVE);
    let first = warp.offset * hz + from * warp.rate * hz;
    // What a column covers, in frames of the media.
    let covers = |column: usize| {
        if straight {
            return (first + column as f64 * per_column, first + (column + 1) as f64 * per_column);
        }
        let (start, until) = warp.span(from + column as f64 * step, step);
        (start * hz, until * hz)
    };
    let Some(level) = peaks.level_for(per_column) else {
        out.fill(0.0);
        return;
    };
    let window = f64::from(level.samples_per_peak.max(1));
    let (count, channels) = (level.count(), usize::from(level.channels.max(1)));
    let loudest = |start: f64, until: f64| {
        let a = ((start / window).floor().max(0.0) as usize).min(count);
        let b = ((until / window).ceil().max(0.0) as usize).clamp(a, count).max((a + 1).min(count));
        (a..b)
            .flat_map(|peak| (0..channels).map(move |channel| level.pair(channel, peak)))
            .fold(0.0_f32, |loudest, (max, min)| loudest.max(max.abs()).max(min.abs()))
            .min(1.0)
    };
    let round = looped.then(|| frames(peaks)).filter(|frames| *frames > 0.0);
    for (column, out) in out.iter_mut().enumerate() {
        let (start, until) = covers(column);
        *out = match round {
            None => loudest(start, until),
            Some(frames) if until - start >= frames => loudest(0.0, frames),
            Some(frames) => {
                let first = start.rem_euclid(frames);
                let past = first + (until - start) - frames;
                let again = if past > 0.0 { loudest(0.0, past) } else { 0.0 };
                loudest(first, first + (until - start)).max(again)
            }
        };
    }
}

/// How many frames `peaks`' media has, to its finest window.
fn frames(peaks: &MediaPeaks) -> f64 {
    let finest = peaks.levels.iter().min_by_key(|level| level.samples_per_peak);
    finest.map_or(0.0, |level| level.count() as f64 * f64::from(level.samples_per_peak))
}

/// A clip's audio from its media's peaks: the part it plays, at its rate,
/// as the canvas reads it ([`arrangement_canvas::Wave`]).
pub struct PeaksWave {
    pub peaks: std::sync::Arc<MediaPeaks>,
    /// Which second of its media plays when.
    pub warp: Warp,
    /// Whether it plays its media again past its end.
    pub looped: bool,
    /// How long it plays, seconds.
    pub length: f64,
}

impl arrangement_canvas::Wave for PeaksWave {
    fn key(&self) -> u64 {
        let markers: Vec<[u64; 3]> = self
            .warp
            .markers
            .iter()
            .map(|marker| [marker.position, marker.source, marker.slope].map(f64::to_bits))
            .collect();
        crate::key_of((
            std::sync::Arc::as_ptr(&self.peaks) as usize,
            self.warp.offset.to_bits(),
            self.length.to_bits(),
            self.warp.rate.to_bits(),
            markers,
            self.warp.reversed.map(f64::to_bits),
            self.looped,
        ))
    }

    fn known_by_address(&self, hold: &mut dyn FnMut(std::sync::Weak<dyn std::any::Any + Send + Sync>)) {
        let peaks: std::sync::Weak<MediaPeaks> = std::sync::Arc::downgrade(&self.peaks);
        hold(peaks);
    }

    fn next_pass(&self, after: f64) -> Option<f64> {
        if !self.looped || after >= self.length || self.peaks.rate == 0 {
            return None;
        }
        let period = frames(&self.peaks) / f64::from(self.peaks.rate);
        if period <= 0.0 {
            return None;
        }
        let reverse = self.warp.reversed.is_some();
        let source = self.warp.at(after) / period;
        let edge = if reverse { source.ceil() - 1.0 } else { source.floor() + 1.0 } * period;
        if self.warp.markers.is_empty() {
            let at = (edge - self.warp.offset) / self.warp.rate;
            let at = self.warp.reversed.map_or(at, |end| end - at);
            return (at > after && at < self.length).then_some(at);
        }
        // Invert the same stretched source time the columns use.
        let before = |at| {
            if reverse {
                self.warp.at(at) > edge
            } else {
                self.warp.at(at) < edge
            }
        };
        let (mut lo, mut hi) = (after, self.length);
        for _ in 0..48 {
            let mid = lo.midpoint(hi);
            if before(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (hi < self.length).then_some(hi)
    }

    fn length(&self) -> f64 {
        self.length
    }

    fn columns(&self, from: f64, step: f64, out: &mut [f32]) -> bool {
        columns(&self.peaks, (&self.warp, self.looped), from, step, out);
        true
    }
}

#[cfg(test)]
mod tests {
    use media::Decoded;

    use super::*;

    const HZ: u32 = 48_000;

    /// Ten seconds whose loudness grows from 0 to 1 (a 100 Hz sine under a
    /// ramp) on the left, silence on the right.
    fn growing() -> MediaPeaks {
        let frames = 10 * HZ as usize;
        let left = (0..frames)
            .map(|n| (n as f32 / frames as f32) * (2.0 * std::f32::consts::PI * 100.0 * n as f32 / HZ as f32).sin())
            .collect();
        MediaPeaks::of(&Decoded::new(HZ, HZ, vec![left, vec![0.0; frames]]))
    }

    /// Peaks drawn once keep their address for as long as the painter knows
    /// them by it: another recording's are never taken for them.
    #[test]
    fn no_other_peaks_can_be_where_drawn_ones_were() {
        use std::sync::Arc;
        let mut lanes = arrangement_canvas::Lanes::empty(theme::pages::Pages::fts());
        lanes.rows.push(arrangement_canvas::Row {
            top: 0.0,
            height: 70.0,
            page: "lane.track",
            values: theme::pages::Values::new(),
            key: 0,
            fill: None,
            head: None,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
        let song = |peaks: Arc<MediaPeaks>| {
            let mut lanes = lanes.clone();
            lanes.items = Arc::new(vec![arrangement_canvas::Shown {
                row: 0,
                start: 0.0,
                length: 10.0,
                page: "item.audio",
                values: theme::pages::Values::new(),
                fades: (0.0, 0.0),
                key: 9,
                fill: None,
                band: None,
                wave: Some(Arc::new(PeaksWave {
                    peaks,
                    warp: Warp::straight(0.0, 1.0),
                    looped: false,
                    length: 10.0,
                })),
                detail: None,
                run: None,
                plays: true,
                look: None,
                name: "".into(),
                id: "".into(),
            }]);
            lanes
        };
        let view = arrangement_canvas::Camera {
            scroll: 0.0,
            zoom: 50.0,
            top: 0.0,
            width: 600.0,
            height: 100.0,
            rows: 1.0,
        };
        let mut painter = arrangement_canvas::Painter::new();
        let mut read = |lanes: &arrangement_canvas::Lanes| -> usize {
            (0..3)
                .map(|_| painter.paint_lanes(lanes, &view, 1.0, &mut Default::default()).columns)
                .sum()
        };
        let peaks = Arc::new(MediaPeaks::of(&Decoded::new(HZ, HZ, vec![vec![0.5; HZ as usize / 10]])));
        let shown = song(peaks.clone());
        assert!(read(&shown) > 0);
        assert_eq!(read(&shown), 0, "kept, while they're the same ones");
        // While the painter knows them by their address, it holds that address.
        assert!(Arc::weak_count(&peaks) > 0, "others could be put where these are");
    }

    #[test]
    fn the_zoom_bucket_is_the_width_on_a_ladder_of_powers_of_two() {
        assert_eq!(
            [
                points_for(0.0),
                points_for(17.0),
                points_for(300.0),
                points_for(512.0),
                points_for(513.0),
                points_for(9_000.0)
            ],
            [16, 32, 512, 512, 1_024, 1_024]
        );
        assert_eq!(points_for(f32::NAN), 16);
    }

    #[test]
    fn each_point_is_the_loudest_in_its_slice() {
        let peaks = growing();
        let wave = waveform(&peaks, 0.0, 10.0, 1.0, 100);
        assert_eq!(wave.len(), 100);
        for (k, amp) in wave.iter().enumerate() {
            // The slice's loudest: its end's level, the sine's crest within
            // it (a 100 Hz cycle is a tenth of a slice).
            let wanted = (k + 1) as f32 / 100.0;
            assert!((amp - wanted).abs() < 0.012, "point {k}: {amp} not {wanted}");
        }
    }

    #[test]
    fn columns_from_anywhere_in_the_item_are_its_waveform_there() {
        let peaks = growing();
        // An item from 1 s into its media: its columns from 4 s in are its
        // media's from 5 s, as an item starting there draws them.
        let mut out = vec![0.0; 64];
        columns(&peaks, (&Warp::straight(1.0, 1.0), false), 4.0, 2.0 / 64.0, &mut out);
        assert_eq!(out, waveform(&peaks, 5.0, 2.0, 1.0, 64));
    }

    #[test]
    fn an_item_draws_the_part_of_its_media_it_plays() {
        let peaks = growing();
        // From 5 s, 2 s of it: loudness 0.5 to 0.7.
        let wave = waveform(&peaks, 5.0, 2.0, 1.0, 64);
        assert!(
            (wave[0] - 0.5).abs() < 0.02 && (wave[63] - 0.7).abs() < 0.02,
            "{} .. {}",
            wave[0],
            wave[63]
        );
        // At twice the rate, those 2 s play 4 s of media: 0.5 to 0.9.
        let fast = waveform(&peaks, 5.0, 2.0, 2.0, 64);
        assert!((fast[63] - 0.9).abs() < 0.02, "{}", fast[63]);
        // Past the media's end: nothing.
        let past = waveform(&peaks, 9.0, 2.0, 1.0, 64);
        assert!(past[..30].iter().all(|amp| *amp > 0.85) && past[34..].iter().all(|amp| *amp == 0.0));
    }

    #[test]
    fn a_looped_item_draws_its_media_again_past_its_end() {
        let peaks = growing();
        // From 5 s, 25 s of ten: the rest of it, the whole again, and again.
        let mut out = vec![0.0; 100];
        columns(&peaks, (&Warp::straight(5.0, 1.0), true), 0.0, 0.25, &mut out);
        assert_eq!(out[20..60], waveform(&peaks, 0.0, 10.0, 1.0, 40));
        assert_eq!(out[60..], out[20..60]);
        // A column over the seam has the end's loudness and the start's.
        let mut seam = vec![0.0; 1];
        columns(&peaks, (&Warp::straight(9.5, 1.0), true), 0.0, 1.0, &mut seam);
        assert!(seam[0] > 0.98, "{}", seam[0]);
        // One wider than its media: all of it.
        columns(&peaks, (&Warp::straight(3.0, 1.0), true), 0.0, 25.0, &mut seam);
        assert!(seam[0] > 0.98, "{}", seam[0]);
    }

    #[test]
    fn a_wide_zoom_reads_a_coarse_level_and_a_close_one_the_finest() {
        let peaks = growing();
        // 16 points across 10 s: 30,000 samples a point, the 2,400 level.
        let wide = waveform(&peaks, 0.0, 10.0, 1.0, 16);
        assert!((wide[15] - 1.0).abs() < 0.01);
        // 1,024 points across 0.1 s: under the finest window (160 samples,
        // a third of the sine's cycle), so each point is that window's.
        let close = waveform(&peaks, 5.0, 0.1, 1.0, 1_024);
        assert!(close.iter().all(|amp| *amp <= 0.512) && close.iter().copied().fold(0.0, f32::max) > 0.49);
    }

    #[test]
    fn a_stretched_item_is_drawn_as_it_plays() {
        // The first second plays 5 s of the media, the second the next 1 s.
        let peaks = growing();
        let warp = Warp {
            markers: vec![
                item::StretchMarker::new(0.0, 0.0),
                item::StretchMarker::new(1.0, 5.0),
                item::StretchMarker::new(2.0, 6.0),
            ],
            ..Warp::straight(0.0, 1.0)
        };
        let mut out = [0.0; 4];
        columns(&peaks, (&warp, false), 0.0, 0.5, &mut out);
        for (amp, end) in out.iter().zip([0.25, 0.5, 0.55, 0.6]) {
            assert!((amp - end).abs() < 0.02, "{amp} at {end}");
        }
        let mut backwards = [0.0; 2];
        columns(
            &peaks,
            (
                &Warp {
                    reversed: Some(10.0),
                    ..Warp::straight(0.0, 1.0)
                },
                false,
            ),
            0.0,
            5.0,
            &mut backwards,
        );
        assert!(backwards[0] > 0.98 && (backwards[1] - 0.5).abs() < 0.02, "{backwards:?}");
    }
}
