//! The arrangement's items drawn on the GPU, one instance a primitive: each
//! item's page, fitted over its sizes ([`crate::paint`]'s fitted pages),
//! lowered once to rounded rects, triangles, lines of text and waveform
//! slots ([`frame::render::canvas::Lowered`]), and evaluated at each item's
//! size and place every frame it moves. Text comes from an atlas of glyphs
//! made from Frame's own outlines; waveforms from a texture of columns at
//! the canvas's levels ([`crate::wave`]). One pipeline, one draw: instance-rate
//! vertex attributes and textures only, so it runs on WebGL2 as on desktop.
//!
//! Paths are flattened at fixed points along each curve (a point at a
//! fixed `t` is a fixed blend of the control points, so it stays a function
//! of the inputs) and filled as fans of triangles, or stroked as segments;
//! paints are solid or two-stop linear and radial gradients.
//!
//! A page this can't draw (an image, a sweep, more stops, a transform that
//! turns) is left to the painter, which records it as before.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use frame::render::canvas::{LinN, Lowered, TextAlign};
use frame::render::font_book::FontSpec;
use kurbo::{Affine, BezPath, PathEl, Point, Rect};

use crate::wave::Wave;

/// Kinds of instance (`instanced.wgsl`).
const RECT_FILL: u32 = 0;
const RECT_STROKE: u32 = 1;
const TRIANGLE: u32 = 2;
const GLYPH: u32 = 3;
const WAVE: u32 = 4;
const RAMP: u32 = 5;
const LINE: u32 = 6;
const PICTURE: u32 = 7;

/// Paints (`instanced.wgsl`).
const SOLID: u32 = 0;
const LINEAR: u32 = 1;
const RADIAL: u32 = 2;

/// How many segments a quadratic and a cubic are flattened into.
const QUAD_STEPS: usize = 8;
const CUBIC_STEPS: usize = 12;

/// The side of the glyph atlas and of the column texture, texels: the
/// largest WebGL2 promises.
const SIDE: u32 = 2048;

/// A waveform chunk's columns ([`crate::wave`]'s `CHUNK`, and the next
/// chunk's first so neighbours meet).
const CHUNK: usize = 256;

/// How long a frame may spend reading waveform columns, seconds: past it,
/// what's left is read on later frames.
const COLUMNS_BUDGET: f64 = 0.002;

/// One primitive, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Instance {
    kind: u32,
    /// Its paint ([`SOLID`], [`LINEAR`], [`RADIAL`]).
    paint: u32,
    /// A triangle's edges that are the shape's own (smoothed): 1, 2, 4.
    edges: u32,
    _pad: u32,
    a: [f32; 4],
    b: [f32; 4],
    color: [f32; 4],
    c: [f32; 4],
    clip: [f32; 4],
    /// A gradient's other colour, and where it runs: a linear one from
    /// (x0, y0) to (x1, y1); a radial one about (x, y) from radius r0 to r1.
    color2: [f32; 4],
    g: [f32; 4],
}

/// What fills a primitive.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Paint {
    Solid([f32; 4]),
    /// From `c0` at `p0` to `c1` at `p1`, in the call's space.
    Linear {
        p0: Point,
        p1: Point,
        c0: [f32; 4],
        c1: [f32; 4],
    },
    /// From `c0` at radius `r0` about `centre` to `c1` at `r1`.
    Radial {
        centre: Point,
        r0: f64,
        r1: f64,
        c0: [f32; 4],
        c1: [f32; 4],
    },
}

