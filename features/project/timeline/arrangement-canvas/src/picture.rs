//! An item that shows a picture along its length (#1144): a lighting item's
//! colour strip, later a video's filmstrip. The picture comes in tiles,
//! made off the window thread by whoever owns it ([`Tiles`]); the canvas
//! draws the ones on screen at the zoom drawn, as images, which the GPU path
//! keeps in its picture atlas and the recorded path paints as image
//! brushes. Until a tile is made, the slot's stand-in draws (what the item
//! drew before it had a picture), and the frame is drawn again.
//!
//! A lighting item shows more the nearer it is ([`face_at`]): its strip;
//! then its clips named where they start; then a row for each of its
//! layers, each its own strip under its name, so a chase is seen apart from
//! the colour under it.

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

/// An item's picture, as whoever makes it hands it over.
#[derive(Clone)]
pub enum Picture {
    /// Along its whole length, in tiles; and each of its layers alone, top
    /// first (none: it has no layers to show apart).
    Strip(Arc<dyn Tiles>, Vec<Arc<dyn Tiles>>),
    /// Stills, side by side.
    Film(Arc<dyn crate::Film>),
}

/// A clip named where it starts, in seconds of its item.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    pub start: f64,
    pub length: f64,
    pub name: String,
}

/// One of an item's layers: its name, its clips, and what it does alone.
#[derive(Clone)]
pub struct Layer {
    pub name: String,
    pub chips: Vec<Chip>,
    pub tiles: Option<Arc<dyn Tiles>>,
}

/// How much of an item its picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// What it does as a whole.
    Strip,
    /// That, with its clips named where they start.
    Chips,
    /// A row a layer.
    Layers,
}

/// The least a layer's row is tall, and a chip, pixels.
const ROW: f64 = 16.0;
/// From how many pixels a second an item's clips are named, and its layers
/// drawn apart.
const NEARER: f64 = 12.0;
const NEAREST: f64 = 40.0;
/// The least a clip is wide to be named.
const NAMED: f64 = 28.0;

/// What a picture `height` pixels tall shows of an item of `layers` layers
/// at a zoom. Layers want room for a row each and two of them.
#[must_use]
pub fn face_at(height: f64, pixels_per_second: f64, layers: usize) -> Face {
    if layers > 1 && pixels_per_second >= NEAREST && height >= ROW * layers as f64 {
        Face::Layers
    } else if layers > 0 && pixels_per_second >= NEARER && height >= ROW {
        Face::Chips
    } else {
        Face::Strip
    }
}

/// Fills its slot with a picture's tiles ([`Tiles`]), the stand-in under
/// any not made yet.
pub struct PictureDetail {
    slot: &'static str,
    tiles: Arc<dyn Tiles>,
    length: f64,
    stand_in: Option<Fill>,
    layers: Vec<Layer>,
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
            layers: Vec::new(),
        }
    }

    /// With the layers it's made of, shown when it's near ([`face_at`]).
    #[must_use]
    pub fn with_layers(mut self, layers: Vec<Layer>) -> PictureDetail {
        self.layers = layers;
        self
    }

    /// `tiles` over `rect` of the slot, the stand-in first when one of them
    /// has nothing to show: whether all of them are made.
    fn strip(
        &self,
        canvas: &mut dyn PageCanvas,
        (slot, whole, pixels_per_second): (&SlotAt<'_>, Rect, f64),
        (tiles, rect): (&dyn Tiles, Rect),
        stand_in: Option<&Fill>,
    ) -> bool {
        // The level by the target's pixels (the slot's units scaled).
        let scale = slot.at.as_coeffs()[0].abs().max(1e-9);
        let level = level_at(pixels_per_second * scale);
        let step = 2f64.powi(level);
        let columns = tiles.columns().max(1);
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
            let tile = tiles.tile(level, n);
            ready &= tile.as_ref().is_some_and(|(_, current)| *current);
            made.push((n, tile));
        }
        if made.iter().any(|(_, tile)| tile.is_none())
            && let Some(stand_in) = stand_in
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
            image_in(canvas, slot.at, image, Rect::new(left, rect.y0, left + across, rect.y1), drawn);
        }
        canvas.pop();
        ready
    }

    /// `layer`'s clips named where they start, in `rect`, right of `clear`.
    fn chips(
        canvas: &mut dyn PageCanvas,
        slot: &SlotAt<'_>,
        (whole, pixels_per_second): (Rect, f64),
        layer: &Layer,
        (rect, clear): (Rect, f64),
    ) {
        for chip in &layer.chips {
            let (start, end) = (
                whole.x0 + chip.start * pixels_per_second,
                (whole.x0 + (chip.start + chip.length) * pixels_per_second).min(rect.x1),
            );
            let left = start.max(clear);
            if chip.name.is_empty() || start < rect.x0 || end - left < NAMED {
                continue;
            }
            name_in(canvas, slot.at, &chip.name, (left + 2.0, rect.y0 + 2.0), end - 2.0);
        }
    }
}

