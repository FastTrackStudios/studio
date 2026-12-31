//! A window's scene as a page canvas that draws pictures too.

use frame::theme::runtime::Canvas;
use kurbo::{Affine, Shape as _};

/// A scene as a page canvas, as Frame's [`frame::theme::runtime::AnyRender`]
/// draws one, and images drawn as images (Frame's draws an image brush as
/// nothing): what the arrangement's recorded path and the audio editor are painted
/// with. A workaround: once FastTrackStudios/frame#71 is fixed and the pin
/// moved past it, both use `AnyRender` again and this goes.
pub struct Painting<'a, S: anyrender::PaintScene>(pub frame::theme::runtime::AnyRender<'a, S>);

impl<S: anyrender::PaintScene> Canvas for Painting<'_, S> {
    fn fill(
        &mut self,
        transform: Affine,
        rule: peniko::Fill,
        brush: &peniko::Brush,
        brush_transform: Option<Affine>,
        shape: &kurbo::BezPath,
    ) {
        match brush {
            peniko::Brush::Image(image) => self
                .0
                 .0
                .fill(rule, transform, anyrender::Paint::Image(image.as_ref()), brush_transform, shape),
            _ => self.0.fill(transform, rule, brush, brush_transform, shape),
        }
    }
    fn stroke(&mut self, transform: Affine, style: &kurbo::Stroke, brush: &peniko::Brush, shape: &kurbo::BezPath) {
        self.0.stroke(transform, style, brush, shape);
    }
    fn push_clip(&mut self, transform: Affine, shape: &kurbo::BezPath) {
        self.0.push_clip(transform, shape);
    }
    fn push_opacity(&mut self, transform: Affine, alpha: f32, shape: &kurbo::BezPath) {
        self.0.push_opacity(transform, alpha, shape);
    }
    fn pop(&mut self) {
        self.0.pop();
    }
    fn glyphs(
        &mut self,
        transform: Affine,
        font: &peniko::FontData,
        size: f32,
        glyphs: &[frame::render::canvas::Glyph],
        brush: &peniko::Brush,
    ) {
        self.0.glyphs(transform, font, size, glyphs, brush);
    }
    fn fill_rounded(&mut self, transform: Affine, brush: &peniko::Brush, brush_transform: Option<Affine>, rect: &kurbo::RoundedRect) {
        match brush {
            peniko::Brush::Image(_) => self.fill(transform, peniko::Fill::NonZero, brush, brush_transform, &rect.to_path(0.1)),
            _ => self.0.fill_rounded(transform, brush, brush_transform, rect),
        }
    }
    fn stroke_rounded(&mut self, transform: Affine, style: &kurbo::Stroke, brush: &peniko::Brush, rect: &kurbo::RoundedRect) {
        self.0.stroke_rounded(transform, style, brush, rect);
    }
    fn push_clip_rounded(&mut self, transform: Affine, rect: &kurbo::RoundedRect) {
        self.0.push_clip_rounded(transform, rect);
    }
}
