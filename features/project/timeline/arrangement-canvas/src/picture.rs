//! An item that shows a picture along its length (#1144): a lighting item's
//! colour strip, later a video's filmstrip. The picture comes in tiles,
//! made off the window thread by whoever owns it ([`Tiles`]); the canvas
//! draws the ones on screen at the zoom drawn, as images, which the GPU path
//! keeps in its picture atlas and the recorded path paints as image
//! brushes. Until a tile is made, the slot's stand-in draws (what the item
//! drew before it had a picture), and the frame is drawn again.

use std::sync::Arc;

use kurbo::{Affine, Rect, Shape as _};
use theme::pages::{Canvas as PageCanvas, SlotAt};

use crate::model::{Detail, Fill};

/// A picture along an item, in tiles of [`Tiles::columns`] columns: tile
/// `n` at `level` is the item from `n · columns · 2^level` seconds, a
/// column every `2^level` seconds, its pixel rows the slot's height,
/// stretched.
pub trait Tiles: Send + Sync {
    /// What it's drawn from, and which of its tiles have been made, as a
    /// number: another once a tile arrives.
    fn key(&self) -> u64;

    /// Columns a tile holds.
    fn columns(&self) -> usize;

    /// Tile `n` at `level`: made (true), or asked for and an older one of
    /// the same place drawn meanwhile (false), or nothing yet. Asked as the
    /// window draws, so quick.
    fn tile(&self, level: i32, n: usize) -> Option<(peniko::ImageData, bool)>;

    /// Frames a second it moves at ([`Tiles::frame`]), or none (0, the
    /// default): it doesn't move.
    fn moving_fps(&self) -> f64 {
        0.0
    }

    /// Frame `frame` of it moving (`frame / moving_fps` seconds into the
    /// item): made (true), or asked for and an older one drawn meanwhile
    /// (false), or nothing yet. Quick, as [`Tiles::tile`].
    fn frame(&self, _frame: u64) -> Option<(peniko::ImageData, bool)> {
        None
    }
}

/// The level a picture is drawn at, `pixels_per_second` on the target: a
/// column two to four pixels wide (one to two doubled the evaluations, and
/// the workers' load, for nothing a person reads in a strip).
#[must_use]
pub fn level_at(pixels_per_second: f64) -> i32 {
    (2.0 / pixels_per_second.max(1e-9)).log2().ceil() as i32
}

/// Fills its slot with a picture's tiles ([`Tiles`]), the stand-in under
/// any not made yet.
pub struct PictureDetail {
    slot: &'static str,
    tiles: Arc<dyn Tiles>,
    length: f64,
    stand_in: Option<Fill>,
}

impl PictureDetail {
    /// `tiles` filling `slot` of an item `length` seconds long, `stand_in`
    /// drawn there while they aren't made.
    #[must_use]
    pub fn new(slot: &'static str, tiles: Arc<dyn Tiles>, length: f64, stand_in: Option<Fill>) -> PictureDetail {
        PictureDetail {
            slot,
            tiles,
            length,
            stand_in,
        }
    }
}

impl Detail for PictureDetail {
    fn slot(&self) -> &str {
        self.slot
    }

    fn key(&self) -> u64 {
        self.tiles.key()
    }

    fn moving_fps(&self) -> f64 {
        self.tiles.moving_fps()
    }

