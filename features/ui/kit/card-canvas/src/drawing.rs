//! The canvas: what is painted on it, as instances.

use frame::render::canvas::Canvas;
use kurbo::{Affine, BezPath, Join, PathEl, Point, Rect, RoundedRect, Shape as _, Stroke};
use peniko::{Brush, Fill};

use crate::instance::{EVERYWHERE, FILLED, Instance, OUTLINED, Run, SHAPE, runs, sides};
use crate::shapes::Shapes;

/// A canvas whose paint becomes instances. What it can't draw as it was
/// asked to makes the whole picture refused ([`crate::Picture::whole`]).
pub struct Drawing<'a> {
    shapes: &'a mut Shapes,
    pub(crate) instances: Vec<Instance>,
    pub(crate) refused: bool,
    /// The layers open now, each in the one before it.
    open: Vec<Layer>,
}

struct Layer {
    clip: Rect,
    fade: f32,
    /// Whether it fades what is in it, or only cuts it.
    fades: bool,
    /// How many instances there were as it began.
    from: usize,
}

impl<'a> Drawing<'a> {
    pub(crate) fn on(shapes: &'a mut Shapes) -> Drawing<'a> {
        Drawing {
            shapes,
            instances: Vec::new(),
            refused: false,
            open: Vec::new(),
        }
    }

    fn clip(&self) -> Rect {
        self.open.last().map_or(EVERYWHERE, |layer| layer.clip)
    }

    fn fade(&self) -> f32 {
        self.open.last().map_or(1.0, |layer| layer.fade)
    }

    /// `instance` filled with `brush` (its space put on the pixels by `at`).
    fn fill_with(&mut self, brush: &Brush, at: Affine, instance: Instance) {
        let (fade, clip) = (self.fade(), self.clip());
        if let Brush::Solid(color) = brush {
            self.instances.push(Run::plain(*color, fade).fill(instance, clip));
            return;
        }
        let Some(runs) = runs(brush, at, fade) else {
            self.refused = true;
            return;
        };
        self.instances.extend(runs.iter().map(|run| run.fill(instance, clip)));
    }

    /// Box `rect` under `transform`, filled, or outlined by `line`.
    fn boxed(&mut self, transform: Affine, (brush, at): (&Brush, Affine), rect: &RoundedRect, line: Option<&Stroke>) {
        let Some(scale) = upright(transform) else {
            self.refused = true;
            return;
        };
        let radii = rect.radii();
        let line = line.map(|line| {
            let sharp = if line.join == Join::Miter { 1.0 } else { 0.0 };
            [(line.width * scale) as f32, sharp, 0.0, 0.0]
        });
        let instance = Instance {
            kind: if line.is_some() { OUTLINED } else { FILLED },
            at: sides(transform.transform_rect_bbox(rect.rect())),
            detail: [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].map(|radius| (radius * scale) as f32),
            line: line.unwrap_or_default(),
            ..Instance::default()
        };
        self.fill_with(brush, at, instance);
    }

    /// `path`, or a `line` along it, under `transform`.
    fn shape(&mut self, transform: Affine, (brush, at): (&Brush, Affine), path: &BezPath, line: Option<&Stroke>) {
        // Nothing more goes into the atlas for a picture nobody places.
        if self.refused {
            return;
        }
        let Some(shape) = self.shapes.shape(path, line, transform) else {
            self.refused = true;
            return;
        };
        if shape.at.is_zero_area() {
            return;
        }
        let instance = Instance {
            kind: SHAPE,
            at: sides(shape.at),
            detail: [shape.texel.0 as f32, shape.texel.1 as f32, 0.0, 0.0],
            ..Instance::default()
        };
        self.fill_with(brush, at, instance);
    }

    /// A layer that ends at `to` (none: at no box), faded by `alpha`.
    fn enter(&mut self, to: Option<Rect>, alpha: Option<f32>) {
        let (clip, to) = (self.clip(), to.map(at_pixels));
        self.refused |= to.is_none_or(|to| share_a_pixel(clip, to));
        self.open.push(Layer {
            clip: to.map_or(clip, |to| clip.intersect(to)),
            fade: self.fade() * alpha.unwrap_or(1.0),
            fades: alpha.is_some(),
            from: self.instances.len(),
        });
    }
}

/// How much `transform` enlarges, when it does nothing else but move.
fn upright(transform: Affine) -> Option<f64> {
    let [a, b, c, d, ..] = transform.as_coeffs();
    (b == 0.0 && c == 0.0 && a > 0.0 && (a - d).abs() < 1e-9).then_some(a)
}

/// The box `path` is, when it is one with square corners.
fn as_box(path: &BezPath) -> Option<Rect> {
    let mut corners = [Point::ZERO; 5];
    let mut count = 0;
    for element in path.elements() {
        match element {
            PathEl::MoveTo(point) if count == 0 => (corners[0], count) = (*point, 1),
            PathEl::LineTo(point) if (1..5).contains(&count) => {
                corners[count] = *point;
                count += 1;
            }
            // Closed: a side after it begins another.
            PathEl::ClosePath if count >= 4 => {}
            _ => return None,
        }
    }
    let [a, b, c, d, again] = corners;
    let closed = count == 4 || (count == 5 && again == a);
    let across = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let down = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    (closed && (across || down)).then(|| Rect::from_points(a, c))
}

impl Canvas for Drawing<'_> {
    fn fill(&mut self, transform: Affine, rule: Fill, brush: &Brush, brush_transform: Option<Affine>, shape: &BezPath) {
        let at = transform * brush_transform.unwrap_or_default();
        if let Some(rect) = as_box(shape)
            && upright(transform).is_some()
        {
            self.boxed(transform, (brush, at), &rect.to_rounded_rect(0.0), None);
            return;
        }
        self.refused |= rule != Fill::NonZero;
        self.shape(transform, (brush, at), shape, None);
    }

