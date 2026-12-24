//! A song's clock: its beats against its audio (old Studio's warp
//! markers) as a project tempo map.

use tempo_map::{TempoMap, TempoPoint, TimeSignature};

/// A song's audio against its beats: warp markers `(audio second, clip
/// beat)`, the song beat being the clip beat plus `beat_offset` (old
/// Studio's `<song>.audio.json`).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct AudioPlan {
    /// The audio's length.
    pub seconds: f64,
    pub beat_offset: f64,
    pub warp: Vec<(f64, f64)>,
}

impl AudioPlan {
    /// The song beat playing at an audio second: straight lines between
    /// markers, the end segments carried on (old Studio's
    /// `cook_timeline::Plan::beat_at`, the same arithmetic).
    #[must_use]
    pub fn beat_at(&self, seconds: f64) -> f64 {
        let pairs: Vec<&[(f64, f64)]> = self.warp.windows(2).collect();
        let Some(pick) = pairs.iter().find(|w| seconds <= w[1].0).or_else(|| pairs.last()) else {
            return self.beat_offset;
        };
        let ((s0, b0), (s1, b1)) = (pick[0], pick[1]);
        let t = if (s1 - s0).abs() < 1e-9 { 0.0 } else { (seconds - s0) / (s1 - s0) };
        (b1 - b0).mul_add(t, b0) + self.beat_offset
    }

    /// The tempo of each warp segment: `(audio second it starts, bpm)`.
    #[must_use]
    pub fn segments(&self) -> Vec<(f64, f64)> {
        self.warp
            .windows(2)
            .map(|w| {
                let ((s0, b0), (s1, b1)) = (w[0], w[1]);
                (s0, (b1 - b0) * 60.0 / (s1 - s0))
            })
            .collect()
    }
}

/// Where every bar starts in song beats, sections laid end to end from beat
/// 0 in 4/4, a section's part bar (16.75 bars) ending on a short bar: old
/// Studio's `cook_timeline::bar_starts`. The last entry is the song's end.
#[must_use]
pub fn bar_starts(section_bars: &[f64]) -> Vec<f64> {
    let mut starts = Vec::new();
    let mut beat = 0.0_f64;
    for &bars in section_bars {
        let whole = bars.floor();
        let mut n = 0.0;
        while n < whole {
            starts.push(beat);
            beat += 4.0;
            n += 1.0;
        }
        let part = (bars - whole) * 4.0;
        if part > 1e-6 {
            starts.push(beat);
            beat += part;
        }
    }
    starts.push(beat);
    starts
}

/// A bar and beat as song beats from `bar_starts`.
#[must_use]
pub fn beat_of(bar_starts: &[f64], bar: u32, beat: f64) -> f64 {
    let index = usize::try_from(bar.saturating_sub(1)).unwrap_or(0);
    bar_starts.get(index).copied().unwrap_or(0.0) + beat - 1.0
}

/// Where the audio starts in the project, in seconds: the beats before it
/// (the count-in) at the tempo the audio starts at, so the song's clock
/// runs from beat 0 at the project's start, as old Studio's did (song
/// seconds are beats at that tempo: `cook_timeline::secs_of`).
#[must_use]
pub fn audio_start(plan: &AudioPlan) -> f64 {
    let bpm = plan.segments().first().map_or(120.0, |(_, bpm)| *bpm);
    plan.beat_at(0.0) * 60.0 / bpm
}

/// The project tempo map the song's clock comes to: the count-in and the
/// first warp segment at one tempo from beat 0 (the audio starting at
/// [`audio_start`]), then each later segment's tempo, and a meter change
/// wherever a bar is not four beats.
#[must_use]
pub fn song_clock(plan: &AudioPlan, bar_starts: &[f64]) -> TempoMap {
    let lead = audio_start(plan);
    let segments_in = plan.segments();
    let first_bpm = segments_in.first().map_or(120.0, |(_, bpm)| *bpm);
    // Tempo segments in project seconds: (from, bpm, beat at from).
    let mut segments = vec![(0.0, first_bpm, 0.0)];
    for (s, bpm) in segments_in.iter().skip(1) {
        segments.push((lead + s, *bpm, plan.beat_at(*s)));
    }
    let second_of = |beat: f64| -> (f64, f64) {
        let seg = segments
            .iter()
            .rev()
            .find(|(_, _, b)| *b <= beat + 1e-9)
            .copied()
            .unwrap_or(segments[0]);
        (seg.0 + (beat - seg.2) * 60.0 / seg.1, seg.1)
    };
    let mut points: Vec<TempoPoint> = segments.iter().skip(1).map(|(at, bpm, _)| TempoPoint::new(*at, *bpm)).collect();
    let mut meter = 4.0_f64;
    for w in bar_starts.windows(2) {
        let length = w[1] - w[0];
        if (length - meter).abs() > 1e-6 {
            meter = length;
            let (at, bpm) = second_of(w[0]);
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a bar of a few whole beats")]
            let numerator = length.round() as u32;
            points.push(TempoPoint {
                signature: Some(TimeSignature::new(numerator, 4)),
                ..TempoPoint::new(at, bpm)
            });
        }
    }
    TempoMap::from_points(first_bpm, TimeSignature::COMMON, points)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_starts_end_a_part_section_on_a_short_bar() {
        assert_eq!(bar_starts(&[2.0, 0.75, 1.0]), vec![0.0, 4.0, 8.0, 11.0, 15.0]);
        assert!((beat_of(&bar_starts(&[2.0, 0.75, 1.0]), 4, 2.5) - 12.5).abs() < 1e-12);
    }

    #[test]
    fn the_clock_puts_each_warp_beat_at_its_audio_second() {
        let plan = AudioPlan {
            seconds: 10.0,
            beat_offset: 4.0,
            warp: vec![(0.0, 3.625), (6.0, 19.625), (10.0, 27.625)],
        };
        let map = song_clock(&plan, &bar_starts(&[16.0]));
        let lead = audio_start(&plan);
        assert!((lead - 7.625 * 60.0 / 160.0).abs() < 1e-12);
        for s in [0.0, 1.0, 6.0, 8.0] {
            let beats = map.beats_at(time::Seconds(lead + s)).0;
            assert!((beats - plan.beat_at(s)).abs() < 1e-9, "{s}: {beats} vs {}", plan.beat_at(s));
        }
    }

    #[test]
    fn a_short_bar_is_a_meter_change() {
        let plan = AudioPlan {
            seconds: 100.0,
            beat_offset: 0.0,
            warp: vec![(0.0, 2.0), (100.0, 202.0)],
        };
        let map = song_clock(&plan, &bar_starts(&[1.75, 1.0]));
        let bar3 = map
            .beats_at_bar(tempo_map::BarPosition {
                bar: 3,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        assert!((bar3 - 7.0).abs() < 1e-9, "{bar3}");
    }
}
