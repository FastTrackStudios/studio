//! Shapes that aren't boxes (letters, a pan's arc): each drawn once into an
//! atlas, how much of every pixel it covers, and from there as often as it's
//! asked for.

use std::hash::Hasher as _;

use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape as _, Stroke, Vec2};
use rustc_hash::{FxHashMap, FxHasher};

/// The atlas' side, texels: every graphics card has textures this large.
pub(crate) const SIDE: u32 = 1024;

/// How finely an outline follows its curves, pixels.
const TOLERANCE: f64 = 0.01;

/// A shape in the atlas: its top left texel, and the pixels it's drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub texel: (u32, u32),
    pub at: Rect,
}

pub(crate) struct Shapes {
    pub texels: Vec<u8>,
    /// Rows written since the card last had them.
    pub fresh: Option<(u32, u32)>,
    /// Each shape, by what it was asked for as ([`key`]).
    kept: FxHashMap<u64, Shape>,
    /// The row being filled: its top, its height, how far along it is.
    row: (u32, u32, u32),
    /// A shape found no room.
    pub full: bool,
    /// How often it was emptied: what was placed before is gone.
    pub emptied: u64,
}

impl Default for Shapes {
    fn default() -> Shapes {
        Shapes {
            texels: vec![0; (SIDE * SIDE) as usize],
            fresh: Some((0, SIDE)),
            kept: FxHashMap::default(),
            row: (0, 0, 0),
            full: false,
            emptied: 0,
        }
    }
}

impl Shapes {
    /// `path`, or a `line` along it, put on the pixels by `to`: drawn into
    /// the atlas the first time. None for one there is no room for; an empty
    /// one covers nothing.
    pub(crate) fn shape(&mut self, path: &BezPath, line: Option<&Stroke>, to: Affine) -> Option<Shape> {
        // The same shape whole pixels away is the same texels.
        let [a, b, c, d, x, y] = to.as_coeffs();
        let away = Vec2::new(x.floor(), y.floor());
        let near = Affine::new([a, b, c, d, x - away.x, y - away.y]);
        let key = key(path, line, near);
        let shape = match self.kept.get(&key) {
            Some(shape) => *shape,
            None => {
                let shape = self.draw(&match line {
                    Some(line) => near * kurbo::stroke(path.iter(), line, &kurbo::StrokeOpts::default(), TOLERANCE),
                    None => near * path,
                })?;
                self.kept.insert(key, shape);
                shape
            }
        };
        Some(Shape {
            at: shape.at + away,
            ..shape
        })
    }

    /// Room for a shape of `size`: in this row, or in the next.
    fn place(&mut self, (w, h): (u32, u32)) -> Option<(u32, u32)> {
        let (mut top, mut height, mut along) = self.row;
        if along + w > SIDE {
            (top, height, along) = (top + height, 0, 0);
        }
        if w > SIDE || h > SIDE {
            return None;
        }
        if top + h > SIDE {
            self.full = true;
            return None;
        }
        self.row = (top, height.max(h), along + w);
        Some((along, top))
    }

    /// Between two frames: emptied when it's getting full, so that the next
    /// frame's shapes have room.
    pub(crate) fn make_room(&mut self) {
        if self.full || self.row.0 > SIDE / 4 * 3 {
            self.kept.clear();
            (self.row, self.full) = ((0, 0, 0), false);
            self.emptied += 1;
        }
    }

    /// `path`, in pixels, into the atlas.
    fn draw(&mut self, path: &BezPath) -> Option<Shape> {
        let at = path.bounding_box().expand();
        if path.is_empty() || at.is_zero_area() {
            let nothing = Rect::from_origin_size(at.origin(), (0.0, 0.0));
            return Some(Shape {
                texel: (0, 0),
                at: nothing,
            });
        }
        let (w, h) = (at.width() as u32, at.height() as u32);
        let (left, top) = self.place((w, h))?;
        let path = Affine::translate(-at.origin().to_vec2()) * path;
        for (row, cover) in (top..).zip(coverage(&path, (w as usize, h as usize)).chunks_exact(w as usize)) {
            let from = (row * SIDE + left) as usize;
            self.texels[from..from + cover.len()].copy_from_slice(cover);
        }
        let (from, to) = self.fresh.unwrap_or((top, top + h));
        self.fresh = Some((from.min(top), to.max(top + h)));
        Some(Shape { texel: (left, top), at })
    }
}

