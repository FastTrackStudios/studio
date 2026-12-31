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
/// second, for bars starting at `bars` with `beats` beats each (each bar's
/// own, its meter's numerator; the last carried on past them).
#[must_use]
pub fn ticks(bars: &[f64], beats: &[u32], (from, to): (f64, f64), zoom: f64) -> Vec<Tick> {
    let mut out = Vec::new();
    let beats_of = |i: usize| beats.get(i).or(beats.last()).copied().unwrap_or(4).max(1);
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
    for (i, start) in bars.iter().enumerate().skip(first) {
        if *start > to {
            break;
        }
        let bar = length(i);
        let beats = beats_of(i);
        let beat_px = bar * zoom / f64::from(beats);
        let subs = subdivisions(beat_px);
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

/// A magnified ruler can show less than one beat. Subdivide only
/// visible beats, keeping the musical location even between grid lines.
pub fn labels(bars: &[f64], beats: &[u32], (from, to): (f64, f64), zoom: f64) -> Vec<Tick> {
    let mut labels = Vec::new();
    for tick in ticks(bars, beats, (from, to), zoom) {
        if tick.level > 1 {
            continue;
        }
        let i = bars.partition_point(|at| *at <= tick.at).saturating_sub(1);
        let bar = bars
            .get(i + 1)
            .map_or_else(|| if i == 0 { 2. } else { bars[i] - bars[i - 1] }, |end| end - bars[i]);
        let beat = bar / f64::from(beats.get(i).or(beats.last()).copied().unwrap_or(4).max(1));
        let px = beat * zoom;
        if tick.level == 0 || px >= 100. {
            labels.push(tick.clone());
        }
        if px < 200. || tick.at + beat < from {
            continue;
        }
        let parts = 2f64.powf((px / 100.).log2().floor()).min(65536.);
        let start = ((from - tick.at) * parts / beat).ceil().max(1.) as u32;
        let end = (((to - tick.at) * parts / beat).floor() + 1.).min(parts) as u32;
        for part in start..end {
            let at = tick.at + f64::from(part) * beat / parts;
            labels.push(Tick {
                at,
                level: 1,
                label: Some(format!("{at:.4}s")),
            });
        }
    }
    labels
}

#[test]
fn a_window_between_beats_still_has_a_scale() {
    let shown = labels(&[0., 2.], &[4], (0.211, 0.217), 200_000.);
    assert!(shown.iter().filter(|tick| (0.211..0.217).contains(&tick.at)).count() >= 5);
}

/// What the ruler row shows besides its ticks (Logic's bar ruler): the
/// meter changes, the loop range, where the project ends and the comments on
/// the mix.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RulerMarks {
    /// Each meter change, in time order, drawn ending just before its
    /// barline.
    pub signs: Vec<Sign>,
    /// The loop range (seconds) and whether the transport loops it.
    pub cycle: Option<Cycle>,
    /// Where the project ends, seconds: the row hatched past it.
    pub end: Option<f64>,
    /// The comments on the mix, in song order.
    pub pins: Vec<Pin>,
}

/// A comment on the mix: a disc at its moment, and a line as far as it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub at: f64,
    /// Where its range ends, seconds.
    pub until: Option<f64>,
    /// Whoever wrote it.
    pub ink: peniko::Color,
}

/// A pin's disc: half as wide as it is, px, and how far its middle is from
/// the row's foot.
pub const PIN: (f64, f64) = (4.0, 6.0);

/// A meter change at a barline, drawn as a stacked fraction (numerator
/// over denominator, no slash: Logic's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sign {
    pub at: f64,
    pub numerator: String,
    pub denominator: String,
}

/// The loop range across the ruler row: from `start` to `end` seconds,
/// lit while `on` (the transport looping it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    pub start: f64,
    pub end: f64,
    pub on: bool,
}

/// How wide a digit of a stacked meter is, px (its pages' 8 px semibold).
pub const DIGIT_W: f64 = 5.0;
/// The gap between a meter's stack and its barline, px.
pub const SIGN_GAP: f64 = 2.0;
/// How wide one tile of the hatching past the project's end is, px: its
/// stripes repeat every tile, so tiles side by side join.
pub const HATCH_W: f64 = 8.0;
/// Where a bar's number starts right of its line, and how wide a digit of
/// it is (`ruler.tick`'s 11 px semibold).
pub const BAR_LABEL: (f64, f64) = (5.0, 7.0);
/// Where a beat's number starts right of its line, and how wide a
/// character of it is (`ruler.tick`'s 9 px).
pub const BEAT_LABEL: (f64, f64) = (4.0, 5.5);