    fn moving(&self, canvas: &mut dyn PageCanvas, at: Affine, rect: Rect, seconds: f64) -> bool {
        let fps = self.tiles.moving_fps();
        if fps <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return true;
        }
        let frame = (seconds.max(0.0) * fps).floor() as u64;
        let Some((image, current)) = self.tiles.frame(frame) else {
            return false;
        };
        let (w, h) = (f64::from(image.width.max(1)), f64::from(image.height.max(1)));
        let brush = Affine::translate((rect.x0, rect.y0)) * Affine::scale_non_uniform(rect.width() / w, rect.height() / h);
        let image = peniko::ImageBrush::new(image).with_quality(peniko::ImageQuality::Medium);
        canvas.fill(
            at,
            peniko::Fill::NonZero,
            &peniko::Brush::Image(image),
            Some(brush),
            &rect.to_path(0.1),
        );
        current
    }

    fn paint(&self, canvas: &mut dyn PageCanvas, slot: &SlotAt<'_>, whole: Rect, pixels_per_second: f64) -> bool {
        let rect = slot.rect;
        if rect.width() <= 0.0 || rect.height() <= 0.0 || self.length <= 0.0 {
            return true;
        }
        // The level by the target's pixels (the slot's units scaled).
        let scale = slot.at.as_coeffs()[0].abs().max(1e-9);
        let level = level_at(pixels_per_second * scale);
        let step = 2f64.powi(level);
        let columns = self.tiles.columns().max(1);
        // A column's width and a tile's, in the slot's units.
        let column = step * pixels_per_second;
        let across = column * columns as f64;
        let end = whole.x0 + self.length * pixels_per_second;
        let last = ((self.length / (step * columns as f64)).ceil() as usize).max(1);
        let from = (((rect.x0 - whole.x0) / across).floor().max(0.0) as usize).min(last);
        let to = (((rect.x1.min(end) - whole.x0) / across).ceil().max(0.0) as usize).min(last);
        let mut made = Vec::with_capacity(to.saturating_sub(from));
        let mut ready = true;
        for n in from..to {
            let tile = self.tiles.tile(level, n);
            ready &= tile.as_ref().is_some_and(|(_, current)| *current);
            made.push((n, tile));
        }
        if made.iter().any(|(_, tile)| tile.is_none())
            && let Some(stand_in) = &self.stand_in
        {
            stand_in(canvas, slot);
        }
        canvas.push_clip(slot.at, &rect.to_path(0.1));
        for (n, tile) in made {
            let Some((image, _)) = tile else { continue };
            let left = whole.x0 + n as f64 * across;
            let drawn = Rect::new(left.max(rect.x0), rect.y0, (left + across).min(end).min(rect.x1), rect.y1);
            if drawn.width() <= 0.0 {
                continue;
            }
            let (w, h) = (f64::from(image.width.max(1)), f64::from(image.height.max(1)));
            let brush = Affine::translate((left, rect.y0)) * Affine::scale_non_uniform(across / w, rect.height() / h);
            let image = peniko::ImageBrush::new(image).with_quality(peniko::ImageQuality::Low);
            canvas.fill(
                slot.at,
                peniko::Fill::NonZero,
                &peniko::Brush::Image(image),
                Some(brush),
                &drawn.to_path(0.1),
            );
        }
        canvas.pop();
        ready
    }
}

/// A scene as a page canvas, as Frame's [`frame::theme::runtime::AnyRender`]
/// draws one, and images drawn as images (Frame's draws an image brush as
/// nothing): what the recorded path records items with. A workaround:
/// once FastTrackStudios/frame#71 is fixed and the pin moved past it, the
/// recorded path uses `AnyRender` again and this goes.
pub(crate) struct Painting<'a, S: anyrender::PaintScene>(pub frame::theme::runtime::AnyRender<'a, S>);