    fn stroke(&mut self, transform: Affine, style: &Stroke, brush: &Brush, shape: &BezPath) {
        self.shape(transform, (brush, transform), shape, Some(style));
    }

    fn fill_rounded(&mut self, transform: Affine, brush: &Brush, brush_transform: Option<Affine>, rect: &RoundedRect) {
        let at = transform * brush_transform.unwrap_or_default();
        self.boxed(transform, (brush, at), rect, None);
    }

    fn stroke_rounded(&mut self, transform: Affine, style: &Stroke, brush: &Brush, rect: &RoundedRect) {
        // A square corner cut off is another shape.
        let radii = rect.radii();
        let square = [radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left].contains(&0.0);
        let cut = match style.join {
            Join::Bevel => true,
            Join::Miter => style.miter_limit < std::f64::consts::SQRT_2,
            Join::Round => false,
        };
        if style.dash_pattern.is_empty() && !(square && cut) {
            self.boxed(transform, (brush, transform), rect, Some(style));
        } else {
            self.stroke(transform, style, brush, &rect.to_path(0.05));
        }
    }

    fn push_clip(&mut self, transform: Affine, shape: &BezPath) {
        let to = as_box(shape).filter(|_| upright(transform).is_some());
        self.enter(to.map(|rect| transform.transform_rect_bbox(rect)), None);
    }

    fn push_clip_rounded(&mut self, transform: Affine, rect: &RoundedRect) {
        let square = rect.radii().as_single_radius() == Some(0.0) && upright(transform).is_some();
        self.enter(square.then(|| transform.transform_rect_bbox(rect.rect())), None);
    }

    fn push_opacity(&mut self, transform: Affine, alpha: f32, shape: &BezPath) {
        // Its shape cuts what is in it, as a clip does.
        let to = as_box(shape).filter(|_| upright(transform).is_some());
        self.enter(to.map(|rect| transform.transform_rect_bbox(rect)), Some(alpha));
    }

    fn pop(&mut self) {
        let Some(layer) = self.open.pop() else { return };
        // Faded, or cut within a pixel, one by one they show through each
        // other there; together they don't.
        let clip = layer.clip;
        let within = Rect::new(clip.x0.ceil(), clip.y0.ceil(), clip.x1.floor(), clip.y1.floor());
        if self.refused || !(layer.fades || clip != within) {
            return;
        }
        let within = sides(within);
        let through = |on: [f32; 4]| {
            let [left, top, right, bottom] = on;
            layer.fades || left < within[0] || top < within[1] || right > within[2] || bottom > within[3]
        };
        let inside = &self.instances[layer.from.min(self.instances.len())..];
        self.refused = inside
            .iter()
            .enumerate()
            .any(|(n, one)| inside[..n].iter().any(|under| both(one, under).is_some_and(through)));
    }
}

/// The pixels two of them are both drawn on, whole ones: two sides that meet
/// within a pixel show through each other there.
fn both(a: &Instance, b: &Instance) -> Option<[f32; 4]> {
    let pixels = |of: &Instance| {
        let [left, top, right, bottom] = of.seen();
        // Less than what a side is off by when it's counted in halves.
        let (low, high) = (|at: f32| (at + 1e-3).floor(), |at: f32| (at - 1e-3).ceil());
        [low(left), low(top), high(right), high(bottom)]
    };
    let (a, b) = (pixels(a), pixels(b));
    let both = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (both[0] < both[2] && both[1] < both[3]).then_some(both)
}

/// `r` with the sides that all but lie between two pixels put there.
fn at_pixels(r: Rect) -> Rect {
    let side = |at: f64| if (at - at.round()).abs() < 1e-3 { at.round() } else { at };
    Rect::new(side(r.x0), side(r.y0), side(r.x1), side(r.y1))
}

/// Whether a side of `a` and the same side of `b` end in one pixel, both
/// between its edges.
fn share_a_pixel(a: Rect, b: Rect) -> bool {
    [(a.x0, b.x0), (a.y0, b.y0), (a.x1, b.x1), (a.y1, b.y1)]
        .iter()
        .any(|(a, b)| a.fract() != 0.0 && b.fract() != 0.0 && a.floor() == b.floor())
}
