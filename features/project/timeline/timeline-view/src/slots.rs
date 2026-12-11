//! What only Session's engine has, painted into a page's slot: a MIDI
//! item's notes (`%notes`). A waveform and an envelope are the shared
//! timeline's (`timeline_lanes::slots`); a lighting item's clips are
//! Ignition's lane's (`lighting_lane::paint_clips`). Each paints through Frame's
//! canvas in the slot's ink (`arg:ink`) and under its transform, so the same
//! painter fills a page in the window's scene and in the SVG a test reads.

use ::theme::pages::{Canvas, SlotAt};
use kurbo::{BezPath, Rect, Shape as _};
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