/// `image` stretched over `over`, the part of it in `drawn`.
pub(crate) fn image_in(canvas: &mut dyn PageCanvas, at: Affine, image: peniko::ImageData, over: Rect, drawn: Rect) {
    let (w, h) = (f64::from(image.width.max(1)), f64::from(image.height.max(1)));
    let brush = Affine::translate((over.x0, over.y0)) * Affine::scale_non_uniform(over.width() / w, over.height() / h);
    let image = peniko::ImageBrush::new(image).with_quality(peniko::ImageQuality::Low);
    canvas.fill(
        at,
        peniko::Fill::NonZero,
        &peniko::Brush::Image(image),
        Some(brush),
        &drawn.to_path(0.1),
    );
}

/// `name` on a dark label from `left`, `top`, cut at `end`: where it ends.
fn name_in(canvas: &mut dyn PageCanvas, at: Affine, name: &str, (left, top): (f64, f64), end: f64) -> f64 {
    const SIZE: f64 = 9.0;
    // As wide as its letters are about.
    let right = (left + 6.0 + name.chars().count() as f64 * SIZE * 0.56).min(end);
    let label = Rect::new(left, top, right, top + 12.0);
    canvas.fill(
        at,
        peniko::Fill::NonZero,
        &peniko::Brush::Solid(peniko::Color::from_rgba8(12, 12, 14, 190)),
        None,
        &label.to_rounded_rect(2.0).to_path(0.1),
    );
    canvas.push_clip(at, &label.to_path(0.1));
    theme::pages::text(
        canvas,
        at,
        (left + 3.0, top + 1.0),
        SIZE,
        peniko::Color::from_rgb8(242, 243, 245),
        name,
    );
    canvas.pop();
    right
}

impl Detail for PictureDetail {
    fn slot(&self) -> &str {
        self.slot
    }

    fn key(&self) -> u64 {
        let layers = self.layers.iter().filter_map(|layer| layer.tiles.as_ref());
        layers.fold(self.tiles.key(), |key, tiles| key.rotate_left(7) ^ tiles.key())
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
        let placed = (slot, whole, pixels_per_second);
        let mut ready = self.strip(canvas, placed, (&*self.tiles, rect), self.stand_in.as_ref());
        match face_at(rect.height(), pixels_per_second, self.layers.len()) {
            Face::Strip => {}
            Face::Chips => {
                // One line for all of them: the top layer's clip where two start together.
                let layer = Layer {
                    name: String::new(),
                    chips: together(&self.layers),
                    tiles: None,
                };
                Self::chips(canvas, slot, (whole, pixels_per_second), &layer, (rect, rect.x0));
            }
            Face::Layers => {
                let tall = rect.height() / self.layers.len() as f64;
                for (n, layer) in self.layers.iter().enumerate() {
                    let top = rect.y0 + n as f64 * tall;
                    let row = Rect::new(rect.x0, top, rect.x1, top + tall);
                    // Over the whole's strip, which shows until its own is made.
                    if let Some(tiles) = &layer.tiles {
                        ready &= self.strip(canvas, placed, (&**tiles, row), None);
                    }
                    if n > 0 {
                        let line = Rect::new(rect.x0, top, rect.x1, top + 1.0);
                        let ink = peniko::Brush::Solid(peniko::Color::from_rgba8(12, 12, 14, 220));
                        canvas.fill(slot.at, peniko::Fill::NonZero, &ink, None, &line.to_path(0.1));
                    }
                    let clear = if layer.name.is_empty() {
                        rect.x0
                    } else {
                        name_in(canvas, slot.at, &layer.name, (rect.x0 + 2.0, top + 2.0), rect.x1 - 2.0) + 2.0
                    };
                    Self::chips(canvas, slot, (whole, pixels_per_second), layer, (row, clear));
                }
            }
        }
        ready
    }
}

