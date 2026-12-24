//! What only the engine has, painted into a page's slot: audio's waveform
//! (`%peaks`) and an envelope (`%curve`). (Session's MIDI notes and
//! lighting clips are painted by their own crates.) Each paints through Frame's
//! canvas in the slot's ink (`arg:ink`) and under its transform, so the same
//! painter fills a page in the window's scene and in the SVG a test reads.

use ::theme::pages::{Canvas, SlotAt};
use kurbo::{BezPath, Rect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};

fn fill(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, color: Color, shape: &BezPath) {
    canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(color), None, shape);
}

/// A waveform: one filled shape mirrored about the middle, a point at the
/// middle of each slice, and the centre line at half the ink (an empty bar
/// still reads as audio, REAPER's way).
pub fn waveform(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, amps: &[f32]) {
    let at = slot.rect;
    if amps.is_empty() || at.height() <= 3.0 {
        return;
    }
    let span = (amps.len().max(2) - 1) as f64;
    let (mid, half) = (at.y0 + at.height() / 2.0, at.height() / 2.0);
    let x = |i: usize| at.x0 + at.width() * i as f64 / span;
    let mut shape = BezPath::new();
    for (i, a) in amps.iter().enumerate() {
        let point = (x(i), mid - f64::from(a.clamp(0.0, 1.0)) * 0.96 * half);
        if i == 0 { shape.move_to(point) } else { shape.line_to(point) }
    }
    for (i, a) in amps.iter().enumerate().rev() {
        shape.line_to((x(i), mid + f64::from(a.clamp(0.0, 1.0)) * 0.96 * half));
    }
    shape.close_path();
    fill(canvas, slot, slot.ink, &shape);
    let line = Rect::new(at.x0, mid - 0.015 * half, at.x1, mid + 0.015 * half);
    fill(canvas, slot, slot.ink.multiply_alpha(0.5), &line.to_path(0.1));
}

/// An envelope across `at`: linear between points, the first value held
/// back to the start and the last on to the end (REAPER's rule).
pub fn curve_path(points: &[(f32, f32)], at: Rect, pixels_per_second: f32) -> BezPath {
    let mut shape = BezPath::new();
    let (pad, h) = (2.0, (at.height() - 4.0).max(1.0));
    let y = |v: f32| at.y0 + pad + (1.0 - f64::from(v.clamp(0.0, 1.0))) * h;
    for (i, (time, value)) in points.iter().enumerate() {
        let x = at.x0 + f64::from(*time * pixels_per_second);
        if i == 0 {
            shape.move_to((at.x0, y(*value)));
        }
        shape.line_to((x, y(*value)));
    }
    if let Some((_, value)) = points.last() {
        shape.line_to((at.x1, y(*value)));
    }
    shape
}

/// An envelope in its slot: a true 1.2 px line in the slot's ink.
pub fn curve(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, points: &[(f32, f32)], pixels_per_second: f32) {
    if points.is_empty() {
        return;
    }
    canvas.stroke(
        slot.at,
        &Stroke::new(1.2),
        &Brush::Solid(slot.ink),
        &curve_path(points, slot.rect, pixels_per_second),
    );
}
