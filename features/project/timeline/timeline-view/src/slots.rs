//! What only Session's engine has, painted into a page's slot: a MIDI
//! item's notes (`%notes`) and a lighting item's clips (`%swatches`). A
//! waveform and an envelope are the shared timeline's (`timeline_lanes::slots`). Each paints through Frame's
//! canvas in the slot's ink (`arg:ink`) and under its transform, so the same
//! painter fills a page in the window's scene and in the SVG a test reads.

use ::theme::pages::{Canvas, SlotAt, text};
use kurbo::{BezPath, Rect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};
use timeline_view_model::NotePreview;

fn fill(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, color: Color, shape: &BezPath) {
    canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(color), None, shape);
}

/// A MIDI item's notes: rows from the lowest note it has to the highest, a
/// semitone either side, so a two-note bassline doesn't draw as two
/// hairlines at the bottom of 128 rows.
pub(crate) fn notes(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, notes: &[NotePreview], length: f32) {
    let at = slot.rect;
    if notes.is_empty() || at.height() <= 3.0 {
        return;
    }
    let lo = notes.iter().map(|n| n.pitch).min().unwrap_or(60).saturating_sub(1);
    let hi = notes.iter().map(|n| n.pitch).max().unwrap_or(72).saturating_add(1);
    let rows = f64::from((hi - lo + 1).max(2));
    let secs = f64::from(length.max(0.001));
    let (sx, sy) = (at.width() / secs, at.height() / rows);
    let mut shape = BezPath::new();
    for note in notes {
        let x0 = at.x0 + f64::from(note.start) * sx;
        let y0 = at.y0 + (f64::from(hi - note.pitch) + 0.15) * sy;
        let w = f64::from(note.length).max(secs * 0.004) * sx;
        shape.extend(Rect::new(x0, y0, x0 + w, y0 + 0.7 * sy).path_elements(0.1));
    }
    fill(canvas, slot, slot.ink, &shape);
}

/// A lighting item's clips, each on its lane in its cue's own colour (the
/// show's data) with its name, its fades shaded; a muted clip hollow.
pub(crate) fn lights(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, lights: &lighting_item_preview::LightPreview, pixels_per_second: f32) {
    let at = slot.rect;
    let lane_h = at.height() / lights.lanes.len().max(1) as f64;
    let pps = f64::from(pixels_per_second);
    for clip in &lights.clips {
        let colour = clip.colour.as_deref().and_then(::theme::look::Color::hex).map_or(slot.ink, ::theme::pages::paint_of);
        let opacity = 0.35 + 0.55 * clip.intensity.clamp(0.0, 1.0);
        // A clip the item's start was trimmed into starts at the box's edge.
        let (x, x_end) = (at.x0 + f64::from(clip.start) * pps, at.x0 + f64::from(clip.start + clip.length) * pps);
        let x = x.max(at.x0);
        let w = (x_end - x).max(2.0);
        let (y, h) = (at.y0 + lane_h * clip.lane as f64 + 1.0, (lane_h - 2.0).max(2.0));
        let body = kurbo::RoundedRect::new(x, y, x + w, y + h, 2.0).to_path(0.1);
        if !clip.muted {
            fill(canvas, slot, colour.multiply_alpha(opacity), &body);
        }
        canvas.stroke(slot.at, &Stroke::new(1.0), &Brush::Solid(colour.multiply_alpha(opacity)), &body);
        let shade = Color::from_rgba8(0, 0, 0, 115);
        let (fade_in, fade_out) = (f64::from(clip.fade_in) * pps, f64::from(clip.fade_out) * pps);
        if fade_in > 0.5 {
            fill(canvas, slot, shade, &triangle((x, y), (x + fade_in, y), (x, y + h)));
        }
        if fade_out > 0.5 {
            fill(canvas, slot, shade, &triangle((x + w - fade_out, y), (x + w, y), (x + w, y + h)));
        }
        text(canvas, slot.at, (x + 3.0, y + h / 2.0 - 5.0), 9.0, Color::BLACK, &clip.name);
    }
}

fn triangle(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> BezPath {
    let mut shape = BezPath::new();
    shape.move_to(a);
    shape.line_to(b);
    shape.line_to(c);
    shape.close_path();
    shape
}