/// Every layer's clips on one line, by when they start: of two that would
/// be named in one place, the top layer's.
fn together(layers: &[Layer]) -> Vec<Chip> {
    let mut chips: Vec<&Chip> = layers.iter().flat_map(|layer| &layer.chips).collect();
    // Stable: the top layer's first among those that start together.
    chips.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut line: Vec<Chip> = Vec::with_capacity(chips.len());
    for chip in chips {
        match line.last_mut() {
            Some(before) if chip.start - before.start < 1e-6 => {}
            Some(before) => {
                before.length = before.length.min(chip.start - before.start);
                line.push(chip.clone());
            }
            None => line.push(chip.clone()),
        }
    }
    line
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

    #[test]
    fn a_picture_shows_more_the_nearer_it_is() {
        assert_eq!(face_at(53.0, 4.0, 3), Face::Strip, "far");
        assert_eq!(face_at(53.0, 20.0, 3), Face::Chips);
        assert_eq!(face_at(53.0, 80.0, 3), Face::Layers);
        assert_eq!(face_at(40.0, 80.0, 3), Face::Chips, "no room for three rows");
        assert_eq!(face_at(53.0, 80.0, 1), Face::Chips, "one layer is the whole");
        assert_eq!(face_at(12.0, 80.0, 1), Face::Strip, "a low row");
        assert_eq!(face_at(53.0, 80.0, 0), Face::Strip, "none known");
    }

    fn chip(start: f64, length: f64, name: &str) -> Chip {
        Chip {
            start,
            length,
            name: name.into(),
        }
    }

    /// Near, each layer's own strip lies over the whole's in a row of its
    /// own; a layer not made yet leaves the whole's there, drawn again.
    #[test]
    fn near_each_layer_has_a_row_of_its_own_strip() {
        let two = |made| {
            Arc::new(Two {
                made,
                asked: Mutex::new(Vec::new()),
            })
        };
        let layer = |name: &str, made| Layer {
            name: name.into(),
            chips: vec![chip(1.0, 1.0, "Chase")],
            tiles: Some(two(made)),
        };
        let drawn = |second: bool, zoom: f64| {
            let detail =
                PictureDetail::new("swatches", two(true), 2.0, None).with_layers(vec![layer("Colour", true), layer("Moves", second)]);
            let whole = Rect::new(0.0, 0.0, 2.0 * zoom, 40.0);
            let slot = SlotAt {
                name: "swatches",
                rect: whole,
                at: Affine::IDENTITY,
                ink: peniko::Color::WHITE,
            };
            let mut fills = Fills::default();
            let ready = detail.paint(&mut fills, &slot, whole, zoom);
            let rows = |top: f64, tall: f64| fills.images.iter().filter(|(at, _)| at.y0 == top && at.height() == tall).count();
            (ready, rows(0.0, 40.0) > 0, rows(0.0, 20.0) > 0, rows(20.0, 20.0) > 0, detail.key())
        };
        let near = drawn(true, 100.0);
        assert_eq!((near.0, near.1, near.2, near.3), (true, true, true, true));
        let waiting = drawn(false, 100.0);
        assert_eq!((waiting.0, waiting.1, waiting.2, waiting.3), (false, true, true, false));
        assert_ne!(near.4, waiting.4, "drawn again once it's made");
        let far = drawn(false, 8.0);
        assert_eq!(
            (far.0, far.1, far.2, far.3),
            (true, true, false, false),
            "its layers aren't asked for"
        );
    }

    #[test]
    fn clips_that_start_together_are_named_once_and_each_until_the_next() {
        let layer = |chips| Layer {
            name: String::new(),
            chips,
            tiles: None,
        };
        let line = together(&[
            layer(vec![chip(0.0, 8.0, "Wash"), chip(8.0, 4.0, "Out")]),
            layer(vec![chip(0.0, 2.0, "Chase"), chip(4.0, 2.0, "Hit")]),
        ]);
        assert_eq!(line, [chip(0.0, 4.0, "Wash"), chip(4.0, 2.0, "Hit"), chip(8.0, 4.0, "Out")]);
    }
}
