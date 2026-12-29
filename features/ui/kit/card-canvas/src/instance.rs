//! What the card is given: one [`Instance`] a box or a shape, and the
//! brushes it can fill one with.

use kurbo::{Affine, Point, Rect};

/// Kinds of instance (`card.wgsl`).
pub(crate) const FILLED: u32 = 0;
pub(crate) const OUTLINED: u32 = 1;
pub(crate) const SHAPE: u32 = 2;

/// One box or shape, as the shader reads it: pixels, colours premultiplied.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Instance {
    pub kind: u32,
    /// 1: from `color` to `color2` along `run`.
    pub gradient: u32,
    pub _pad: [u32; 2],
    pub at: [f32; 4],
    /// A box's radii; a shape's top left texel.
    pub detail: [f32; 4],
    pub color: [f32; 4],
    pub clip: [f32; 4],
    pub color2: [f32; 4],
    pub run: [f32; 4],
    /// An outline's width, and whether its sharp corners stay sharp (1).
    pub line: [f32; 4],
}

impl Instance {
    /// It, `right` pixels along, seen through `window`; none when no pixel
    /// of it is.
    pub(crate) fn placed(mut self, right: f32, window: [f32; 4]) -> Option<Instance> {
        for along in [&mut self.at, &mut self.clip, &mut self.run] {
            along[0] += right;
            along[2] += right;
        }
        self.clip = [
            self.clip[0].max(window[0]),
            self.clip[1].max(window[1]),
            self.clip[2].min(window[2]),
            self.clip[3].min(window[3]),
        ];
        let [left, top, right, bottom] = self.seen();
        (left < right && top < bottom).then_some(self)
    }

    /// The part of the pixels it is drawn on, an outline's width with it.
    pub(crate) fn seen(&self) -> [f32; 4] {
        let reach = self.line[0] / 2.0;
        [
            self.clip[0].max(self.at[0] - reach),
            self.clip[1].max(self.at[1] - reach),
            self.clip[2].min(self.at[2] + reach),
            self.clip[3].min(self.at[3] + reach),
        ]
    }
}

/// `r` as the shader reads it.
pub(crate) fn sides(r: Rect) -> [f32; 4] {
    [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]
}

/// A brush as the card fills with it: runs of one gradient each, every run
/// cut to its own part of the shape. One without a cut for a plain colour.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    color: [f32; 4],
    to: Option<([f32; 4], Point, Point)>,
    /// What part of the shape it fills, pixels.
    pub cut: Rect,
}

/// No clip.
pub(crate) const EVERYWHERE: Rect = Rect::new(f64::MIN, f64::MIN, f64::MAX, f64::MAX);

/// `brush`, its space put on the pixels by `at` and faded by `alpha`; none
/// for one the card can't fill with: a picture, a gradient that isn't
/// linear, one of several colours that runs aslant, or one whose colours
/// begin past its start or end two at one place.
pub(crate) fn runs(brush: &peniko::Brush, at: Affine, alpha: f32) -> Option<Vec<Run>> {
    let gradient = match brush {
        peniko::Brush::Solid(color) => return Some(vec![Run::plain(*color, alpha)]),
        peniko::Brush::Gradient(gradient) => gradient,
        peniko::Brush::Image(_) => return None,
    };
    let peniko::GradientKind::Linear(line) = &gradient.kind else {
        return None;
    };
    let stops = &gradient.stops;
    let (from, to) = (at * line.start, at * line.end);
    let upright = (from.x - to.x).abs() < 1e-6;
    let level = (from.y - to.y).abs() < 1e-6;
    let mixed = gradient.interpolation_alpha_space == peniko::InterpolationAlphaSpace::Premultiplied;
    let ends = !matches!(&stops[..], [.., a, b] if a.offset >= b.offset || stops[0].offset > 0.0);
    let straight = stops.len() <= 2 || upright || level;
    if stops.is_empty() || gradient.extend != peniko::Extend::Pad || !(mixed && ends && straight) {
        return None;
    }
    let place = |stop: &peniko::ColorStop| from.lerp(to, f64::from(stop.offset));
    let color = |stop: &peniko::ColorStop| ink(stop.color.to_alpha_color(), alpha);
    let last = stops.len().saturating_sub(2);
    let run = |(n, pair): (usize, &[peniko::ColorStop])| {
        let (a, b) = (place(&pair[0]), place(&pair[1]));
        // The first and the last go on past their ends.
        let mut cut = EVERYWHERE;
        if stops.len() > 2 {
            let (a, b, down) = if upright {
                (a.y, b.y, from.y <= to.y)
            } else {
                (a.x, b.x, from.x <= to.x)
            };
            let (a, b) = if down { (a, b) } else { (b, a) };
            let (first, last) = if down { (n == 0, n == last) } else { (n == last, n == 0) };
            // At whole pixels: two runs that share one would let through
            // what is behind them.
            let (a, b) = (if first { f64::MIN } else { a.round() }, if last { f64::MAX } else { b.round() });
            cut = if upright {
                Rect::new(f64::MIN, a, f64::MAX, b)
            } else {
                Rect::new(a, f64::MIN, b, f64::MAX)
            };
        }
        Run {
            color: color(&pair[0]),
            to: Some((color(&pair[1]), a, b)),
            cut,
        }
    };
    if let [stop] = &stops[..] {
        return Some(vec![Run::plain(stop.color.to_alpha_color(), alpha)]);
    }
    Some(
        stops
            .windows(2)
            .enumerate()
            .map(run)
            .filter(|run| !run.cut.is_zero_area())
            .collect(),
    )
}

fn ink(color: peniko::Color, alpha: f32) -> [f32; 4] {
    color.multiply_alpha(alpha).premultiply().components
}

impl Run {
    /// One colour, all over.
    pub(crate) fn plain(color: peniko::Color, alpha: f32) -> Run {
        Run {
            color: ink(color, alpha),
            to: None,
            cut: EVERYWHERE,
        }
    }

    /// `instance` filled with it, cut to `clip`.
    pub(crate) fn fill(&self, instance: Instance, clip: Rect) -> Instance {
        let (gradient, color2, run) = self.to.map_or((0, [0.0; 4], [0.0; 4]), |(color, a, b)| {
            (1, color, [a.x as f32, a.y as f32, b.x as f32, b.y as f32])
        });
        Instance {
            gradient,
            color: self.color,
            color2,
            run,
            clip: sides(clip.intersect(self.cut)),
            ..instance
        }
    }
}
