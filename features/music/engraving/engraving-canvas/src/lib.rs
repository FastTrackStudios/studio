//! The engraver's pages painted onto a Frame canvas: the one engraver for
//! every place music is drawn (the chart view's paper, a MIDI item's
//! notation in the arrangement, #1139), through the canvas every Frame page
//! paints on, so a theme's page holds the music in its slot and a theme's
//! inks colour it.
//!
//! Two steps:
//! - [`record`]: the engraver's paint tier (`VelloSceneRenderer`, the same
//!   one the GPU surface uses) paints a laid-out scene into anyrender's
//!   recording [`Scene`], with the engraver's own fonts (the font bundle
//!   hands them over as font data) and, when a theme gives one, its
//!   [`InkMap`] (ink, line and paper by role).
//! - [`replay`] / [`paint_in`]: the recording drawn onto any
//!   `frame::render::canvas::Canvas` at a transform, clipped to a slot.
//!   Glyph runs (chord symbols, words) are filled as their outlines until
//!   Frame's canvas takes glyph runs itself (frame#70); then they pass
//!   through whole.

use anyrender::recording::RenderCommand;
use anyrender::{Paint, Scene};
use engraver::fonts::ChartFontBundle;
use engraver::renderer::scene_renderer::VelloSceneRenderer;
use engraver::renderer::theme::InkMap;
use engraver::scene::SceneNode;
use frame::render::canvas::Canvas;
use kurbo::{Affine, BezPath, Rect, Shape};
use peniko::{Brush, Fill};
use skrifa::MetadataProvider as _;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};

/// A laid-out chart recorded by the engraver's paint tier, ready to paint
/// onto any Frame canvas, as many times as it's drawn.
pub struct Painted(Scene);

impl Painted {
    /// `root` recorded ([`record`]).
    ///
    /// # Errors
    ///
    /// The engraver's fonts didn't load.
    pub fn record(root: &SceneNode, ink: Option<InkMap>) -> Result<Painted, String> {
        record(root, ink).map(Painted)
    }

    /// The region `page` of it painted in `slot` ([`paint_in`]).
    pub fn paint_in(&self, page: Rect, canvas: &mut dyn Canvas, slot: Rect, at: Affine) {
        paint_in(&self.0, page, canvas, slot, at);
    }
}

/// `root` (a laid-out scene) painted by the engraver's paint tier into a
/// recording, its inks recoloured by `ink` when given.
///
/// # Errors
///
/// The engraver's fonts didn't load.
pub fn record(root: &SceneNode, ink: Option<InkMap>) -> Result<Scene, String> {
    record_with(root, ink, &[])
}

/// [`record`], with `faces` (a family's name and its font) beside the
/// bundle's: what a layout set its text in that the bundle doesn't carry
/// (a part's FreeSerif), or its text falls back to the bundle's own face,
/// measured in one font and drawn in another.
///
/// # Errors
///
/// The engraver's fonts didn't load.
pub fn record_with(root: &SceneNode, ink: Option<InkMap>, faces: &[(&str, std::sync::Arc<Vec<u8>>)]) -> Result<Scene, String> {
    let fonts = ChartFontBundle::shared()?;
    let mut renderer = fonts.configure_renderer(VelloSceneRenderer::new()).with_ink_map(ink);
    for (family, font) in faces {
        renderer = renderer.with_named_font_arc(family, font.clone());
    }
    let mut scene = Scene::new();
    renderer.render(&mut scene, root);
    Ok(scene)
}

/// The region `page` of a recording (scene points) painted in `slot` (the
/// canvas's units, `at` placing them), scaled to fill it and clipped to it:
/// a page of music in a theme page's slot.
pub fn paint_in(scene: &Scene, page: Rect, canvas: &mut dyn Canvas, slot: Rect, at: Affine) {
    canvas.push_clip(at, &slot.to_path(0.1));
    let fit = Affine::translate(slot.origin().to_vec2())
        * Affine::scale_non_uniform(slot.width() / page.width().max(1e-9), slot.height() / page.height().max(1e-9))
        * Affine::translate(-page.origin().to_vec2());
    replay(scene, canvas, at * fit);
    canvas.pop();
}

/// Every command of `scene` drawn onto `canvas` at `at`.
pub fn replay(scene: &Scene, canvas: &mut dyn Canvas, at: Affine) {
    for command in scene.flattened() {
        match command {
            RenderCommand::Fill(fill) => {
                if let Some(brush) = brush(&fill.brush) {
                    canvas.fill(at * fill.transform, fill.fill, &brush, fill.brush_transform, &fill.shape);
                }
            }
            RenderCommand::Stroke(stroke) => {
                if let Some(brush) = brush(&stroke.brush) {
                    canvas.stroke(at * stroke.transform, &stroke.style, &brush, &stroke.shape);
                }
            }
            RenderCommand::PushLayer(layer) if layer.alpha < 1.0 => canvas.push_opacity(at * layer.transform, layer.alpha, &layer.clip),
            RenderCommand::PushLayer(layer) => canvas.push_clip(at * layer.transform, &layer.clip),
            RenderCommand::PushClipLayer(clip) => canvas.push_clip(at * clip.transform, &clip.clip),
            RenderCommand::PopLayer => canvas.pop(),
            RenderCommand::GlyphRun(run) => {
                let Some(brush) = brush(&run.brush) else { continue };
                let Ok(font) = skrifa::FontRef::from_index(run.font_data.data.as_ref(), run.font_data.index) else {
                    continue;
                };
                let glyph_at = run.glyph_transform.unwrap_or(Affine::IDENTITY);
                for glyph in &run.glyphs {
                    if let Some(outline) = outline(&font, glyph.id, run.font_size) {
                        // Font outlines are y up; the run's space is y down.
                        let placed = at
                            * run.transform
                            * Affine::translate((f64::from(glyph.x), f64::from(glyph.y)))
                            * glyph_at
                            * Affine::scale_non_uniform(1.0, -1.0);
                        canvas.fill(placed, Fill::NonZero, &brush, None, &outline);
                    }
                }
            }
            // A soft shadow has no place on a page of music; drawn as its box.
            RenderCommand::BoxShadow(shadow) => canvas.fill(
                at * shadow.transform,
                Fill::NonZero,
                &Brush::Solid(shadow.brush),
                None,
                &shadow.rect.to_path(0.1),
            ),
        }
    }
}

/// A recorded paint as a canvas brush: a colour or a gradient (the
/// engraver paints nothing else).
fn brush(paint: &Paint) -> Option<Brush> {
    match paint {
        Paint::Solid(color) => Some(Brush::Solid(*color)),
        Paint::Gradient(gradient) => Some(Brush::Gradient(gradient.clone())),
        _ => None,
    }
}

/// Glyph `id`'s outline at `size`, in font space (y up).
fn outline(font: &skrifa::FontRef<'_>, id: u32, size: f32) -> Option<BezPath> {
    let glyph = font.outline_glyphs().get(skrifa::GlyphId::new(id))?;
    let mut pen = Pen(BezPath::new());
    glyph
        .draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut pen)
        .ok()?;
    Some(pen.0)
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(cx1), f64::from(cy1)),
            (f64::from(x), f64::from(y)),
        );
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

#[cfg(test)]
mod tests;