/// How wide a stacked meter is: its wider line's digits.
#[must_use]
pub fn stack_width(numerator: &str, denominator: &str) -> f64 {
    numerator.chars().count().max(denominator.chars().count()) as f64 * DIGIT_W
}

/// One meter change laid out in the ruler row: its stack's left and width
/// (px across the lanes' box), its time and its two lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignAt<'a> {
    pub at: f64,
    pub left: f64,
    pub width: f64,
    pub lines: (&'a str, &'a str),
}

/// The meter changes on screen, each stack ending [`SIGN_GAP`] before its
/// barline (`x_of` its time). Those wholly off the `width` wide box are
/// left out.
#[must_use]
pub fn sign_labels(signs: &[Sign], x_of: impl Fn(f64) -> f64, width: f64) -> Vec<SignAt<'_>> {
    signs
        .iter()
        .filter_map(|sign| {
            let right = x_of(sign.at) - SIGN_GAP;
            let wide = stack_width(&sign.numerator, &sign.denominator);
            (right > 0.0 && right - wide < width).then_some(SignAt {
                at: sign.at,
                left: right - wide,
                width: wide,
                lines: (&sign.numerator, &sign.denominator),
            })
        })
        .collect()
}

/// Where a tick's number is drawn at `x`: its left and right, px.
#[must_use]
pub fn label_span(tick: &Tick, x: f64) -> Option<(f64, f64)> {
    let (pad, char_w) = if tick.level == 0 { BAR_LABEL } else { BEAT_LABEL };
    tick.label
        .as_ref()
        .map(|label| (x + pad, x + pad + label.chars().count() as f64 * char_w))
}

/// The ticks (in time order) as drawn, each with its `x` (`x_of` its
/// time), so no text is drawn over text and no line crosses text: a number
/// that would meet a `taken` span (a meter's stack, its left and right) is
/// left out, its line kept; a tick whose line falls under a number drawn
/// before it, or in a `taken` span, isn't drawn.
#[must_use]
pub fn clear_ticks(ticks: Vec<Tick>, x_of: impl Fn(f64) -> f64, taken: &[(f64, f64)]) -> Vec<(f64, Tick)> {
    let inside = |x: f64, (left, right): (f64, f64)| x > left && x < right;
    let mut covered = f64::NEG_INFINITY;
    let mut out = Vec::with_capacity(ticks.len());
    for mut tick in ticks {
        let x = x_of(tick.at);
        if x < covered || taken.iter().any(|span| inside(x, *span)) {
            continue;
        }
        if let Some((left, right)) = label_span(&tick, x) {
            if taken.iter().any(|(from, to)| left < *to && right > *from) {
                tick.label = None;
            } else {
                covered = right;
            }
        }
        out.push((x, tick));
    }
    out
}

/// The span from `x0` to `x1` px cut to a `width` wide box: its left and
/// width, or none when less than a pixel of it shows.
#[must_use]
pub fn on_screen(x0: f64, x1: f64, width: f64) -> Option<(f64, f64)> {
    let (left, right) = (x0.max(0.0), x1.min(width));
    (right - left >= 1.0).then_some((left, right - left))
}