/// What tells a shape from every other: its outline as it came, how it's
/// drawn, and where between two pixels, to a 64th of one. It is asked for
/// every letter of every frame, so nothing is measured or copied for it.
fn key(path: &BezPath, line: Option<&Stroke>, near: Affine) -> u64 {
    let mut key = FxHasher::default();
    let [a, b, c, d, x, y] = near.as_coeffs();
    // Outlines are in fractions of a pixel, their low bits all 0: with none
    // set the hash has few keys left, and one letter gets another's.
    let mut add = |along: f64| key.write_u64(along.to_bits() ^ (along.to_bits() >> 32));
    // Along and down as one number: as two the hash mixes them up.
    let between = (x * 64.0).round() * 128.0 + (y * 64.0).round();
    [a, b, c, d, between].into_iter().for_each(&mut add);
    if let Some(line) = line {
        let ends = [line.start_cap as u8, line.end_cap as u8, line.join as u8];
        ends.into_iter().map(f64::from).for_each(&mut add);
        [line.width, line.miter_limit, line.dash_offset].into_iter().for_each(&mut add);
        line.dash_pattern.iter().copied().for_each(&mut add);
    }
    for element in path.elements() {
        // A kind before its points: a curve isn't three lines.
        let (kind, points): (f64, &[Point]) = match element {
            PathEl::MoveTo(p) => (1.0, &[*p]),
            PathEl::LineTo(p) => (2.0, &[*p]),
            PathEl::QuadTo(a, p) => (3.0, &[*a, *p]),
            PathEl::CurveTo(a, b, p) => (4.0, &[*a, *b, *p]),
            PathEl::ClosePath => (5.0, &[]),
        };
        add(kind);
        for p in points {
            add(p.x);
            add(p.y);
        }
    }
    key.finish()
}

