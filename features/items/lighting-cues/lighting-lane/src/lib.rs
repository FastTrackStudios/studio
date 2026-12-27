//! Ignition's lighting on the shared timeline (`timeline-lanes`): the song's
//! lighting items as its arrangement, a lane for each track that holds any
//! (the show's looks, cues, hits and roles, as its `.ignition` sidecar or
//! the song's own session names them), each item's clips painted in its
//! box in the show's colours.
//!
//! Read from plain values: the items and tracks of the show's document (a
//! sidecar's, or the session's when the show is embedded in it), its show
//! document and the song's tempo map. No audio, MIDI, chart or lyric lanes,
//! and nothing here edits.

use std::sync::Arc;

use ::theme::pages::{Canvas, SlotAt, text};
use kurbo::{BezPath, Shape as _, Stroke};
use lighting_item_preview::{LightPreview, ShowColours};
use peniko::{Brush, Color, Fill};
use timeline_lanes::{Item, Lane};

/// How tall a lighting lane is drawn, pixels: at least [`LANE_HEIGHT`],
/// and [`INNER_HEIGHT`] for each of its items' own lanes, up to [`MOST_HEIGHT`].
pub const LANE_HEIGHT: f64 = 44.0;
pub const INNER_HEIGHT: f64 = 12.0;
pub const MOST_HEIGHT: f64 = 160.0;

/// What the lanes are read from: the show's document's items and tracks,
/// its show, and the song's tempo map.
#[derive(Clone, Copy)]
pub struct Show<'a, I = &'a [item::Item]> {
    pub items: I,
    pub tracks: &'a [track::Track],
    pub show: &'a show::ShowDocument,
    pub tempo: &'a tempo_map::TempoMap,
}

/// A lane for each track that holds lighting items, in the tracks' order,
/// named as the track is; each item named by what it plays (its first
/// clip's cue, look or scene, `Chorus · Wash +2`) with its clips in its box.
#[must_use]
pub fn lanes<'a>(of: Show<'_, impl IntoIterator<Item = &'a item::Item> + Copy>) -> Vec<Lane> {
    let colours = ShowColours::of(of.show);
    of.tracks
        .iter()
        .filter_map(|track| {
            // The most lanes any of its items has.
            let mut inner = 1;
            let mut items: Vec<Item> = of
                .items
                .into_iter()
                .filter(|item| item.track == track.id && item.kind == lighting_item::KIND)
                .map(|item| {
                    let preview = lighting_item_preview::preview(item, of.show, of.tempo, &colours);
                    inner = inner.max(preview.as_ref().map_or(1, |preview| preview.lanes.len()));
                    let fill = preview.map(|preview| {
                        let key = clips_key(&preview);
                        let length = item.length;
                        let fill: arrangement_canvas::Fill = Arc::new(move |canvas: &mut dyn Canvas, slot: &SlotAt<'_>| {
                            if slot.name == "swatches" {
                                paint_clips(canvas, slot, &preview, (slot.rect.width() / length.max(f64::EPSILON)) as f32);
                            }
                        });
                        (fill, key)
                    });
                    Item {
                        start: item.position,
                        length: item.length,
                        name: lighting_item_preview::name(item, of.show),
                        colour: None,
                        page: "item.lighting",
                        muted: item.muted,
                        fill,
                        wave: None,
                    }
                })
                .collect();
            if items.is_empty() {
                return None;
            }
            items.sort_by(|a, b| a.start.total_cmp(&b.start));
            let height = (inner as f64 * INNER_HEIGHT + 4.0).clamp(LANE_HEIGHT, MOST_HEIGHT);
            Some(Lane {
                name: track.name.clone(),
                height,
                colour: None,
                items,
            })
        })
        .collect()
}

/// A number that differs when what an item's clips draw does.
fn clips_key(preview: &LightPreview) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{preview:?}").hash(&mut hasher);
    hasher.finish()
}

fn fill(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, color: Color, shape: &BezPath) {
    canvas.fill(slot.at, Fill::NonZero, &Brush::Solid(color), None, shape);
}

/// A lighting item's clips, each on its lane in its cue's own colour (the
/// show's data) with its name, its fades shaded; a muted clip hollow. What
/// Session's arrangement and Ignition's lane both draw in an item's
/// `%swatches` slot.
pub fn paint_clips(canvas: &mut dyn Canvas, slot: &SlotAt<'_>, lights: &LightPreview, pixels_per_second: f32) {
    let at = slot.rect;
    let lane_h = at.height() / lights.lanes.len().max(1) as f64;
    let pps = f64::from(pixels_per_second);
    for clip in &lights.clips {
        let colour = clip
            .colour
            .as_deref()
            .and_then(::theme::look::Color::hex)
            .map_or(slot.ink, ::theme::pages::paint_of);
        let opacity = 0.35 + 0.55 * clip.intensity.clamp(0.0, 1.0);
        // A clip the item's start was trimmed into starts at the box's edge.
        let (x, x_end) = (
            at.x0 + f64::from(clip.start) * pps,
            at.x0 + f64::from(clip.start + clip.length) * pps,
        );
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

#[cfg(test)]
mod tests;