/// Where each tile of the hatching past the project's end (`end_x` px
/// across the box) is placed, its left: from the end (or the first tile
/// at or left of the box's left edge, kept on the end's step so the
/// stripes scroll with the time) to the box's right.
#[must_use]
pub fn hatch_tiles(end_x: f64, width: f64) -> Vec<f64> {
    let first = if end_x >= 0.0 {
        end_x
    } else {
        end_x + ((-end_x) / HATCH_W).floor() * HATCH_W
    };
    let mut out = Vec::new();
    let mut left = first;
    while left < width {
        out.push(left);
        left += HATCH_W;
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
        let ticks = ticks(&[0.0, 2.0, 4.0], &[4], (0.0, 1.9), 100.0);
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
        let ticks = ticks(&bars, &[4], (0.0, 128.0), 4.0);
        assert!(ticks.iter().all(|tick| tick.level == 0), "bars only");
        let numbered: Vec<_> = ticks.iter().filter_map(|tick| tick.label.clone()).take(3).collect();
        assert_eq!(numbered, ["1", "9", "17"], "every 8th: 36 px apart");
    }

    #[test]
    fn a_meter_is_a_stack_as_wide_as_its_wider_line_ending_just_before_its_barline() {
        let meter = |at: f64, n: &str, d: &str| Sign {
            at,
            numerator: n.into(),
            denominator: d.into(),
        };
        let signs = [meter(0.01, "3", "4"), meter(2.0, "12", "8"), meter(100.0, "7", "8")];
        let laid = sign_labels(&signs, |at| at * 50.0, 800.0);
        assert_eq!(laid.len(), 1, "the one hidden left of 0 and the one far right are left out");
        assert_eq!(laid[0].width, stack_width("12", "8"), "12 over 8: as wide as 12");
        assert_eq!(laid[0].width, 2.0 * DIGIT_W);
        assert_eq!(
            laid[0].left + laid[0].width,
            100.0 - SIGN_GAP,
            "ends just before the barline at 100"
        );
        assert_eq!(laid[0].lines, ("12", "8"));
    }

    #[test]
    fn no_line_crosses_a_number_and_no_number_is_drawn_over_a_meter() {
        let tick = |at: f64, level: u8, label: Option<&str>| Tick {
            at,
            level,
            label: label.map(Into::into),
        };
        // 1 px a unit: bar 18's number spans 5..19, so the quarter at 10 and
        // the beat at 15 go; the beat at 25 stays.
        let ticks = vec![
            tick(0.0, 0, Some("18")),
            tick(10.0, 2, None),
            tick(15.0, 1, None),
            tick(25.0, 1, None),
        ];
        let drawn: Vec<f64> = clear_ticks(ticks, |at| at, &[]).iter().map(|(x, _)| *x).collect();
        assert_eq!(drawn, [0.0, 25.0]);
        // A short bar: bar 14 at 24, the meter changing at 40, its stack
        // over 28..38. Bar 14's number (29..43) gives way, its line kept; a
        // quarter inside the stack goes, one past it stays.
        let ticks = vec![
            tick(24.0, 0, Some("14")),
            tick(34.0, 2, None),
            tick(39.0, 2, None),
            tick(40.0, 0, Some("15")),
        ];
        let drawn = clear_ticks(ticks, |at| at, &[(28.0, 38.0)]);
        let shown: Vec<(f64, Option<String>)> = drawn.iter().map(|(x, t)| (*x, t.label.clone())).collect();
        assert_eq!(
            shown,
            [(24.0, None), (39.0, None), (40.0, Some("15".into()))],
            "never text over text"
        );
    }

    #[test]
    fn a_span_is_cut_to_the_box() {
        assert_eq!(on_screen(-20.0, 50.0, 100.0), Some((0.0, 50.0)));
        assert_eq!(on_screen(80.0, 300.0, 100.0), Some((80.0, 20.0)));
        assert_eq!(on_screen(120.0, 300.0, 100.0), None, "right of the box");
        assert_eq!(on_screen(-50.0, -10.0, 100.0), None, "left of it");
    }

    #[test]
    fn the_hatching_starts_at_the_end_and_keeps_its_step_scrolled_past() {
        assert_eq!(hatch_tiles(90.0, 110.0), vec![90.0, 98.0, 106.0]);
        assert_eq!(hatch_tiles(-20.0, 10.0), vec![-4.0, 4.0], "on the end's step: -20 + 2 tiles");
        assert!(hatch_tiles(200.0, 100.0).is_empty(), "the end right of the box");
    }

    #[test]
    fn a_bar_where_the_meter_changes_keeps_its_number_beside_the_stack() {
        // 120 bpm: 5/4 bars of 2.5 s from 16 s, then 6/8 bars of 1.5 s from 21 s.
        let bars = [16.0, 18.5, 21.0, 22.5, 24.0];
        let zoom = 23.0;
        let ticks: Vec<Tick> = ticks(&bars, &[6], (15.0, 25.0), zoom)
            .into_iter()
            .filter(|tick| tick.level == 0)
            .collect();
        let signs = [Sign {
            at: 21.0,
            numerator: "6".into(),
            denominator: "8".into(),
        }];
        let laid = sign_labels(&signs, |at| (at * zoom).floor(), 10_000.0);
        let taken: Vec<(f64, f64)> = laid
            .iter()
            .map(|sign| (sign.left.round(), sign.left.round() + sign.width))
            .collect();
        let drawn = clear_ticks(ticks, |at| (at * zoom).floor(), &taken);
        let numbered: Vec<String> = drawn.iter().filter_map(|(_, tick)| tick.label.clone()).collect();
        assert!(
            numbered.contains(&"3".to_string()),
            "the bar where 6/8 starts keeps its number: {numbered:?}"
        );
    }

    #[test]
    fn every_bar_keeps_its_number_through_the_demos_meter_changes() {
        // The demo: 4/4 at 120 to 16 s, 5/4 to 21 s, 6/8 to 27 s, then 4/4 at 96.
        let mut bars: Vec<f64> = (0..8).map(|n| f64::from(n) * 2.0).collect();
        bars.extend([16.0, 18.5, 21.0, 22.5, 24.0, 25.5, 27.0, 29.5, 32.0]);
        let zoom = 46.5;
        let x_of = |at: f64| (at * zoom).floor();
        let ticks: Vec<Tick> = ticks(&bars, &[4], (15.0, 33.0), zoom)
            .into_iter()
            .filter(|tick| tick.level == 0)
            .collect();
        let signs = [
            Sign {
                at: 16.0,
                numerator: "5".into(),
                denominator: "4".into(),
            },
            Sign {
                at: 21.0,
                numerator: "6".into(),
                denominator: "8".into(),
            },
            Sign {
                at: 27.0,
                numerator: "4".into(),
                denominator: "4".into(),
            },
        ];
        let laid = sign_labels(&signs, x_of, 10_000.0);
        let taken: Vec<(f64, f64)> = laid
            .iter()
            .map(|sign| (sign.left.round(), sign.left.round() + sign.width))
            .collect();
        let numbered: Vec<String> = clear_ticks(ticks, x_of, &taken)
            .into_iter()
            .filter_map(|(_, tick)| tick.label)
            .collect();
        assert_eq!(
            numbered,
            ["8", "9", "10", "11", "12", "13", "14", "15", "16", "17"],
            "a meter's stack never hides a bar's number"
        );
    }

    #[test]
    fn each_bar_is_notched_in_its_own_meters_beats() {
        // A 4/4 bar of 2 s, then a 6/8 bar of 1.5 s (six eighths), at 100 px a second.
        let beats: Vec<f64> = ticks(&[0.0, 2.0, 3.5], &[4, 6, 6], (0.0, 3.4), 100.0)
            .into_iter()
            .filter(|tick| tick.level == 1)
            .map(|tick| (tick.at * 100.0).round() / 100.0)
            .collect();
        assert_eq!(
            beats,
            [0.5, 1.0, 1.5, 2.25, 2.5, 2.75, 3.0, 3.25],
            "three beats after the 4/4 bar's first, five after the 6/8's"
        );
    }
}

