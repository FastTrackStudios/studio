//! How dense the grid and the ruler are at a zoom: old Studio's rules
//! (`views/arrangement/view/src/ruler/bars.rs` and the timeline crate's
//! adaptive grid on `main`), so the ruler reads the same.

/// Numbered bars stay this far apart, pixels (old `BAR_ROOM`).
pub const BAR_ROOM: f64 = 36.0;
/// Beats are numbered from this far apart (old `BEAT_ROOM`).
pub const BEAT_ROOM: f64 = 26.0;
/// A subdivision's tick needs this much room.
pub const SUB_ROOM: f64 = 7.0;
/// A grid bar line needs this much room; fewer are drawn below it.
pub const GRID_BAR_ROOM: f64 = 16.0;
/// A grid beat line needs this much room.
pub const GRID_BEAT_ROOM: f64 = 12.0;

/// Every how many bars one is numbered, so numbered bars are [`BAR_ROOM`]
/// apart: 1, 2, 4 … 128.
#[must_use]
pub fn bars_between_numbers(bar_px: f64) -> usize {
    (0..=7)
        .map(|power| 1usize << power)
        .find(|n| *n as f64 * bar_px >= BAR_ROOM)
        .unwrap_or(128)
}

/// Every how many bars a grid line is drawn, so they're [`GRID_BAR_ROOM`]
/// apart.
#[must_use]
pub fn bars_between_lines(bar_px: f64) -> usize {
    (0..=10)
        .map(|power| 1usize << power)
        .find(|n| *n as f64 * bar_px >= GRID_BAR_ROOM)
        .unwrap_or(1024)
}

/// How many parts a beat is ticked in on the ruler: 4 or 2 where each has
/// [`SUB_ROOM`], else none.
#[must_use]
pub fn subdivisions(beat_px: f64) -> Option<u32> {
    [4u32, 2].into_iter().find(|parts| beat_px / f64::from(*parts) >= SUB_ROOM)
}

/// A tick on the ruler: where (seconds), its weight (0 a bar, 1 a beat, 2
/// a subdivision) and its number, if it shows one.
#[derive(Clone, Debug, PartialEq)]
pub struct Tick {
    pub at: f64,
    pub level: u8,
    pub label: Option<String>,
}

/// The ruler's ticks between `from` and `to` seconds at `zoom` pixels a
/// second, for bars starting at `bars` with `beats` beats each.
#[must_use]
pub fn ticks(bars: &[f64], beats: u32, (from, to): (f64, f64), zoom: f64) -> Vec<Tick> {
    let mut out = Vec::new();
    let beats = beats.max(1);
    let length = |i: usize| {
        bars.get(i + 1)
            .map_or_else(|| if i > 0 { bars[i] - bars[i - 1] } else { 2.0 }, |next| next - bars[i])
    };
    let first = bars.partition_point(|at| *at < from).saturating_sub(1);
    let Some(bar_px) = bars.get(first).map(|_| length(first) * zoom) else {
        return out;
    };
    if bar_px < 2.0 {
        return out;
    }
    let numbered = bars_between_numbers(bar_px);
    let lined = bars_between_lines(bar_px);
    let beat_px = bar_px / f64::from(beats);
    let subs = subdivisions(beat_px);
    for (i, start) in bars.iter().enumerate().skip(first) {
        if *start > to {
            break;
        }
        let bar = length(i);
        let label = (i % numbered == 0).then(|| (i + 1).to_string());
        if label.is_some() || i % lined == 0 {
            out.push(Tick {
                at: *start,
                level: 0,
                label,
            });
        }
        if beat_px < GRID_BEAT_ROOM / 2.0 {
            continue;
        }
        for beat in 0..beats {
            let at = start + bar * f64::from(beat) / f64::from(beats);
            if beat > 0 {
                out.push(Tick {
                    at,
                    level: 1,
                    label: (beat_px >= BEAT_ROOM).then(|| format!("{}.{}", i + 1, beat + 1)),
                });
            }
            if let Some(parts) = subs {
                for part in 1..parts {
                    out.push(Tick {
                        at: at + bar / f64::from(beats) * f64::from(part) / f64::from(parts),
                        level: 2,
                        label: None,
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_bars_stay_36_px_apart() {
        assert_eq!(bars_between_numbers(80.0), 1);
        assert_eq!(bars_between_numbers(20.0), 2);
        assert_eq!(bars_between_numbers(5.0), 8);
        assert_eq!(bars_between_numbers(0.1), 128);
    }

    #[test]
    fn beats_split_into_four_or_two_where_there_is_room() {
        assert_eq!(subdivisions(40.0), Some(4));
        assert_eq!(subdivisions(20.0), Some(2));
        assert_eq!(subdivisions(10.0), None);
    }

    #[test]
    fn a_wide_bar_has_its_number_its_beats_numbered_and_their_quarters() {
        // 2 s bars at 100 px/s: 200 px a bar, 50 a beat.
        let ticks = ticks(&[0.0, 2.0, 4.0], 4, (0.0, 1.9), 100.0);
        assert_eq!(
            ticks[0],
            Tick {
                at: 0.0,
                level: 0,
                label: Some("1".into())
            }
        );
        assert!(ticks.contains(&Tick {
            at: 0.5,
            level: 1,
            label: Some("1.2".into())
        }));
        assert_eq!(ticks.iter().filter(|tick| tick.level == 2).count(), 4 * 3, "each beat in quarters");
    }

    #[test]
    fn far_out_only_every_few_bars_is_numbered_and_no_beats_show() {
        // 2 s bars at 4 px/s: 8 px a bar.
        let bars: Vec<f64> = (0..64).map(|n| f64::from(n) * 2.0).collect();
        let ticks = ticks(&bars, 4, (0.0, 128.0), 4.0);
        assert!(ticks.iter().all(|tick| tick.level == 0), "bars only");
        let numbered: Vec<_> = ticks.iter().filter_map(|tick| tick.label.clone()).take(3).collect();
        assert_eq!(numbered, ["1", "9", "17"], "every 8th: 36 px apart");
    }
}