impl Paint {
    /// `brush` as a paint, or none for one these don't draw.
    fn of(brush: &peniko::Brush) -> Option<Paint> {
        let srgb = |c: &peniko::color::DynamicColor| c.to_alpha_color::<peniko::color::Srgb>().components;
        match brush {
            peniko::Brush::Solid(color) => Some(Paint::Solid(color.components)),
            peniko::Brush::Gradient(g) if g.stops.len() == 2 => {
                let (s0, s1) = (&g.stops[0], &g.stops[1]);
                let (o0, o1) = (f64::from(s0.offset), f64::from(s1.offset));
                let (c0, c1) = (srgb(&s0.color), srgb(&s1.color));
                match &g.kind {
                    // The stops' offsets moved into where it runs.
                    peniko::GradientKind::Linear(line) => {
                        let (a, b) = (line.start, line.end);
                        Some(Paint::Linear {
                            p0: a.lerp(b, o0),
                            p1: a.lerp(b, o1),
                            c0,
                            c1,
                        })
                    }
                    peniko::GradientKind::Radial(radial) if radial.start_center == radial.end_center => {
                        let (r0, r1) = (f64::from(radial.start_radius), f64::from(radial.end_radius));
                        Some(Paint::Radial {
                            centre: radial.end_center,
                            r0: r0 + (r1 - r0) * o0,
                            r1: r0 + (r1 - r0) * o1,
                            c0,
                            c1,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Its colour (a gradient's first), its paint kind, its other colour and
    /// where it runs, under `t`, faded by `alpha`.
    fn placed(&self, t: Affine, alpha: f32) -> ([f32; 4], u32, [f32; 4], [f32; 4]) {
        let fade = |mut c: [f32; 4]| {
            c[3] *= alpha;
            c
        };
        match *self {
            Paint::Solid(c) => (fade(c), SOLID, [0.0; 4], [0.0; 4]),
            Paint::Linear { p0, p1, c0, c1 } => {
                let (a, b) = (t * p0, t * p1);
                (fade(c0), LINEAR, fade(c1), [a.x as f32, a.y as f32, b.x as f32, b.y as f32])
            }
            Paint::Radial { centre, r0, r1, c0, c1 } => {
                let (c, s) = (t * centre, t.as_coeffs()[0].abs());
                (
                    fade(c0),
                    RADIAL,
                    fade(c1),
                    [c.x as f32, c.y as f32, (r0 * s) as f32, (r1 * s) as f32],
                )
            }
        }
    }
}

/// An item placed this frame: its fitted page, where (`at`: the page's
/// space to the target's pixels), its inputs, what fills its slots, its
/// name, the zoom, and what it's cut to (target pixels).
pub(crate) struct Placed {
    pub page: Rc<crate::paint::Fitted>,
    pub at: Affine,
    pub inputs: [f64; 4],
    pub wave: Option<Arc<dyn Wave>>,
    /// Its own name where the page was fitted with a stand-in (`from`, `to`).
    pub rename: Option<(&'static str, Arc<str>)>,
    pub font: frame::render::canvas::text::Font,
    /// Pixels a second, in the page's space.
    pub zoom: f64,
    pub clip: Rect,
    /// What fills its slots of its own (a MIDI item's notes), drawn into
    /// instances ([`Instancing`]).
    pub fill: Option<crate::model::Fill>,
    /// Seconds into the item where the piece drawn starts (an item much
    /// longer than the view drawn cut to it).
    pub cut: f64,
    /// What fills its slot by the zoom ([`crate::Detail`]), and the item's
    /// length, seconds.
    pub detail: Option<(Arc<dyn crate::Detail>, f64)>,
}

/// A page's calls as primitives, their numbers still functions of the inputs.
#[derive(Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "compiled once a page and read in order: boxing a variant only adds a hop for every item drawn"
)]
pub(crate) enum Prim {
    /// `brush`: where its paint is placed, from the call's space.
    Rect {
        transform: [LinN; 6],
        rect: [LinN; 8],
        paint: Paint,
        brush: Option<[LinN; 6]>,
        stroke: Option<LinN>,
    },
    /// Closed outlines filled (each a fan of triangles).
    Fill {
        transform: [LinN; 6],
        outlines: Vec<Vec<[LinN; 2]>>,
        paint: Paint,
        brush: Option<[LinN; 6]>,
    },
    /// Lines stroked, a segment an instance.
    Stroke {
        transform: [LinN; 6],
        lines: Vec<Vec<[LinN; 2]>>,
        width: LinN,
        paint: Paint,
    },
    ClipRect {
        transform: [LinN; 6],
        rect: [LinN; 4],
    },
    Opacity(f32),
    Pop,
    Slot(usize),
    Text {
        transform: [LinN; 6],
        left: LinN,
        top: LinN,
        width: LinN,
        line: Line,
    },
}

/// A line of text's look.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    text: String,
    /// Cut to its box: the whole text, the rule, the face (Frame's
    /// `TextCut`); cut again for the width it's drawn at.
    cut: Option<(String, frame::document::proto::TextTruncate)>,
    spec: FontSpec,
    /// The face, as a number (its key among the names laid out).
    face: u64,
    size: f64,
    spacing: f64,
    align: TextAlign,
    color: [f32; 4],
}

/// `page` as primitives, or none where it holds a call they can't draw.
fn compile(page: &frame::render::canvas::Scaled) -> Option<Vec<Prim>> {
    let mut out = Vec::new();
    let mut slots = 0;
    for call in page.lowered() {
        out.push(match call {
            Lowered::FillRect {
                transform,
                brush,
                brush_transform,
                rect,
            } => Prim::Rect {
                transform,
                rect,
                paint: Paint::of(brush)?,
                brush: brush_transform,
                stroke: None,
            },
            Lowered::StrokeRect {
                transform,
                width,
                brush,
                rect,
                ..
            } => Prim::Rect {
                transform,
                rect,
                paint: Paint::of(brush)?,
                brush: None,
                stroke: Some(width),
            },
            Lowered::Fill {
                transform,
                brush,
                brush_transform,
                shape,
                points,
                ..
            } => Prim::Fill {
                transform,
                outlines: flatten(shape, &points, true),
                paint: Paint::of(brush)?,
                brush: brush_transform,
            },
            Lowered::Stroke {
                transform,
                width,
                brush,
                shape,
                points,
                ..
            } => Prim::Stroke {
                transform,
                lines: flatten(shape, &points, false),
                width,
                paint: Paint::of(brush)?,
            },
            Lowered::PushClipRect { transform, rect } => Prim::ClipRect {
                transform,
                rect: [rect[0], rect[1], rect[2], rect[3]],
            },
            Lowered::PushClip { transform, shape, points } => {
                // A rect drawn as a path: its corners.
                let rect = rect_of(shape, &points)?;
                Prim::ClipRect { transform, rect }
            }
            Lowered::PushOpacity { .. } if call.is_slot() => {
                slots += 1;
                Prim::Slot(slots - 1)
            }
            Lowered::PushOpacity { alpha, .. } => Prim::Opacity(alpha),
            Lowered::Pop => Prim::Pop,
            Lowered::Text {
                transform,
                run,
                left,
                top,
                width,
            } => {
                let spec = run.cut.as_ref().map_or_else(
                    || FontSpec {
                        family: run.family.clone(),
                        weight: run.weight,
                        ..FontSpec::default()
                    },
                    |cut| cut.spec.clone(),
                );
                let color = run.color.components;
                let face = {
                    use std::hash::{Hash as _, Hasher as _};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    format!("{spec:?}").hash(&mut h);
                    h.finish()
                };
                let cut = run.cut.as_ref().map(|cut| (cut.whole.clone(), cut.how));
                Prim::Text {
                    transform,
                    left,
                    top,
                    width,
                    line: Line {
                        text: run.text.clone(),
                        cut,
                        spec,
                        face,
                        size: run.size,
                        spacing: run.letter_spacing,
                        align: run.align,
                        color,
                    },
                }
            }
            _ => return None,
        });
    }
    Some(out)
}

/// A blend of points: `Σ w·p`, each coordinate still a function of the inputs.
fn blend(parts: &[(f64, [LinN; 2])]) -> [LinN; 2] {
    let mix = |axis: usize| {
        let mut out = LinN { a: 0.0, k: [0.0; 4] };
        for (w, p) in parts {
            out.a += w * p[axis].a;
            for (k, pk) in out.k.iter_mut().zip(p[axis].k) {
                *k += w * pk;
            }
        }
        out
    };
    [mix(0), mix(1)]
}

/// `shape`'s subpaths as runs of points (its `points`, functions of the
/// inputs), curves flattened at fixed steps; `closed`: each run closed
/// (a fill's outlines), else as drawn (a stroke's lines).
fn flatten(shape: &BezPath, points: &[[LinN; 2]], closed: bool) -> Vec<Vec<[LinN; 2]>> {
    let mut runs: Vec<Vec<[LinN; 2]>> = Vec::new();
    let mut next = points.iter().copied();
    let mut current: Vec<[LinN; 2]> = Vec::new();
    let end = |current: &mut Vec<[LinN; 2]>, runs: &mut Vec<Vec<[LinN; 2]>>| {
        if current.len() >= 2 {
            runs.push(std::mem::take(current));
        } else {
            current.clear();
        }
    };
    for el in shape.elements() {
        match el {
            PathEl::MoveTo(_) => {
                end(&mut current, &mut runs);
                current.extend(next.next());
            }
            PathEl::LineTo(_) => current.extend(next.next()),
            PathEl::QuadTo(..) => {
                let (Some(p0), Some(p1), Some(p2)) = (current.last().copied(), next.next(), next.next()) else {
                    continue;
                };
                for i in 1..=QUAD_STEPS {
                    let t = i as f64 / QUAD_STEPS as f64;
                    let u = 1.0 - t;
                    current.push(blend(&[(u * u, p0), (2.0 * u * t, p1), (t * t, p2)]));
                }
            }
            PathEl::CurveTo(..) => {
                let (Some(p0), Some(p1), Some(p2), Some(p3)) = (current.last().copied(), next.next(), next.next(), next.next()) else {
                    continue;
                };
                for i in 1..=CUBIC_STEPS {
                    let t = i as f64 / CUBIC_STEPS as f64;
                    let u = 1.0 - t;
                    current.push(blend(&[
                        (u * u * u, p0),
                        (3.0 * u * u * t, p1),
                        (3.0 * u * t * t, p2),
                        (t * t * t, p3),
                    ]));
                }
            }
            PathEl::ClosePath => {
                if !closed && let Some(first) = current.first().copied() {
                    current.push(first);
                }
                end(&mut current, &mut runs);
            }
        }
    }
    end(&mut current, &mut runs);
    let _ = closed;
    runs
}

/// The edges (x0, y0, x1, y1) of a path that's an axis-aligned rect.
fn rect_of(shape: &BezPath, points: &[[LinN; 2]]) -> Option<[LinN; 4]> {
    let els = shape.elements();
    let lines = els.iter().filter(|el| matches!(el, PathEl::LineTo(_))).count();
    if !(3..=4).contains(&lines) || points.len() < 4 {
        return None;
    }
    let ps: Vec<Point> = els
        .iter()
        .filter_map(|el| match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
            _ => None,
        })
        .collect();
    // The corners at the size it was recorded at: the first, and the one
    // across from it.
    let far = (1..ps.len()).max_by(|a, b| ps[0].distance(ps[*a]).total_cmp(&ps[0].distance(ps[*b])))?;
    let (p0, p2) = (ps[0], ps[far]);
    if !ps.iter().all(|p| (p.x == p0.x || p.x == p2.x) && (p.y == p0.y || p.y == p2.y)) {
        return None;
    }
    let (x0, x1) = if p0.x <= p2.x {
        (points[0][0], points[far][0])
    } else {
        (points[far][0], points[0][0])
    };
    let (y0, y1) = if p0.y <= p2.y {
        (points[0][1], points[far][1])
    } else {
        (points[far][1], points[0][1])
    };
    Some([x0, y0, x1, y1])
}

fn at(n: &LinN, inputs: &[f64; 4]) -> f64 {
    n.at(inputs)
}

fn affine(t: &[LinN; 6], inputs: &[f64; 4]) -> Affine {
    Affine::new([
        at(&t[0], inputs),
        at(&t[1], inputs),
        at(&t[2], inputs),
        at(&t[3], inputs),
        at(&t[4], inputs),
        at(&t[5], inputs),
    ])
}

fn f4(r: Rect) -> [f32; 4] {
    [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]
}

/// A glyph in the atlas: its texels, and where its top left sits from its
/// pen on the baseline, pixels.
#[derive(Clone, Copy)]
struct Glyph {
    texel: (u32, u32),
    size: (u32, u32),
    offset: (f64, f64),
}

/// Rows of glyphs packed into the atlas.
struct Atlas {
    pixels: Vec<u8>,
    /// The packing: the current shelf's top, its height, and how far along it is.
    shelf: (u32, u32, u32),
    /// Texel rows written since the last upload.
    dirty: Option<(u32, u32)>,
    full: bool,
}

impl Atlas {
    fn new() -> Atlas {
        Atlas {
            pixels: vec![0; (SIDE * SIDE) as usize],
            shelf: (0, 0, 0),
            dirty: None,
            full: false,
        }
    }

    fn place(&mut self, size: (u32, u32)) -> Option<(u32, u32)> {
        let at = shelve(&mut self.shelf, size);
        self.full |= at.is_none();
        at
    }

    fn mark(&mut self, from: u32, to: u32) {
        self.dirty = Some(self.dirty.map_or((from, to), |(a, b)| (a.min(from), b.max(to))));
    }
}

/// A `w` by `h` box's place on `shelf` (the current shelf's top, its
/// height, how far along it is), a texel apart from the next; none when
/// the texture is full.
fn shelve(shelf: &mut (u32, u32, u32), (w, h): (u32, u32)) -> Option<(u32, u32)> {
    let (mut top, mut height, mut along) = *shelf;
    if along + w + 1 > SIDE {
        (top, height, along) = (top + height + 1, 0, 0);
    }
    if top + h + 1 > SIDE || w + 1 > SIDE {
        return None;
    }
    *shelf = (top, height.max(h), along + w + 1);
    Some((along, top))
}

/// Pictures (#1144: a lighting item's colour strip) packed into one RGBA
/// texture, each by its image's id. Full, it's emptied when the frame is
/// next placed again, and what's drawn is placed again as it's drawn.
struct Pictures {
    texels: Vec<u8>,
    shelf: (u32, u32, u32),
    dirty: Option<(u32, u32)>,
    kept: HashMap<u64, (u32, u32)>,
    full: bool,
}

impl Pictures {
    fn new() -> Pictures {
        Pictures {
            texels: vec![0; (SIDE * SIDE * 4) as usize],
            shelf: (0, 0, 0),
            dirty: None,
            kept: HashMap::new(),
            full: false,
        }
    }

    /// `image`'s top left texel: kept, or placed and copied now; none for
    /// an image it can't hold (not RGBA, too big) or while it's full.
    fn texel(&mut self, image: &peniko::ImageData) -> Option<(u32, u32)> {
        let id = image.data.id();
        if let Some(at) = self.kept.get(&id) {
            return Some(*at);
        }
        let (w, h) = (image.width, image.height);
        let bytes = image.data.data();
        if image.format != peniko::ImageFormat::Rgba8 || w == 0 || h == 0 || bytes.len() < (w * h * 4) as usize || self.full {
            return None;
        }
        let Some(at) = shelve(&mut self.shelf, (w, h)) else {
            self.full = true;
            return None;
        };
        for row in 0..h {
            let to = (((at.1 + row) * SIDE + at.0) * 4) as usize;
            let from = (row * w * 4) as usize;
            self.texels[to..to + (w * 4) as usize].copy_from_slice(&bytes[from..from + (w * 4) as usize]);
        }
        self.dirty = Some(self.dirty.map_or((at.1, at.1 + h), |(a, b)| (a.min(at.1), b.max(at.1 + h))));
        self.kept.insert(id, at);
        Some(at)
    }
}

/// Coverage of `path` (pixels, its top left at the origin) over `w` by `h`
/// texels: the signed area each edge sweeps, accumulated along each row
/// (font-rs's way): exact anti-aliasing, any winding.
fn rasterize(path: &BezPath, (w, h): (usize, usize)) -> Vec<u8> {
    let mut acc = vec![0.0f32; w * h + 1];
    let mut line = |p0: Point, p1: Point| {
        if (p0.y - p1.y).abs() < 1e-9 {
            return;
        }
        let (dir, p0, p1) = if p0.y < p1.y { (1.0, p0, p1) } else { (-1.0, p1, p0) };
        let dxdy = (p1.x - p0.x) / (p1.y - p0.y);
        let mut x = p0.x;
        let y0 = p0.y.max(0.0) as usize;
        if p0.y < 0.0 {
            x -= p0.y * dxdy;
        }
        for y in y0..h.min(p1.y.ceil() as usize) {
            let linestart = y * w;
            let dy = ((y + 1) as f64).min(p1.y) - (y as f64).max(p0.y);
            let xnext = x + dxdy * dy;
            let d = (dy * dir) as f32;
            let (x0, x1) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let x0floor = x0.floor();
            let x0i = x0floor as i64;
            let x1ceil = x1.ceil();
            let x1i = x1ceil as i64;
            let put = |acc: &mut Vec<f32>, i: i64, v: f32| {
                if i >= 0 && (i as usize) < w {
                    acc[linestart + i as usize] += v;
                } else if i >= w as i64 {
                    // Past the right edge: carried into the row's end.
                } else {
                    acc[linestart] += v;
                }
            };
            if x1i <= x0i + 1 {
                let xmf = (0.5 * (x + xnext) - x0floor) as f32;
                put(&mut acc, x0i, d - d * xmf);
                put(&mut acc, x0i + 1, d * xmf);
            } else {
                let s = (1.0 / (x1 - x0)) as f32;
                let x0f = (x0 - x0floor) as f32;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = (x1 - x1ceil + 1.0) as f32;
                let am = 0.5 * s * x1f * x1f;
                put(&mut acc, x0i, d * a0);
                if x1i == x0i + 2 {
                    put(&mut acc, x0i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0f);
                    put(&mut acc, x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        put(&mut acc, xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    put(&mut acc, x1i - 1, d * (1.0 - a2 - am));
                }
                put(&mut acc, x1i, d * am);
            }
            x = xnext;
        }
    };
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    kurbo::flatten(path, 0.1, |el| match el {
        PathEl::MoveTo(p) => {
            if last != start {
                line(last, start);
            }
            (start, last) = (p, p);
        }
        PathEl::LineTo(p) => {
            line(last, p);
            last = p;
        }
        PathEl::ClosePath => {
            line(last, start);
            last = start;
        }
        _ => {}
    });
    if last != start {
        line(last, start);
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let mut sum = 0.0f32;
        for x in 0..w {
            sum += acc[y * w + x];
            out[y * w + x] = (sum.abs().min(1.0) * 255.0).round() as u8;
        }
    }
    out
}

/// A canvas that draws into instances (a slot's own fill: a MIDI item's
/// notes): rects as rounded rects, other shapes as fans or segments, clips
/// as rects, layers' opacity carried down.
pub(crate) struct Instancing<'a> {
    to: &'a mut Instanced,
    clips: Vec<Rect>,
    alphas: Vec<f32>,
    opened: Vec<bool>,
}

impl<'a> Instancing<'a> {
    fn new(to: &'a mut Instanced, clip: Rect, alpha: f32) -> Instancing<'a> {
        Instancing {
            to,
            clips: vec![clip],
            alphas: vec![alpha],
            opened: Vec::new(),
        }
    }

    fn now(&self) -> (Rect, f32) {
        (
            *self.clips.last().expect("the slot's own"),
            *self.alphas.last().expect("the slot's own"),
        )
    }

    fn rect(&mut self, t: Affine, paint: Paint, rect: &kurbo::RoundedRect, stroke: Option<f64>) {
        let (clip, alpha) = self.now();
        let s = t.as_coeffs()[0].abs();
        let r = rect.radii();
        let (color, paint, color2, g) = paint.placed(t, alpha);
        let (kind, c) = match stroke {
            Some(width) => (RECT_STROKE, [(width * s) as f32, 0.0, 0.0, 0.0]),
            None => (RECT_FILL, [0.0; 4]),
        };
        let radii = [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| (r * s) as f32);
        self.to.push(Instance {
            kind,
            paint,
            a: f4(t.transform_rect_bbox(rect.rect())),
            b: radii,
            color,
            c,
            clip: f4(clip),
            color2,
            g,
            ..Instance::default()
        });
    }
}

/// `shape`'s subpaths, flattened, in `t`'s space.
impl Instancing<'_> {
    /// `rect` (under `transform`) filled with `brush`'s image, placed by
    /// `brush_transform` (its pixels to `rect`'s units), each texel its
    /// nearest: one instance, the image from the picture atlas. Turned or
    /// sheared, nothing (no item draws one so).
    fn picture(&mut self, transform: Affine, brush: &peniko::ImageBrush, brush_transform: Option<Affine>, rect: Rect) {
        let to_target = transform * brush_transform.unwrap_or(Affine::IDENTITY);
        let [sx, ky, kx, sy, ox, oy] = to_target.as_coeffs();
        let [_, ty, tx, ..] = transform.as_coeffs();
        if ky != 0.0 || kx != 0.0 || ty != 0.0 || tx != 0.0 || sx == 0.0 || sy == 0.0 {
            return;
        }
        let (clip, alpha) = self.now();
        let Some(texel) = self.to.pictures.texel(&brush.image) else {
            // Placed again next frame, once the atlas is emptied.
            self.to.pending += 1;
            return;
        };
        let drawn = transform.transform_rect_bbox(rect);
        let (w, h) = (brush.image.width as f32, brush.image.height as f32);
        self.to.push(Instance {
            kind: PICTURE,
            a: f4(drawn),
            b: [ox as f32, oy as f32, (1.0 / sx) as f32, (1.0 / sy) as f32],
            c: [texel.0 as f32, texel.1 as f32, w, h],
            color: [1.0, 1.0, 1.0, alpha * brush.sampler.alpha],
            clip: f4(clip),
            ..Instance::default()
        });
    }
}

fn outlines(shape: &BezPath, t: Affine) -> Vec<Vec<Point>> {
    let mut runs: Vec<Vec<Point>> = Vec::new();
    kurbo::flatten(shape.iter(), 0.25, |el| match el {
        PathEl::MoveTo(p) => runs.push(vec![t * p]),
        PathEl::LineTo(p) => {
            if let Some(run) = runs.last_mut() {
                run.push(t * p);
            }
        }
        PathEl::ClosePath => {
            if let Some(first) = runs.last().and_then(|run| run.first().copied())
                && let Some(run) = runs.last_mut()
            {
                run.push(first);
            }
        }
        _ => {}
    });
    runs
}

/// A path that's an axis-aligned rect: the rect.
fn as_rect(shape: &BezPath) -> Option<Rect> {
    let points: Vec<Point> = shape
        .elements()
        .iter()
        .filter_map(|el| match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(*p),
            PathEl::ClosePath => None,
            _ => Some(Point::new(f64::NAN, f64::NAN)),
        })
        .collect();
    if !(4..=5).contains(&points.len()) || points.iter().any(|p| p.x.is_nan()) {
        return None;
    }
    let bounds = points.iter().fold(Rect::from_points(points[0], points[0]), |r, p| r.union_pt(*p));
    points
        .iter()
        .all(|p| (p.x == bounds.x0 || p.x == bounds.x1) && (p.y == bounds.y0 || p.y == bounds.y1))
        .then_some(bounds)
}

impl Instancing<'_> {
    /// `shape` under `transform` filled in `color` from the glyph atlas,
    /// placed at a quarter pixel; false when it's too big for the atlas.
    fn shape(&mut self, transform: Affine, shape: &BezPath, color: [f32; 4], (clip, alpha): (Rect, f32)) -> bool {
        let placed = transform * shape.clone();
        let bounds = kurbo::Shape::bounding_box(&placed);
        if bounds.width() > 1024.0 || bounds.height() > 512.0 || bounds.is_zero_area() {
            return false;
        }
        if bounds.x0 > clip.x1 || bounds.x1 < clip.x0 || bounds.y0 > clip.y1 || bounds.y1 < clip.y0 {
            return true;
        }
        let (fx, fy) = (bounds.x0.floor(), bounds.y0.floor());
        // At a quarter pixel: the same notehead a quarter apart is one glyph.
        let (qx, qy) = (((bounds.x0 - fx) * 4.0).round() / 4.0, ((bounds.y0 - fy) * 4.0).round() / 4.0);
        let moved = Affine::translate((qx - (bounds.x0 - fx) - fx, qy - (bounds.y0 - fy) - fy)) * placed;
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            0x5ca1e_u32.hash(&mut h);
            for el in moved.elements() {
                for p in [el.end_point()].into_iter().flatten() {
                    ((p.x * 16.0).round() as i64, (p.y * 16.0).round() as i64).hash(&mut h);
                }
                std::mem::discriminant(el).hash(&mut h);
            }
            h.finish()
        };
        let Some(glyph) = self.to.glyph(key, &moved) else { return true };
        let at = Rect::new(
            fx + glyph.offset.0,
            fy + glyph.offset.1,
            fx + glyph.offset.0 + f64::from(glyph.size.0),
            fy + glyph.offset.1 + f64::from(glyph.size.1),
        );
        let color = [color[0], color[1], color[2], color[3] * alpha];
        self.to.push(Instance {
            kind: GLYPH,
            a: f4(at),
            b: [glyph.texel.0 as f32, glyph.texel.1 as f32, 0.0, 0.0],
            color,
            clip: f4(clip),
            ..Instance::default()
        });
        true
    }
}

/// Whether `shape` is one convex outline (a fan of triangles fills it right).
fn is_convex(shape: &BezPath) -> bool {
    let runs = outlines(shape, Affine::IDENTITY);
    if runs.len() != 1 {
        return false;
    }
    let ps = &runs[0];
    let n = ps.len();
    if n < 4 {
        return true;
    }
    let mut sign = 0.0f64;
    for i in 0..n {
        let (a, b, c) = (ps[i], ps[(i + 1) % n], ps[(i + 2) % n]);
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        if cross.abs() < 1e-9 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

impl frame::render::canvas::Canvas for Instancing<'_> {
    fn fill(&mut self, transform: Affine, _rule: peniko::Fill, brush: &peniko::Brush, brush_transform: Option<Affine>, shape: &BezPath) {
        if let peniko::Brush::Image(image) = brush {
            if let Some(rect) = as_rect(shape) {
                self.picture(transform, image, brush_transform, rect);
            }
            return;
        }
        let Some(paint) = Paint::of(brush) else { return };
        if let Some(rect) = as_rect(shape)
            && transform.as_coeffs()[1] == 0.0
            && transform.as_coeffs()[2] == 0.0
            && brush_transform.is_none()
        {
            self.rect(transform, paint, &kurbo::RoundedRect::from_rect(rect, 0.0), None);
            return;
        }
        let (clip, alpha) = self.now();
        // A shape that isn't convex (a glyph's outline, a slur) is
        // rasterised once into the glyph atlas, any winding, and drawn as a
        // glyph: a fan of triangles fills only a convex one right.
        if let Paint::Solid(c) = paint
            && !is_convex(shape)
            && self.shape(transform, shape, c, (clip, alpha))
        {
            return;
        }
        let (color, paint, color2, g) = paint.placed(brush_transform.map_or(transform, |b| transform * b), alpha);
        for ps in outlines(shape, transform) {
            let n = ps.len();
            for i in 1..n.saturating_sub(1) {
                let (p0, p1, p2) = (ps[0], ps[i], ps[i + 1]);
                let edges = (if i == 1 { 1 } else { 0 }) | 2 | (if i + 2 == n { 4 } else { 0 });
                self.to.push(Instance {
                    kind: TRIANGLE,
                    paint,
                    edges,
                    a: [p0.x as f32, p0.y as f32, p1.x as f32, p1.y as f32],
                    b: [p2.x as f32, p2.y as f32, 0.0, 0.0],
                    color,
                    clip: f4(clip),
                    color2,
                    g,
                    ..Instance::default()
                });
            }
        }
    }

    fn stroke(&mut self, transform: Affine, style: &kurbo::Stroke, brush: &peniko::Brush, shape: &BezPath) {
        let Some(paint) = Paint::of(brush) else { return };
        let (clip, alpha) = self.now();
        let (color, paint, color2, g) = paint.placed(transform, alpha);
        let w = (style.width * transform.as_coeffs()[0].abs()) as f32;
        for ps in outlines(shape, transform) {
            for pair in ps.windows(2) {
                self.to.push(Instance {
                    kind: LINE,
                    paint,
                    a: [pair[0].x as f32, pair[0].y as f32, pair[1].x as f32, pair[1].y as f32],
                    color,
                    c: [w, 0.0, 0.0, 0.0],
                    clip: f4(clip),
                    color2,
                    g,
                    ..Instance::default()
                });
            }
        }
    }

    fn fill_rounded(&mut self, transform: Affine, brush: &peniko::Brush, brush_transform: Option<Affine>, rect: &kurbo::RoundedRect) {
        if let peniko::Brush::Image(image) = brush {
            self.picture(transform, image, brush_transform, rect.rect());
            return;
        }
        let Some(paint) = Paint::of(brush) else { return };
        self.rect(brush_transform.map_or(transform, |b| transform * b), paint, rect, None);
    }

    fn stroke_rounded(&mut self, transform: Affine, style: &kurbo::Stroke, brush: &peniko::Brush, rect: &kurbo::RoundedRect) {
        let Some(paint) = Paint::of(brush) else { return };
        self.rect(transform, paint, rect, Some(style.width));
    }

    fn push_clip(&mut self, transform: Affine, shape: &BezPath) {
        let (clip, _) = self.now();
        let cut = as_rect(shape).map_or(clip, |rect| clip.intersect(transform.transform_rect_bbox(rect)));
        self.clips.push(cut);
        self.opened.push(true);
    }

    fn push_clip_rounded(&mut self, transform: Affine, rect: &kurbo::RoundedRect) {
        let (clip, _) = self.now();
        self.clips.push(clip.intersect(transform.transform_rect_bbox(rect.rect())));
        self.opened.push(true);
    }

    fn push_opacity(&mut self, _transform: Affine, alpha: f32, _shape: &BezPath) {
        let (_, now) = self.now();
        self.alphas.push(now * alpha.max(0.0));
        self.opened.push(false);
    }

    fn pop(&mut self) {
        match self.opened.pop() {
            Some(true) => {
                self.clips.pop();
            }
            Some(false) => {
                self.alphas.pop();
            }
            None => {}
        }
    }
}

/// A name laid out glyph by glyph: each glyph's key, pen and outline, and
/// the line's width.
type Laid = Arc<(Vec<(u64, f64, Arc<BezPath>)>, f64)>;

/// Waveform columns kept in the column texture.
struct Columns {
    texels: Vec<u8>,
    /// The next texel free.
    next: u32,
    dirty: Option<(u32, u32)>,
    /// Each chunk's first texel and column count, by what it's drawn from,
    /// its level and its place; none while its peaks aren't here.
    kept: HashMap<(u64, i32, usize), Option<(u32, u32)>>,
}

impl Columns {
    fn new() -> Columns {
        Columns {
            texels: vec![0; (SIDE * SIDE) as usize],
            next: 0,
            dirty: None,
            kept: HashMap::new(),
        }
    }

    /// Chunk `n` of `wave` at `level`: kept, or read now and kept.
    fn chunk(&mut self, wave: &dyn Wave, level: i32, n: usize) -> Option<(u32, u32)> {
        let key = (wave.key(), level, n);
        if let Some(kept) = self.kept.get(&key) {
            return *kept;
        }
        let step = 2f64.powi(level);
        let from = n as f64 * CHUNK as f64 * step;
        let count = (((wave.length() - from) / step).ceil().max(0.0) as usize).min(CHUNK + 1);
        let mut columns = vec![0.0f32; count.max(1)];
        let got = count > 0 && wave.columns(from, step, &mut columns);
        if !got {
            self.kept.insert(key, None);
            return None;
        }
        if self.next as usize + count + 1 > self.texels.len() {
            // Full: every chunk read again as it's next drawn.
            self.kept.clear();
            self.next = 0;
            self.dirty = None;
        }
        let base = self.next;
        for (i, amp) in columns.iter().enumerate() {
            self.texels[base as usize + i] = (amp.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        // The last column again: a chunk's end meets no neighbour.
        self.texels[base as usize + count] = self.texels[base as usize + count - 1];
        self.next += count as u32 + 1;
        let (from_row, to_row) = (base / SIDE, (self.next - 1) / SIDE + 1);
        self.dirty = Some(self.dirty.map_or((from_row, to_row), |(a, b)| (a.min(from_row), b.max(to_row))));
        let kept = Some((base, count as u32));
        self.kept.insert(key, kept);
        kept
    }
}

/// What the GPU holds.
struct Gpu {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    glyphs: wgpu::Texture,
    columns: wgpu::Texture,
    pictures: wgpu::Texture,
    instances: wgpu::Buffer,
    capacity: u64,
    overlay: wgpu::Buffer,
    overlay_capacity: u64,
    panel: wgpu::Buffer,
    panel_capacity: u64,
}

/// Completed rows of a stationary view, in the order sent to the GPU.
/// Offsets belong to a single instance list, even when another row grows.
#[derive(Default)]
pub(crate) struct Rows {
    instances: Vec<Instance>,
    ranges: HashMap<usize, (u64, std::ops::Range<usize>)>,
}

/// The items drawn instanced: the primitives of this frame, and what's kept
/// between frames (pages compiled, glyphs, waveform columns, the GPU's
/// pipeline and textures).
pub struct Instanced {
    rows: HashMap<usize, (u64, std::ops::Range<usize>)>,
    instances: Vec<Instance>,
    /// What's drawn over the items, every frame (the play cursor): its own
    /// buffer, so items that didn't change aren't sent again.
    overlay: Vec<Instance>,
    /// The track panel's heads: their own list, placed again only when the
    /// view moves down or the rows' zoom changes (not on a pan).
    panel: Vec<Instance>,
    panel_changed: bool,
    /// Whether what's placed now goes to the panel's list.
    to_panel: bool,
    /// What's placed goes over everything this frame (a playing note's light).
    to_overlay: bool,
    /// Whether the instances changed since they were last uploaded.
    changed: bool,
    /// Names laid out, by their text, face, size and spacing (as numbers).
    names: HashMap<(u64, u64, u64, u64), Laid>,
    glyphs: HashMap<(u64, u64), Option<Glyph>>,
    atlas: Atlas,
    columns: Columns,
    pictures: Pictures,
    /// Waveform chunks left for a later frame (out of time to read them).
    pub(crate) pending: usize,
    /// Seconds this frame has spent reading waveform columns.
    reading: f64,
    gpu: Option<Gpu>,
}

impl Default for Instanced {
    fn default() -> Self {
        Instanced::new()
    }
}

impl Instanced {
    #[must_use]
    pub fn new() -> Instanced {
        Instanced {
            rows: HashMap::new(),
            instances: Vec::new(),
            overlay: Vec::new(),
            panel: Vec::new(),
            panel_changed: true,
            to_panel: false,
            to_overlay: false,
            changed: true,
            names: HashMap::new(),
            glyphs: HashMap::new(),
            atlas: Atlas::new(),
            columns: Columns::new(),
            pictures: Pictures::new(),
            pending: 0,
            reading: 0.0,
            gpu: None,
        }
    }

    /// A page's primitives, compiled the first time it's asked for (kept
    /// with the page); none when it holds a call they can't draw.
    fn prims(&mut self, page: &Rc<crate::paint::Fitted>) -> Option<Rc<Vec<Prim>>> {
        page.prims.get_or_init(|| compile(&page.page).map(Rc::new)).clone()
    }

    /// Whether `page` can be drawn instanced.
    pub(crate) fn draws(&mut self, page: &Rc<crate::paint::Fitted>) -> bool {
        self.prims(page).is_some()
    }

    /// Before beginning a new list, retain the old rows only when the
    /// picture atlas they refer to will also survive the frame boundary.
    pub(crate) fn take_rows(&mut self) -> Rows {
        if self.rows.is_empty() || self.pictures.full || self.pending != 0 {
            return Rows::default();
        }
        let next = Vec::with_capacity(self.instances.len());
        Rows {
            instances: std::mem::replace(&mut self.instances, next),
            ranges: std::mem::take(&mut self.rows),
        }
    }

    pub(crate) fn reuse_row(&mut self, previous: &Rows, index: usize, key: u64) -> bool {
        let Some((was, range)) = previous.ranges.get(&index) else {
            return false;
        };
        if *was != key {
            return false;
        }
        let start = self.instances.len();
        self.instances.extend_from_slice(&previous.instances[range.clone()]);
        self.remember_row(index, key, start);
        true
    }

    pub(crate) fn remember_row(&mut self, index: usize, key: u64, start: usize) {
        self.rows.insert(index, (key, start..self.instances.len()));
    }

    /// A new frame's items begin (`again`: placed again; else last frame's
    /// stand, unchanged). What's over them always begins again.
    pub(crate) fn begin(&mut self, again: bool) {
        if again {
            self.instances.clear();
            self.rows.clear();
            self.changed = true;
            self.pending = 0;
            if self.pictures.full {
                // Full: emptied, and what's on screen placed again as it's drawn.
                self.pictures = Pictures::new();
                self.pictures.dirty = Some((0, SIDE));
            }
        }
        self.overlay.clear();
        self.reading = 0.0;
    }

    /// One primitive, to the list being placed.
    fn push(&mut self, instance: Instance) {
        if self.to_overlay {
            self.overlay.push(instance);
        } else if self.to_panel {
            self.panel.push(instance);
        } else {
            self.instances.push(instance);
        }
    }

    /// The panel's heads begin (`again`: placed again; else as they
    /// stand); what's placed until [`Instanced::end_panel`] goes to them.
    pub(crate) fn begin_panel(&mut self, again: bool) {
        if again {
            self.panel.clear();
            self.panel_changed = true;
        }
        self.to_panel = true;
    }

    /// Placing goes back to the items.
    pub(crate) fn end_panel(&mut self) {
        self.to_panel = false;
    }

    /// A rect (target pixels), to the list being placed: a hit's line.
    pub(crate) fn fill_rect(&mut self, rect: Rect, color: [f32; 4], clip: Rect) {
        self.push(Instance {
            kind: RECT_FILL,
            a: f4(rect),
            color,
            clip: f4(clip),
            ..Instance::default()
        });
    }

    /// A triangle (target pixels): a hit's flag.
    pub(crate) fn triangle(&mut self, p: [Point; 3], color: [f32; 4], clip: Rect) {
        self.push(Instance {
            kind: TRIANGLE,
            edges: 7,
            a: [p[0].x as f32, p[0].y as f32, p[1].x as f32, p[1].y as f32],
            b: [p[2].x as f32, p[2].y as f32, 0.0, 0.0],
            color,
            clip: f4(clip),
            ..Instance::default()
        });
    }

    /// A segment `width` wide (target pixels): a flag's outline.
    pub(crate) fn segment(&mut self, (p0, p1): (Point, Point), width: f64, color: [f32; 4], clip: Rect) {
        self.push(Instance {
            kind: LINE,
            a: [p0.x as f32, p0.y as f32, p1.x as f32, p1.y as f32],
            c: [width as f32, 0.0, 0.0, 0.0],
            color,
            clip: f4(clip),
            ..Instance::default()
        });
    }

    /// Page `page` at `size` with `values` placed at `at` (target pixels)
    /// over everything this frame: a playing note's light.
    pub(crate) fn page_over(
        &mut self,
        pages: &theme::pages::Pages,
        (page, size, values): (&str, (f64, f64), &theme::pages::Values),
        at: Affine,
        ink: peniko::Color,
        clip: Rect,
    ) {
        self.to_overlay = true;
        pages.paint(page, size, values, &mut Instancing::new(self, clip, 1.0), at, ink, &mut |_, _| {});
        self.to_overlay = false;
    }

    /// `detail` moving `seconds` into its item, in `rect` (under `at`), over
    /// everything this frame ([`crate::Detail::moving`]).
    pub(crate) fn moving(&mut self, detail: &Arc<dyn crate::Detail>, at: Affine, rect: Rect, seconds: f64, clip: Rect) {
        self.to_overlay = true;
        let _ = detail.moving(&mut Instancing::new(self, clip, 1.0), at, rect, seconds);
        self.to_overlay = false;
    }

    pub(crate) fn item_overlay(&mut self, draw: &crate::model::ItemOverlay, at: Affine, rect: Rect, camera: &crate::Camera, clip: Rect) {
        draw(&mut Instancing::new(self, clip, 1.0), at, rect, camera);
    }

    pub(crate) fn lane_label(&mut self, device: Affine, clip: Rect, y: f64, ink: peniko::Color, label: &str) {
        theme::pages::text(&mut Instancing::new(self, clip, 1.), device, (5., y + 1.), 10., ink, label);
    }

    /// `detail`'s start kept at `left` (under `at`) over the items placed
    /// so far ([`crate::Detail::start`]).
    pub(crate) fn detail_start(&mut self, detail: &Arc<dyn crate::Detail>, (at, left): (Affine, f64), whole: Rect, zoom: f64, clip: Rect) {
        detail.start(&mut Instancing::new(self, clip, 1.0), (at, left), whole, zoom);
    }

    /// The play cursor over the items ([`crate::cursor::paint_play`]'s, a
    /// primitive each): its trail and glow fading left from `x`, then its
    /// line; target pixels, `scale` of them a logical one.
    pub(crate) fn play(&mut self, look: crate::cursor::Look, trail: f64, (x, top, bottom): (f64, f64, f64), (scale, clip): (f64, Rect)) {
        let color = look.line.components;
        let mut ramp = |length: f64, peak: f32| {
            let to = x - length * scale;
            if length > 0.0 && peak > 0.0 {
                self.overlay.push(Instance {
                    kind: RAMP,
                    a: f4(Rect::new(to, top, x, bottom)),
                    color,
                    c: [x as f32, to as f32, peak, 0.0],
                    clip: f4(clip),
                    ..Instance::default()
                });
            }
        };
        ramp(trail, look.trail_strength);
        ramp(look.glow, look.glow_strength);
        let half = look.width * scale / 2.0;
        self.overlay.push(Instance {
            kind: RECT_FILL,
            a: f4(Rect::new(x - half, top, x + half, bottom)),
            color,
            clip: f4(clip),
            ..Instance::default()
        });
    }

    /// `placed`'s primitives, in its page's order.
    pub(crate) fn place(&mut self, placed: &Placed) {
        let Some(prims) = self.prims(&placed.page) else { return };
        let inputs = &placed.inputs;
        // What's open: clips and opacities, in order.
        let mut clips: Vec<Rect> = vec![placed.clip];
        let mut alphas: Vec<f32> = vec![1.0];
        let mut opened: Vec<bool> = Vec::new();
        let scale = placed.at.as_coeffs()[0].abs().max(1e-9);
        for prim in prims.iter() {
            let clip = *clips.last().expect("the item's own");
            let alpha = *alphas.last().expect("the item's own");
            match prim {
                Prim::Rect {
                    transform,
                    rect,
                    paint,
                    brush,
                    stroke,
                } => {
                    let t = placed.at * affine(transform, inputs);
                    let bt = brush.as_ref().map_or(t, |b| t * affine(b, inputs));
                    let r = t.transform_rect_bbox(Rect::new(
                        at(&rect[0], inputs),
                        at(&rect[1], inputs),
                        at(&rect[2], inputs),
                        at(&rect[3], inputs),
                    ));
                    let s = t.as_coeffs()[0].abs();
                    let radii = [
                        at(&rect[4], inputs),
                        at(&rect[5], inputs),
                        at(&rect[6], inputs),
                        at(&rect[7], inputs),
                    ]
                    .map(|r| (r * s) as f32);
                    let (color, paint, color2, g) = paint.placed(bt, alpha);
                    let (kind, c) = match stroke {
                        Some(width) => (RECT_STROKE, [(at(width, inputs) * s) as f32, 0.0, 0.0, 0.0]),
                        None => (RECT_FILL, [0.0; 4]),
                    };
                    self.push(Instance {
                        kind,
                        paint,
                        a: f4(r),
                        b: radii,
                        color,
                        c,
                        clip: f4(clip),
                        color2,
                        g,
                        ..Instance::default()
                    });
                }
                Prim::Fill {
                    transform,
                    outlines,
                    paint,
                    brush,
                } => {
                    let t = placed.at * affine(transform, inputs);
                    let bt = brush.as_ref().map_or(t, |b| t * affine(b, inputs));
                    let (color, paint, color2, g) = paint.placed(bt, alpha);
                    for outline in outlines {
                        let ps: Vec<Point> = outline.iter().map(|[x, y]| t * Point::new(at(x, inputs), at(y, inputs))).collect();
                        // A fan from the first point: its sides on the
                        // outline smoothed, those inside it not (no seams).
                        let n = ps.len();
                        for i in 1..n.saturating_sub(1) {
                            let (p0, p1, p2) = (ps[0], ps[i], ps[i + 1]);
                            let edges = (if i == 1 { 1 } else { 0 }) | 2 | (if i + 2 == n { 4 } else { 0 });
                            self.push(Instance {
                                kind: TRIANGLE,
                                paint,
                                edges,
                                a: [p0.x as f32, p0.y as f32, p1.x as f32, p1.y as f32],
                                b: [p2.x as f32, p2.y as f32, 0.0, 0.0],
                                color,
                                clip: f4(clip),
                                color2,
                                g,
                                ..Instance::default()
                            });
                        }
                    }
                }
                Prim::Stroke {
                    transform,
                    lines,
                    width,
                    paint,
                } => {
                    let t = placed.at * affine(transform, inputs);
                    let w = (at(width, inputs) * t.as_coeffs()[0].abs()) as f32;
                    let (color, paint, color2, g) = paint.placed(t, alpha);
                    for line in lines {
                        let ps: Vec<Point> = line.iter().map(|[x, y]| t * Point::new(at(x, inputs), at(y, inputs))).collect();
                        for pair in ps.windows(2) {
                            self.push(Instance {
                                kind: LINE,
                                paint,
                                a: [pair[0].x as f32, pair[0].y as f32, pair[1].x as f32, pair[1].y as f32],
                                color,
                                c: [w, 0.0, 0.0, 0.0],
                                clip: f4(clip),
                                color2,
                                g,
                                ..Instance::default()
                            });
                        }
                    }
                }
                Prim::ClipRect { transform, rect } => {
                    let t = placed.at * affine(transform, inputs);
                    let r = t.transform_rect_bbox(Rect::new(
                        at(&rect[0], inputs),
                        at(&rect[1], inputs),
                        at(&rect[2], inputs),
                        at(&rect[3], inputs),
                    ));
                    clips.push(clip.intersect(r));
                    opened.push(true);
                }
                Prim::Opacity(a) => {
                    alphas.push(alpha * a);
                    opened.push(false);
                }
                Prim::Pop => match opened.pop() {
                    Some(true) => {
                        clips.pop();
                    }
                    Some(false) => {
                        alphas.pop();
                    }
                    None => {}
                },
                Prim::Slot(n) => {
                    // The slot's mark pushed a layer its pop closes.
                    alphas.push(alpha);
                    opened.push(false);
                    self.slot(placed, *n, (clip, alpha), scale);
                }
                Prim::Text {
                    transform,
                    left,
                    top,
                    width,
                    line,
                } => {
                    let t = placed.at * affine(transform, inputs);
                    self.text(
                        placed,
                        t,
                        (at(left, inputs), at(top, inputs), at(width, inputs)),
                        line,
                        (clip, alpha),
                        scale,
                    );
                }
            }
        }
    }

    /// Slot `n` of `placed`'s page: its waveform, a chunk an instance, and
    /// its centre line at half the ink.
    fn slot(&mut self, placed: &Placed, n: usize, (clip, alpha): (Rect, f32), scale: f64) {
        let Some((name, edges, ink)) = placed.page.slots.get(n) else {
            return;
        };
        let inputs = &placed.inputs;
        let local = Rect::new(
            crate::paint::value_at(&edges[0], inputs),
            crate::paint::value_at(&edges[1], inputs),
            crate::paint::value_at(&edges[2], inputs),
            crate::paint::value_at(&edges[3], inputs),
        );
        if let Some((detail, length)) = placed.detail.as_ref().filter(|(detail, _)| detail.slot() == name) {
            let slot = theme::pages::SlotAt {
                name,
                rect: local,
                at: placed.at,
                ink: *ink,
            };
            let x0 = local.x0 - placed.cut * placed.zoom;
            let whole = Rect::new(x0, local.y0, x0 + length * placed.zoom - 2.0 * local.x0.max(0.0), local.y1);
            if !detail.paint(&mut Instancing::new(self, clip, alpha), &slot, whole, placed.zoom) {
                self.pending += 1;
            }
            return;
        }
        let wave = placed.wave.as_ref().filter(|_| name == "peaks");
        if wave.is_none() {
            // Its own fill draws it, into instances.
            if let Some(fill) = &placed.fill {
                let slot = theme::pages::SlotAt {
                    name,
                    rect: local,
                    at: placed.at,
                    ink: *ink,
                };
                fill(&mut Instancing::new(self, clip, alpha), &slot);
            }
            return;
        }
        let Some(wave) = wave else { return };
        let slot = placed.at.transform_rect_bbox(local);
        if slot.height() <= 3.0 * scale || slot.width() <= 0.0 {
            return;
        }
        let ink = ink.components;
        let color = [ink[0], ink[1], ink[2], ink[3] * alpha];
        let clip = clip.intersect(slot);
        // Pixels a second on the target; the level the canvas draws at.
        let pps = placed.zoom * scale;
        let level = (1.0 / pps.max(1e-9)).log2().floor() as i32;
        let step = 2f64.powi(level);
        let (mid, half) = (slot.y0 + slot.height() / 2.0, slot.height() / 2.0);
        // Layers each in their ink (a folder item's drums), else the one.
        match wave.layers() {
            Some(layers) => {
                for (index, (layer, own)) in layers.iter().enumerate() {
                    let slot = crate::wave::layer_rect(slot, wave.stereo(), index);
                    let color = own.map_or(color, |own| {
                        let c = own.components;
                        [c[0], c[1], c[2], c[3] * alpha]
                    });
                    self.wave(&**layer, (slot, clip), color, (pps, step, level), placed.cut);
                }
            }
            None => self.wave(&**wave, (slot, clip), color, (pps, step, level), placed.cut),
        }
        let line = Rect::new(slot.x0, mid - 0.015 * half, slot.x1, mid + 0.015 * half);
        self.push(Instance {
            kind: RECT_FILL,
            a: f4(line),
            color: [ink[0], ink[1], ink[2], ink[3] * alpha * 0.5],
            clip: f4(clip),
            ..Instance::default()
        });
        let pin = crate::wave::pin_ink(peniko::Color::new(color)).components;
        // As the waveform is placed: `cut` seconds in at the slot's left.
        for x in crate::wave::pins_shown(&**wave, slot.width() / scale, (placed.cut, placed.zoom)) {
            for part in crate::wave::pin_at(slot, x * scale, scale) {
                self.fill_rect(part, pin, clip);
            }
        }
    }

    /// `wave` in `slot` (target pixels), cut to `clip`, in `color`: a chunk
    /// of its columns an instance, at `pps` pixels a second (`step` seconds
    /// a column, at `level`), from `cut` seconds into it.
    fn wave(&mut self, wave: &dyn Wave, (slot, clip): (Rect, Rect), color: [f32; 4], (pps, step, level): (f64, f64, i32), cut: f64) {
        let (mid, half) = (slot.y0 + slot.height() / 2.0, slot.height() / 2.0);
        // The item's seconds in view (its slot cut to the clip), from where
        // the piece drawn starts.
        let (first, last) = (
            (cut + (clip.x0 - slot.x0) / pps).max(0.0),
            (cut + (clip.x1 - slot.x0) / pps).min(wave.length()),
        );
        if last <= first {
            return;
        }
        let span = CHUNK as f64 * step;
        let (a, b) = ((first / span).floor() as usize, (last / span).ceil() as usize);
        for n in a..b {
            let kept = self.columns.kept.contains_key(&(wave.key(), level, n));
            if !kept && self.reading > COLUMNS_BUDGET {
                self.pending += 1;
                continue;
            }
            let reading = (!kept).then(web_time::Instant::now);
            let chunk = self.columns.chunk(wave, level, n);
            if let Some(reading) = reading {
                self.reading += reading.elapsed().as_secs_f64();
            }
            let Some((base, count)) = chunk else { continue };
            let x = slot.x0 + (n as f64 * span - cut) * pps;
            let width = f64::from(count) * step * pps;
            self.push(Instance {
                kind: WAVE,
                a: f4(Rect::new(x, slot.y0, x + width, slot.y1)),
                b: [base as f32, count as f32, (step * pps) as f32, x as f32],
                color,
                c: [mid as f32, (0.96 * half) as f32, 0.0, 0.0],
                clip: f4(clip),
                ..Instance::default()
            });
        }
    }

    /// A line of text in its box (`left`, `top`, `width` in the page's
    /// space under `t`), a glyph an instance.
    fn text(
        &mut self,
        placed: &Placed,
        t: Affine,
        (left, top, width): (f64, f64, f64),
        line: &Line,
        (clip, alpha): (Rect, f32),
        scale: f64,
    ) {
        let whole: &str = match (&placed.rename, &line.cut) {
            (Some((from, to)), Some((whole, _))) if whole == from => to,
            (_, Some((whole, _))) => whole,
            (Some((from, to)), None) if line.text == *from => to,
            _ => &line.text,
        };
        // Cut again for the width it's drawn at (Frame's way).
        let cut: Arc<str>;
        let text: &str = match &line.cut {
            Some((_, how)) => {
                cut = placed
                    .font
                    .fit_cached(&line.spec, whole, line.size, line.spacing, width - 2.0, *how);
                &cut
            }
            None => whole,
        };
        if text.is_empty() {
            return;
        }
        let size = line.size * scale;
        let key = {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            (h.finish(), line.face, size.to_bits(), line.spacing.to_bits())
        };
        let laid = match self.names.get(&key) {
            Some(laid) => laid.clone(),
            None => {
                if self.names.len() > 16_384 {
                    self.names.clear();
                }
                let laid: Laid = Arc::new(placed.font.glyphs_of(&line.spec, text, size, line.spacing * scale));
                self.names.insert(key, laid.clone());
                laid
            }
        };
        let (glyphs, line_width) = (&laid.0, laid.1);
        let dx = match line.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => ((width * scale - line_width) / 2.0).max(0.0),
            TextAlign::Right => (width * scale - line_width).max(0.0),
        };
        let ascent = placed.font.ascent_cached(&line.spec, size);
        let origin = t * Point::new(left, top);
        let pen = Point::new((origin.x + dx).round(), (origin.y + ascent).round());
        let color = [line.color[0], line.color[1], line.color[2], line.color[3] * alpha];
        for (glyph_key, x, outline) in glyphs {
            let gx = pen.x + x.round();
            if gx > clip.x1 {
                break;
            }
            let Some(glyph) = self.glyph(*glyph_key, outline) else { continue };
            let at = Rect::new(
                gx + glyph.offset.0,
                pen.y + glyph.offset.1,
                gx + glyph.offset.0 + f64::from(glyph.size.0),
                pen.y + glyph.offset.1 + f64::from(glyph.size.1),
            );
            if at.x1 < clip.x0 {
                continue;
            }
            self.push(Instance {
                kind: GLYPH,
                a: f4(at),
                b: [glyph.texel.0 as f32, glyph.texel.1 as f32, 0.0, 0.0],
                color,
                clip: f4(clip),
                ..Instance::default()
            });
        }
    }

    /// A glyph in the atlas: kept, or rasterized and placed now.
    fn glyph(&mut self, key: u64, outline: &BezPath) -> Option<Glyph> {
        if let Some(kept) = self.glyphs.get(&(key, 0)) {
            return *kept;
        }
        let bounds = kurbo::Shape::bounding_box(outline);
        let glyph = if bounds.is_zero_area() {
            None
        } else {
            let (x0, y0) = (bounds.x0.floor(), bounds.y0.floor());
            let (w, h) = ((bounds.x1 - x0).ceil() as u32 + 1, (bounds.y1 - y0).ceil() as u32 + 1);
            let texel = self.atlas.place((w, h));
            texel.map(|texel| {
                let moved = Affine::translate((-x0, -y0)) * outline.clone();
                let coverage = rasterize(&moved, (w as usize, h as usize));
                for row in 0..h {
                    let to = ((texel.1 + row) * SIDE + texel.0) as usize;
                    self.atlas.pixels[to..to + w as usize].copy_from_slice(&coverage[(row * w) as usize..((row + 1) * w) as usize]);
                }
                self.atlas.mark(texel.1, texel.1 + h);
                Glyph {
                    texel,
                    size: (w, h),
                    offset: (x0, y0),
                }
            })
        };
        if self.atlas.full {
            // Full: every glyph placed again as it's next drawn.
            self.glyphs.clear();
            self.atlas = Atlas::new();
            self.atlas.mark(0, SIDE);
            return None;
        }
        self.glyphs.insert((key, 0), glyph);
        glyph
    }

    /// A new device to draw on (a rasteriser made for a window's device):
    /// what was made on the last one (pipeline, buffers, textures) is
    /// dropped, and made again on this one by the next [`Instanced::render`].
    /// A wgpu object is only good on the device that made it.
    pub fn on_new_device(&mut self) {
        self.gpu = None;
    }

    /// Whether it has drawn on a GPU: until it has (a renderer with no GPU,
    /// a pass not yet run), the painter draws items into its scene instead.
    #[must_use]
    pub fn active(&self) -> bool {
        self.gpu.is_some()
    }

    /// How many primitives this frame draws.
    #[must_use]
    pub fn len(&self) -> usize {
        self.instances.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Draw this frame's primitives over what `target` holds (its `format`
    /// and `size`).
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) {
        let _span = tracing::info_span!("arrangement.gpu", instances = self.instances.len(), panel = self.panel.len()).entered();
        if self.gpu.as_ref().is_none_or(|gpu| gpu.format != format) {
            self.gpu = Some(Gpu::new(device, format));
            self.atlas.mark(0, SIDE);
            self.columns.dirty = Some((0, SIDE));
            self.pictures.dirty = Some((0, SIDE));
            self.changed = true;
        }
        let gpu = self.gpu.as_mut().expect("made above");
        let upload = |texture: &wgpu::Texture, texels: &[u8], (from, to): (u32, u32)| {
            let (from, to) = (from.min(SIDE), to.min(SIDE));
            if to <= from {
                return;
            }
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: from, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &texels[(from * SIDE) as usize..(to * SIDE) as usize],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIDE),
                    rows_per_image: Some(to - from),
                },
                wgpu::Extent3d {
                    width: SIDE,
                    height: to - from,
                    depth_or_array_layers: 1,
                },
            );
        };
        if let Some(rows) = self.atlas.dirty.take() {
            upload(&gpu.glyphs, &self.atlas.pixels, rows);
        }
        if let Some(rows) = self.columns.dirty.take() {
            upload(&gpu.columns, &self.columns.texels, rows);
        }
        if let Some((from, to)) = self.pictures.dirty.take() {
            let (from, to) = (from.min(SIDE), to.min(SIDE));
            if to > from {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &gpu.pictures,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: from, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.pictures.texels[(from * SIDE * 4) as usize..(to * SIDE * 4) as usize],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIDE * 4),
                        rows_per_image: Some(to - from),
                    },
                    wgpu::Extent3d {
                        width: SIDE,
                        height: to - from,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        queue.write_buffer(&gpu.uniform, 0, bytemuck::cast_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]));
        let bytes = std::mem::size_of_val(self.instances.as_slice()) as u64;
        if bytes > gpu.capacity {
            gpu.capacity = bytes.next_power_of_two();
            gpu.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("arrangement instances"),
                size: gpu.capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.changed = true;
        }
        if self.changed && bytes > 0 {
            queue.write_buffer(&gpu.instances, 0, bytemuck::cast_slice(&self.instances));
        }
        self.changed = false;
        let heads = std::mem::size_of_val(self.panel.as_slice()) as u64;
        if heads > gpu.panel_capacity {
            gpu.panel_capacity = heads.next_power_of_two();
            gpu.panel = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("arrangement panel"),
                size: gpu.panel_capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.panel_changed = true;
        }
        if self.panel_changed && heads > 0 {
            queue.write_buffer(&gpu.panel, 0, bytemuck::cast_slice(&self.panel));
        }
        self.panel_changed = false;
        let over = std::mem::size_of_val(self.overlay.as_slice()) as u64;
        if over > gpu.overlay_capacity {
            gpu.overlay_capacity = over.next_power_of_two();
            gpu.overlay = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("arrangement overlay"),
                size: gpu.overlay_capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if over > 0 {
            queue.write_buffer(&gpu.overlay, 0, bytemuck::cast_slice(&self.overlay));
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("arrangement items"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("arrangement items"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&gpu.pipeline);
            pass.set_bind_group(0, &gpu.bind_group, &[]);
            if bytes > 0 {
                pass.set_vertex_buffer(0, gpu.instances.slice(..bytes));
                pass.draw(0..4, 0..self.instances.len() as u32);
            }
            if heads > 0 {
                pass.set_vertex_buffer(0, gpu.panel.slice(..heads));
                pass.draw(0..4, 0..self.panel.len() as u32);
            }
            if over > 0 {
                pass.set_vertex_buffer(0, gpu.overlay.slice(..over));
                pass.draw(0..4, 0..self.overlay.len() as u32);
            }
        }
        queue.submit([encoder.finish()]);
    }
}

impl Gpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Gpu {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("arrangement items"),
            source: wgpu::ShaderSource::Wgsl(include_str!("instanced.wgsl").into()),
        });
        let texture = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let (glyphs, columns) = (
            texture("arrangement glyphs", wgpu::TextureFormat::R8Unorm),
            texture("arrangement columns", wgpu::TextureFormat::R8Unorm),
        );
        let pictures = texture("arrangement pictures", wgpu::TextureFormat::Rgba8Unorm);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("arrangement frame"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("arrangement items"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
                texture_entry(2),
                texture_entry(3),
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("arrangement items"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&glyphs.create_view(&wgpu::TextureViewDescriptor::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&columns.create_view(&wgpu::TextureViewDescriptor::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&pictures.create_view(&wgpu::TextureViewDescriptor::default())),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("arrangement items"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![0 => Uint32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("arrangement items"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: blend,
                        alpha: blend,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("arrangement instances"),
            size: 1 << 16,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let overlay = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("arrangement overlay"),
            size: 1 << 12,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let panel = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("arrangement panel"),
            size: 1 << 16,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Gpu {
            format,
            pipeline,
            bind_group,
            uniform,
            glyphs,
            columns,
            pictures,
            instances,
            capacity: 1 << 16,
            overlay,
            overlay_capacity: 1 << 12,
            panel,
            panel_capacity: 1 << 16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_longer_comp_replaces_one_row_without_moving_its_neighbours_into_it() {
        let mut gpu = Instanced::new();
        let draw = |gpu: &mut Instanced, rows: &Rows, keys: [u64; 3]| {
            gpu.begin(true);
            let mut changed = Vec::new();
            for (row, key) in keys.into_iter().enumerate() {
                if gpu.reuse_row(rows, row, key) {
                    continue;
                }
                changed.push(row);
                let start = gpu.len();
                for _ in 0..key {
                    gpu.push(Instance {
                        kind: key as u32,
                        ..Instance::default()
                    });
                }
                gpu.remember_row(row, key, start);
            }
            changed
        };
        assert_eq!(draw(&mut gpu, &Rows::default(), [1, 2, 3]), [0, 1, 2]);
        let old = gpu.take_rows();
        assert_eq!(draw(&mut gpu, &old, [1, 4, 3]), [1]);
        let mut fresh = Instanced::new();
        draw(&mut fresh, &Rows::default(), [1, 4, 3]);
        assert_eq!(gpu.instances, fresh.instances);
        let old = gpu.take_rows();
        assert_eq!(draw(&mut gpu, &old, [1, 2, 3]), [1]);
        gpu.pending = 1;
        assert!(gpu.take_rows().ranges.is_empty());
        gpu.pending = 0;
        gpu.pictures.full = true;
        assert!(gpu.take_rows().ranges.is_empty());
    }

    #[test]
    fn a_square_rasterizes_to_full_coverage_inside_and_none_outside() {
        let square = kurbo::Shape::to_path(&Rect::new(1.0, 1.0, 3.0, 3.0), 0.1);
        let cov = rasterize(&square, (4, 4));
        assert_eq!(cov[5], 255, "inside");
        assert_eq!(cov[0], 0, "outside");
        assert_eq!(cov[15], 0, "outside");
    }

    #[test]
    fn a_half_covered_pixel_is_half_ink() {
        let half = kurbo::Shape::to_path(&Rect::new(0.0, 0.0, 0.5, 1.0), 0.1);
        let cov = rasterize(&half, (2, 1));
        assert!((i32::from(cov[0]) - 128).abs() <= 1, "{}", cov[0]);
        assert_eq!(cov[1], 0);
    }

    #[test]
    fn the_shader_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(include_str!("instanced.wgsl"))
            .unwrap_or_else(|why| panic!("{}", why.emit_to_string(include_str!("instanced.wgsl"))));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
            .validate(&module)
            .expect("a valid module");
    }

    /// An image filling a rect is one instance: where it's drawn, where its
    /// pixels land and their scale, and its texels copied into the atlas,
    /// once however often it's drawn.
    #[test]
    fn an_image_is_one_picture_instance_from_the_atlas() {
        use frame::render::canvas::Canvas as _;
        let pixels: Vec<u8> = (0..4 * 2 * 4).map(|n| n as u8).collect();
        let image = peniko::ImageData {
            data: peniko::Blob::new(Arc::new(pixels.clone())),
            format: peniko::ImageFormat::Rgba8,
            alpha_type: peniko::ImageAlphaType::Alpha,
            width: 4,
            height: 2,
        };
        let brush = peniko::Brush::Image(peniko::ImageBrush::new(image));
        let mut instanced = Instanced::new();
        let rect = kurbo::Shape::to_path(&Rect::new(0.0, 0.0, 8.0, 4.0), 0.1);
        for _ in 0..2 {
            Instancing::new(&mut instanced, Rect::new(0.0, 0.0, 100.0, 100.0), 0.5).fill(
                Affine::translate((10.0, 20.0)),
                peniko::Fill::NonZero,
                &brush,
                Some(Affine::scale(2.0)),
                &rect,
            );
        }
        assert_eq!(instanced.instances.len(), 2);
        let i = instanced.instances[0];
        assert_eq!(i.kind, PICTURE);
        assert_eq!(i.a, [10.0, 20.0, 18.0, 24.0]);
        assert_eq!(i.b, [10.0, 20.0, 0.5, 0.5], "a texel every two pixels");
        assert_eq!((i.c, i.color[3]), ([0.0, 0.0, 4.0, 2.0], 0.5));
        assert_eq!(instanced.instances[1].c, i.c, "placed once");
        assert_eq!(&instanced.pictures.texels[..16], &pixels[..16]);
        assert_eq!(
            &instanced.pictures.texels[(SIDE * 4) as usize..(SIDE * 4) as usize + 16],
            &pixels[16..]
        );
        assert_eq!(instanced.pictures.dirty, Some((0, 2)));
    }

    #[test]
    fn instances_are_the_size_the_shader_reads() {
        assert_eq!(std::mem::size_of::<Instance>(), 128);
    }
}
