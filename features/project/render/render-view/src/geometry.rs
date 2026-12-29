//! What the Render window draws, as numbers and paths, from a render's
//! report: a file's waveform (each channel's peaks a slice at a time, the
//! slices that clip apart, to be drawn red), loudness over time as a line,
//! where a level sits on the meter, and the readout under the pointer.

use render::{FileReport, SILENCE};

/// The meter's scale, dBFS: from here to full scale, and a little over
/// (what clips shows past 0).
pub const METER_FLOOR_DB: f64 = -60.0;
pub const METER_TOP_DB: f64 = 3.0;

/// The loudness chart's scale, LUFS.
pub const LOUDNESS_TOP: f64 = 0.0;
pub const LOUDNESS_FLOOR: f64 = -60.0;

/// Where `db` sits on the meter, 0 (its floor) to 1 (its top).
#[must_use]
pub fn meter_at(db: f64) -> f64 {
    ((db - METER_FLOOR_DB) / (METER_TOP_DB - METER_FLOOR_DB)).clamp(0.0, 1.0)
}

/// The meter's scale marks: each dB value labelled, at its place.
#[must_use]
pub fn meter_marks() -> Vec<(f64, String)> {
    (0..=10)
        .map(|n| -60.0 + 6.0 * f64::from(n))
        .map(|db| (meter_at(db), format!("{db:.0}")))
        .collect()
}

/// A file's waveform, channel `channel`, drawn `w` wide in a lane `h`
/// tall: one path of every slice that doesn't clip, one of every slice
/// that does (drawn red), each slice a bar from its lowest to its highest
/// sample. Samples past full scale draw to the lane's edge. A file not yet
/// rendered to its end draws as far as it's got.
#[must_use]
pub fn waveform(file: &FileReport, channel: usize, w: f64, h: f64) -> (String, String) {
    let series = &file.series;
    let slices = slices_across(file);
    let step = w / slices.max(1) as f64;
    let mid = h / 2.0;
    let (mut plain, mut clipped) = (String::new(), String::new());
    for (n, peaks) in series.peaks.iter().enumerate() {
        let Some(&[high, low]) = peaks.get(channel) else { continue };
        let (top, bottom) = (
            mid - f64::from(high.clamp(-1.0, 1.0)) * mid,
            mid - f64::from(low.clamp(-1.0, 1.0)) * mid,
        );
        let x = n as f64 * step;
        let bar = format!(
            "M{x:.2} {top:.2}h{w:.2}V{bottom:.2}h-{w:.2}Z",
            w = step.max(0.6),
            bottom = bottom.max(top + 0.6)
        );
        if series.clipped.binary_search(&(n as u32)).is_ok() {
            clipped.push_str(&bar);
        } else {
            plain.push_str(&bar);
        }
    }
    (plain, clipped)
}

/// How many slices the whole file is: what its waveform is drawn across.
#[must_use]
pub fn slices_across(file: &FileReport) -> usize {
    let slice = file.series.slice_s.max(1e-6);
    ((file.length_s / slice).ceil() as usize).max(file.series.peaks.len()).max(1)
}

/// What counts as silence at a file's end: -80 dBFS, over a 16-bit file's
/// dither and under what anyone hears of a tail.
const SILENT: f32 = 1e-4;

/// How long a file is silent at its end, seconds, when that is 5 s or more:
/// something lies far to the right of the song, so it ends minutes late.
/// None for a file that is silent all through, or not yet all there.
#[must_use]
pub fn silent_end(file: &FileReport) -> Option<f64> {
    let peaks = &file.series.peaks;
    if peaks.len() < slices_across(file) {
        return None;
    }
    let sounds = |slice: &Vec<[f32; 2]>| slice.iter().flatten().any(|sample| sample.abs() > SILENT);
    let last = peaks.iter().rposition(sounds)?;
    let silent_s = file.length_s - (last + 1) as f64 * file.series.slice_s;
    (silent_s >= 5.0).then_some(silent_s)
}

/// Where `lufs` sits on the loudness chart `h` tall: 0 at its top.
#[must_use]
pub fn loudness_y(lufs: f64, h: f64) -> f64 {
    let lufs = lufs.clamp(LOUDNESS_FLOOR, LOUDNESS_TOP);
    h * (LOUDNESS_TOP - lufs) / (LOUDNESS_TOP - LOUDNESS_FLOOR)
}

/// Loudness over time as a line `w` by `h`: each reading at its slice's
/// end. Empty when there are none.
#[must_use]
pub fn loudness_line(file: &FileReport, readings: &[f32], w: f64, h: f64) -> String {
    let step = w / slices_across(file) as f64;
    readings
        .iter()
        .enumerate()
        .map(|(n, lufs)| {
            format!(
                "{}{:.2} {:.2}",
                if n == 0 { 'M' } else { 'L' },
                (n + 1) as f64 * step,
                loudness_y(f64::from(*lufs), h)
            )
        })
        .collect()
}

/// What's under the pointer at `x` of `w` across a file's chart: its time,
/// each channel's peak there and the momentary and short-term loudness,
/// as one line. None past the file's end or off the chart.
#[must_use]
pub fn readout(file: &FileReport, x: f64, w: f64) -> Option<String> {
    if !(0.0..=w).contains(&x) || w <= 0.0 {
        return None;
    }
    let at_s = x / w * file.length_s;
    let slice = ((x / w) * slices_across(file) as f64) as usize;
    let peaks = file.series.peaks.get(slice.min(file.series.peaks.len().checked_sub(1)?))?;
    let peak = peaks
        .iter()
        .map(|side| {
            let level = f64::from(side[0].abs().max(side[1].abs()));
            if level > 0.0 {
                format!("{:+.1}", 20.0 * level.log10())
            } else {
                "-inf".to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" / ");
    let lufs = |values: &[f32]| {
        values
            .get(slice)
            .map_or_else(|| "–".to_owned(), |v| render_page::lufs(f64::from(*v)))
    };
    Some(format!(
        "{}  peak {peak} dB  LUFS-M {}  LUFS-S {}",
        render_page::length(at_s),
        lufs(&file.series.momentary),
        lufs(&file.series.short_term)
    ))
}

/// A meter's readout: its hold in dB to one place with its sign, `-inf`
/// for nothing.
#[must_use]
pub fn hold_text(db: f64) -> String {
    if db <= SILENCE { "-inf".to_owned() } else { format!("{db:+.1}") }
}

/// About how wide a label's letter is, in the chart's 1000 across.
const LETTER: f64 = 6.0;

/// The labels that fit, each `(x, end, name)` in the chart's 1000 across:
/// a region's name inside the region, and none over the one before it.
#[must_use]
pub fn labels_that_fit(labels: impl IntoIterator<Item = (f64, Option<f64>, String)>) -> Vec<(f64, Option<f64>, String)> {
    let mut shown: Vec<(f64, Option<f64>, String)> = Vec::new();
    let mut free_from = f64::NEG_INFINITY;
    for (x, end, name) in labels {
        let wide = name.chars().count() as f64 * LETTER + 6.0;
        let inside = end.is_none_or(|end| end - x >= wide);
        if inside && x >= free_from && !name.is_empty() {
            free_from = x + wide;
            shown.push((x, end, name));
        }
    }
    shown
}