/// How much of each of `w` by `h` pixels `path` covers, 0 to 255: the signed
/// area under every side, summed along each row, so any winding is right.
fn coverage(path: &BezPath, (w, h): (usize, usize)) -> Vec<u8> {
    // A side changes its own pixel and the one after it: a column more.
    let stride = w + 2;
    let mut areas = vec![0.0f32; stride * h];
    let mut side = |from: Point, to: Point| {
        let (down, from, to) = if from.y < to.y { (1.0, from, to) } else { (-1.0, to, from) };
        if to.y - from.y < 1e-9 {
            return;
        }
        let slope = (to.x - from.x) / (to.y - from.y);
        let x_at = |y: f64| (from.x + (y - from.y) * slope).clamp(0.0, w as f64);
        for row in from.y.max(0.0) as usize..h.min(to.y.ceil().max(0.0) as usize) {
            let (top, bottom) = (from.y.max(row as f64), to.y.min(row as f64 + 1.0));
            let (a, b) = (x_at(top), x_at(bottom));
            let (left, right) = (a.min(b), a.max(b));
            let tall = (bottom - top) * down;
            // The side's share of this row, pixel by pixel as it crosses it.
            for column in left as usize..=(right as usize).min(w) {
                let (l, r) = (left.max(column as f64), right.min(column as f64 + 1.0));
                let share = if right > left { tall * (r - l) / (right - left) } else { tall };
                let past = share * ((l + r) / 2.0 - column as f64);
                areas[row * stride + column] += (share - past) as f32;
                areas[row * stride + column + 1] += past as f32;
            }
        }
    };
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    kurbo::flatten(path, TOLERANCE, |element| match element {
        PathEl::MoveTo(p) => {
            side(last, start);
            (start, last) = (p, p);
        }
        PathEl::LineTo(p) => {
            side(last, p);
            last = p;
        }
        PathEl::ClosePath => {
            side(last, start);
            last = start;
        }
        _ => {}
    });
    side(last, start);
    let mut cover = Vec::with_capacity(w * h);
    for row in areas.chunks_exact(stride) {
        let mut sum = 0.0f32;
        cover.extend(row[..w].iter().map(|area| {
            sum += area;
            (sum.abs().min(1.0) * 255.0).round() as u8
        }));
    }
    cover
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_holds_how_much_of_it_is_covered() {
        let half = Rect::new(0.5, 0.0, 2.0, 1.5).to_path(0.1);
        assert_eq!(coverage(&half, (3, 2)), [128, 255, 0, 64, 128, 0]);
        let slope = BezPath::from_svg("M0,0 L2,2 L0,2 Z").expect("a triangle");
        assert_eq!(coverage(&slope, (2, 2)), [128, 0, 255, 128]);
        let circle = kurbo::Circle::new((10.0, 10.0), 8.0).to_path(0.01);
        let area: f64 = coverage(&circle, (20, 20)).iter().map(|c| f64::from(*c) / 255.0).sum();
        assert!((area - 201.06).abs() < 0.3, "{area}");
    }

    #[test]
    fn a_hole_stays_open_and_a_side_past_the_edge_is_cut() {
        let ring = BezPath::from_svg("M0,0 H4 V4 H0 Z M1,1 V3 H3 V1 Z").expect("a ring");
        let cover = coverage(&ring, (4, 4));
        assert_eq!((cover[0], cover[5], cover[10], cover[15]), (255, 0, 0, 255));
        let wide = Rect::new(-3.0, -2.0, 9.0, 1.0).to_path(0.1);
        assert_eq!(coverage(&wide, (2, 2)), [255, 255, 0, 0]);
    }

    /// Letters are told from one another, and so is every place between two
    /// pixels: what is drawn for one is never shown for another.
    #[test]
    fn no_two_shapes_or_places_share_a_key() {
        // Outlines as a font has them: points at 64ths of a pixel.
        let mut last = 7u32;
        let mut point = || {
            last = last.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            Point::new(f64::from(last >> 8 & 511) / 64.0, f64::from(last >> 20 & 511) / 64.0)
        };
        let letters: Vec<BezPath> = (0..12)
            .map(|_| {
                let mut letter = BezPath::new();
                letter.move_to(point());
                (0..9).for_each(|_| letter.quad_to(point(), point()));
                letter.close_path();
                letter
            })
            .collect();
        let places = || (0..=64).flat_map(|x| (0..=64).map(move |y| (f64::from(x) / 64.0, f64::from(y) / 64.0)));
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let keys: rustc_hash::FxHashSet<u64> = places()
                .map(|to| Affine::translate(to) * Affine::scale(scale))
                .flat_map(|to| letters.iter().map(move |letter| key(letter, None, to)))
                .collect();
            assert_eq!(keys.len(), places().count() * letters.len(), "at {scale}");
        }
    }

    #[test]
    fn a_shape_is_drawn_once_and_a_full_atlas_is_emptied_between_frames() {
        let mut shapes = Shapes::default();
        let round = kurbo::Circle::new((0.0, 0.0), 4.0).to_path(0.01);
        let letter = |shapes: &mut Shapes, x: f64| shapes.shape(&round, None, Affine::translate((x, 20.25)));
        let first = letter(&mut shapes, 10.5).expect("small");
        shapes.fresh = None;
        let along = letter(&mut shapes, 110.5).expect("small");
        assert_eq!((along.texel, shapes.fresh), (first.texel, None), "the same shape elsewhere");
        assert_eq!(along.at, first.at + kurbo::Vec2::new(100.0, 0.0));
        assert_ne!(
            letter(&mut shapes, 10.75).map(|shape| shape.texel),
            Some(first.texel),
            "a quarter pixel on"
        );
        let ring = |shapes: &mut Shapes, width: f64| shapes.shape(&round, Some(&Stroke::new(width)), Affine::translate((10.5, 20.25)));
        let (thin, thick) = (ring(&mut shapes, 1.0).expect("small"), ring(&mut shapes, 2.0).expect("small"));
        assert!(
            thin.texel != first.texel && thin.texel != thick.texel,
            "a line along it is another shape"
        );
        let nothing = shapes.shape(&BezPath::new(), None, Affine::IDENTITY).expect("nothing");
        assert_eq!(nothing.at.area(), 0.0);
        let tall = |shapes: &mut Shapes, h: f64| shapes.shape(&Rect::new(0.0, 0.0, 600.0, h).to_path(0.1), None, Affine::IDENTITY);
        assert_eq!(tall(&mut shapes, 1100.0), None, "too large");
        shapes.make_room();
        assert_eq!(shapes.emptied, 0, "nearly all of it is free");
        assert!(tall(&mut shapes, 800.0).is_some() && tall(&mut shapes, 100.0).is_some());
        assert_eq!(tall(&mut shapes, 300.0), None, "full, and what is placed stays");
        assert_eq!(letter(&mut shapes, 10.5).map(|shape| shape.texel), Some(first.texel));
        shapes.make_room();
        assert_eq!(shapes.emptied, 1);
        assert!(tall(&mut shapes, 300.0).is_some());
    }
}
