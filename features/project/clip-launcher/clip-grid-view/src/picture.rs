//! A clip's waveform or notes, small: one SVG path, the clip's whole length
//! across a box [`WIDE`] by [`TALL`]. What they're drawn from is the
//! arrangement's: this only shapes it.

use std::fmt::Write as _;

/// The box: as many columns as a waveform has points.
pub const WIDE: usize = 64;
pub const TALL: f32 = 16.0;

/// A waveform from how loud each of its columns is, standing about the
/// middle. The loudest reaches the edges: a quiet clip is still one.
#[must_use]
pub fn wave(loud: &[f32]) -> Option<String> {
    let loudest = loud.iter().copied().fold(0.0_f32, f32::max);
    if loudest < 0.001 {
        return None;
    }
    let middle = TALL / 2.0;
    let half = |loud: f32| (loud / loudest * middle).max(0.2);
    let mut path = format!("M0 {middle}");
    let column = WIDE as f32 / loud.len() as f32;
    for (at, loud) in loud.iter().enumerate() {
        write!(path, "V{:.1}H{:.1}", middle - half(*loud), (at + 1) as f32 * column).expect("a string takes it");
    }
    for (at, loud) in loud.iter().enumerate().rev() {
        write!(path, "V{:.1}H{:.1}", middle + half(*loud), at as f32 * column).expect("a string takes it");
    }
    path.push('Z');
    Some(path)
}

/// A note: where it starts and how long it is, in parts of its clip, and its
/// pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub start: f32,
    pub length: f32,
    pub pitch: u8,
}

/// Notes as bars, from the lowest there is to the highest, never closer than
/// an octave: a one-note part is a line in the middle.
#[must_use]
pub fn notes(bars: impl Iterator<Item = Bar> + Clone) -> Option<String> {
    let low = bars.clone().map(|bar| bar.pitch).min()?;
    let high = bars.clone().map(|bar| bar.pitch).max()?;
    let most = f32::from((high - low).max(12));
    let top = f32::midpoint(f32::from(high), f32::from(low)) + most / 2.0;
    let (wide, thick) = (WIDE as f32, 1.4);
    let mut path = String::new();
    for bar in bars.filter(|bar| bar.start < 1.0) {
        let left = bar.start.max(0.0) * wide;
        let right = ((bar.start + bar.length).min(1.0) * wide).max(left + 0.5);
        let y = (top - f32::from(bar.pitch)) / most * (TALL - thick);
        write!(path, "M{left:.1} {y:.1}H{right:.1}V{:.1}H{left:.1}Z", y + thick).expect("a string takes it");
    }
    (!path.is_empty()).then_some(path)
}