impl<S: anyrender::PaintScene> PageCanvas for Painting<'_, S> {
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kurbo::BezPath;
    use peniko::Brush;

    use super::*;

    /// A picture of two tiles, either made or not yet; what's asked kept.
    struct Two {
        made: bool,
        asked: Mutex<Vec<(i32, usize)>>,
    }

    fn image(id_fill: u8) -> peniko::ImageData {
        peniko::ImageData {
            data: peniko::Blob::new(Arc::new(vec![id_fill; 8 * 2 * 4])),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: peniko::ImageAlphaType::Alpha,
            width: 8,
            height: 2,
        }
    }

    impl Tiles for Two {
        fn key(&self) -> u64 {
            u64::from(self.made)
        }
        fn columns(&self) -> usize {
            8
        }
        fn tile(&self, level: i32, n: usize) -> Option<(peniko::ImageData, bool)> {
            self.asked.lock().unwrap().push((level, n));
            self.made.then(|| (image(n as u8), true))
        }
    }

    /// What was filled: images (where, and their pixels to the target), and
    /// anything else.
    #[derive(Default)]
    struct Fills {
        images: Vec<(Rect, Affine)>,
        other: usize,
    }

    impl PageCanvas for Fills {
        fn fill(&mut self, transform: Affine, _rule: peniko::Fill, brush: &Brush, brush_transform: Option<Affine>, shape: &BezPath) {
            match brush {
                Brush::Image(_) => self.images.push((
                    transform.transform_rect_bbox(shape.bounding_box()),
                    transform * brush_transform.unwrap_or_default(),
                )),
                _ => self.other += 1,
            }
        }
        fn stroke(&mut self, _: Affine, _: &kurbo::Stroke, _: &Brush, _: &BezPath) {}
        fn push_clip(&mut self, _: Affine, _: &BezPath) {}
        fn push_opacity(&mut self, _: Affine, _: f32, _: &BezPath) {}
        fn pop(&mut self) {}
    }

    fn stand_in() -> Fill {
        Arc::new(|canvas: &mut dyn PageCanvas, slot: &SlotAt<'_>| {
            canvas.fill(
                slot.at,
                peniko::Fill::NonZero,
                &Brush::Solid(peniko::Color::WHITE),
                None,
                &slot.rect.to_path(0.1),
            )
        })
    }

    /// 2 s at 8 px a second (16 px) on a target at twice the size: a column
    /// every eighth of a second (one slot pixel, two target pixels), 8
    /// columns a tile, so two tiles, each a second across.
    fn drawn(made: bool, rect: Rect) -> (bool, Fills, Vec<(i32, usize)>) {
        let tiles = Arc::new(Two {
            made,
            asked: Mutex::new(Vec::new()),
        });
        let detail = PictureDetail::new("swatches", tiles.clone(), 2.0, Some(stand_in()));
        let mut fills = Fills::default();
        let slot = SlotAt {
            name: "swatches",
            rect,
            at: Affine::translate((100.0, 10.0)) * Affine::scale(2.0),
            ink: peniko::Color::WHITE,
        };
        let ready = detail.paint(&mut fills, &slot, Rect::new(0.0, rect.y0, 16.0, rect.y1), 8.0);
        let asked = tiles.asked.lock().unwrap().clone();
        (ready, fills, asked)
    }

    #[test]
    fn a_column_is_two_to_four_target_pixels() {
        assert_eq!(level_at(16.0), -3);
        assert_eq!(level_at(12.0), -2, "a quarter second a column: 3 px");
        assert_eq!(level_at(2.0), 0);
    }

    #[test]
    fn each_tile_on_screen_is_its_place_along_the_item() {
        let (ready, fills, asked) = drawn(true, Rect::new(0.0, 2.0, 16.0, 6.0));
        assert!(ready);
        assert_eq!(asked, vec![(-3, 0), (-3, 1)]);
        assert_eq!(fills.other, 0, "no stand-in");
        // Tile 1 from 8 slot px into the item, two target pixels a column,
        // its two pixel rows stretched to the slot's four (eight on the target).
        let (rect, to_target) = fills.images[1];
        assert_eq!(rect, Rect::new(116.0, 14.0, 132.0, 22.0));
        assert_eq!(to_target.as_coeffs(), [2.0, 0.0, 0.0, 4.0, 116.0, 14.0]);
    }

    #[test]
    fn only_the_tiles_where_the_slot_is_drawn_are_asked_for() {
        let (_, fills, asked) = drawn(true, Rect::new(9.0, 2.0, 12.0, 6.0));
        assert_eq!(asked, vec![(-3, 1)]);
        assert_eq!(fills.images[0].0, Rect::new(118.0, 14.0, 124.0, 22.0), "cut to the part drawn");
    }

    #[test]
    fn until_its_tiles_are_made_the_stand_in_draws_and_it_says_so() {
        let (ready, fills, _) = drawn(false, Rect::new(0.0, 2.0, 16.0, 6.0));
        assert!(!ready);
        assert_eq!((fills.images.len(), fills.other), (0, 1));
    }
}