/// Space labels in integral units. Index from the origin so scrolling never
/// changes their phase or accumulates fractional frame error.
pub fn absolute_ticks(mode: timeline::RulerMode, rate: timeline::FrameRate, hz: u32, (left, right): (f64, f64), zoom: f64) -> Vec<Tick> {
    use timeline::RulerMode::*;
    let units = match mode {
        Bars => return Vec::new(),
        Time => 1000.,
        Samples => f64::from(hz.max(1)),
        Frames => rate.fps(),
    };
    if !(zoom > 0. && right >= left) {
        return Vec::new();
    }
    // Prefer whole seconds on a distant timecode scale. At close zoom
    // choose integral frames or sample counts on a 1, 2, 5 scale.
    let minimum = 112. / zoom;
    let nominal = if mode == Frames && minimum >= 1. { rate.fps().round() } else { 1. };
    let mut step = nominal;
    while step * 10. < minimum * units {
        step *= 10.;
    }
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|n| n * step / units)
        .find(|step| *step >= minimum)
        .unwrap_or(minimum);
    let start = (left / step).ceil() as u64;
    let end = (right / step) as u64;
    (start..=end.min(start.saturating_add(4096)))
        .map(|index| {
            let at = index as f64 * step;
            Tick {
                at,
                level: 0,
                label: Some(mode.label(at, hz, rate)),
            }
        })
        .collect()
}

#[test]
fn ruler_rates_are_stable_under_scroll() {
    use timeline::{FrameRate, RulerMode};
    let ticks = absolute_ticks(RulerMode::Frames, FrameRate::Drop2997, 44100, (60., 61.), 5000.);
    assert!(ticks.iter().any(|tick| tick.label.as_deref() == Some("0:01:00;02")));
    assert!(ticks.windows(2).all(|pair| (pair[1].at - pair[0].at) * 5000. >= 112.));
}
