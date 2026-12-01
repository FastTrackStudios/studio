//! A Frame [`Canvas`] that writes SVG: what a page paints, as markup a view
//! puts in the window (`dangerous_inner_html`) or a test reads.
//!
//! One page instance is one `<svg>`: its fills and strokes as `<path>`s
//! with their transform, its clips and opacity groups as `<g>`s (the clip
//! shapes in `<clipPath>`s whose ids start with the instance's key, so two
//! instances in one window never share one), its text as `<text>` set in
//! the theme's family.
//!
//! **Slots** (nodes named `%name`): the view's own content goes in at the
//! slot's place in paint order, drawn in `currentColor`; the slot node's
//! own fill, which Frame paints straight after, is not painted but taken
//! as that colour (its *ink*). So a pack styles what only the engine can
//! supply (peaks, notes, swatches) by filling its slot, and the view never
//! decides a colour. A slot with no fill of its own is drawn in the ink
//! the view passes as the default.

use std::fmt::Write as _;

use frame::theme::runtime::{Canvas, TextAlign, TextRun};
use kurbo::{Affine, BezPath, Rect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};

/// Where a slot's ink goes until it's known.
const INK: &str = "\u{1}ink";

/// An SVG being written.
pub(super) struct Svg<'a> {
    /// The instance's key: the start of every id it defines.
    key: &'a str,
    /// The instance's box: a clip that holds all of it clips nothing (the
    /// `<svg>` is clipped to its box already), so none is written.
    size: (f64, f64),
    out: String,
    /// `<defs>` content: clip paths and gradients.
    defs: String,
    next_id: u32,
    /// How many groups each push opened (a pop closes them).
    open: Vec<u8>,
    /// The slots still waiting for their node's fill: (index, its box).
    waiting: Vec<(usize, Rect)>,
    /// Each slot's name and ink, by index, the ink once seen.
    inks: Vec<(String, Option<String>)>,
}

impl<'a> Svg<'a> {
    pub(super) fn new(key: &'a str, size: (f64, f64)) -> Self {
        Self { key, size, out: String::with_capacity(1024), defs: String::new(), next_id: 0, open: Vec::new(), waiting: Vec::new(), inks: Vec::new() }
    }

    /// The view's content for a slot at `at`: written now, in paint order,
    /// in the colour the slot's own fill gives it.
    pub(super) fn slot(&mut self, name: &str, at: Rect, content: &str) {
        let index = self.inks.len();
        self.inks.push((name.to_owned(), None));
        self.waiting.push((index, at));
        // The ink goes straight into the content's paint (`currentColor`),
        // so a renderer that doesn't carry `color` into an SVG still draws it.
        let content = content.replace("currentColor", &format!("{INK}{index}\u{1}"));
        let _ = write!(self.out, "<g>{content}</g>");
    }

    /// The finished `<svg>`, `width × height`, and each slot's ink by its
    /// name; a slot whose node had no fill is drawn in `ink`.
    pub(super) fn finish(mut self, width: f64, height: f64, ink: &str) -> (String, Vec<(String, String)>) {
        while self.open.pop().is_some_and(|groups| {
            for _ in 0..groups {
                self.out.push_str("</g>");
            }
            true
        }) {}
        let mut body = self.out;
        for (index, (_, found)) in self.inks.iter().enumerate() {
            body = body.replace(&format!("{INK}{index}\u{1}"), found.as_deref().unwrap_or(ink));
        }
        let inks = self.inks.into_iter().map(|(name, found)| (name, found.unwrap_or_else(|| ink.to_owned()))).collect();
        let defs = if self.defs.is_empty() { String::new() } else { format!("<defs>{}</defs>", self.defs) };
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" style=\"display:block\">{defs}{body}</svg>",
            w = num(width),
            h = num(height)
        );
        (svg, inks)
    }

    fn id(&mut self, kind: &str) -> String {
        self.next_id += 1;
        format!("{}-{kind}{}", self.key, self.next_id)
    }

    /// A brush as a paint attribute's value, adding a gradient to the defs.
    fn paint(&mut self, brush: &Brush, brush_transform: Option<Affine>) -> String {
        match brush {
            Brush::Solid(color) => css(*color),
            Brush::Gradient(gradient) => {
                let id = self.id("g");
                let stops: String = gradient
                    .stops
                    .iter()
                    .map(|stop| format!("<stop offset=\"{}\" stop-color=\"{}\"/>", num(f64::from(stop.offset)), css(stop.color.to_alpha_color())))
                    .collect();
                let at = brush_transform.map(|t| format!(" gradientTransform=\"{}\"", matrix(t))).unwrap_or_default();
                match gradient.kind {
                    peniko::GradientKind::Linear(line) => {
                        let _ = write!(
                            self.defs,
                            "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{at}>{stops}</linearGradient>",
                            num(line.start.x),
                            num(line.start.y),
                            num(line.end.x),
                            num(line.end.y)
                        );
                    }
                    peniko::GradientKind::Radial(radial) => {
                        let _ = write!(
                            self.defs,
                            "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" fx=\"{}\" fy=\"{}\" cx=\"{}\" cy=\"{}\" r=\"{}\"{at}>{stops}</radialGradient>",
                            num(radial.start_center.x),
                            num(radial.start_center.y),
                            num(radial.end_center.x),
                            num(radial.end_center.y),
                            num(f64::from(radial.end_radius))
                        );
                    }
                    // SVG has no sweep: its first colour.
                    peniko::GradientKind::Sweep(_) => {
                        return gradient.stops.first().map_or_else(|| "none".to_owned(), |stop| css(stop.color.to_alpha_color()));
                    }
                }
                format!("url(#{id})")
            }
            // Pages hold no images.
            Brush::Image(_) => "none".to_owned(),
        }
    }

    /// A fill that is a waiting slot's own node: its colour becomes the
    /// slot's ink, and it is not painted.
    fn takes_ink(&mut self, transform: Affine, brush: &Brush, shape: &BezPath) -> bool {
        let Some(&(index, at)) = self.waiting.first() else { return false };
        let bounds = transform.transform_rect_bbox(shape.bounding_box());
        let near = |a: f64, b: f64| (a - b).abs() <= 0.75;
        if !(near(bounds.x0, at.x0) && near(bounds.y0, at.y0) && near(bounds.x1, at.x1) && near(bounds.y1, at.y1)) {
            return false;
        }
        self.waiting.remove(0);
        let ink = match brush {
            Brush::Solid(color) => css(*color),
            Brush::Gradient(gradient) => gradient.stops.first().map_or_else(|| "currentColor".to_owned(), |stop| css(stop.color.to_alpha_color())),
            Brush::Image(_) => return false,
        };
        if let Some(slot) = self.inks.get_mut(index) {
            slot.1 = Some(ink);
        }
        true
    }
}

impl Canvas for Svg<'_> {
    fn fill(&mut self, transform: Affine, rule: Fill, brush: &Brush, brush_transform: Option<Affine>, shape: &BezPath) {
        if self.takes_ink(transform, brush, shape) {
            return;
        }
        // Anything painted after a slot's place that isn't its node ends the wait.
        self.waiting.clear();
        let paint = self.paint(brush, brush_transform);
        let rule = if matches!(rule, Fill::EvenOdd) { " fill-rule=\"evenodd\"" } else { "" };
        let _ = write!(self.out, "<path d=\"{}\" fill=\"{paint}\"{rule}{}/>", path(shape), at(transform));
    }

    fn stroke(&mut self, transform: Affine, style: &Stroke, brush: &Brush, shape: &BezPath) {
        self.waiting.clear();
        let paint = self.paint(brush, None);
        let cap = match style.start_cap {
            kurbo::Cap::Butt => "",
            kurbo::Cap::Round => " stroke-linecap=\"round\"",
            kurbo::Cap::Square => " stroke-linecap=\"square\"",
        };
        let join = match style.join {
            kurbo::Join::Miter => "",
            kurbo::Join::Round => " stroke-linejoin=\"round\"",
            kurbo::Join::Bevel => " stroke-linejoin=\"bevel\"",
        };
        let dash = if style.dash_pattern.is_empty() {
            String::new()
        } else {
            format!(" stroke-dasharray=\"{}\"", style.dash_pattern.iter().map(|d| num(*d)).collect::<Vec<_>>().join(" "))
        };
        let _ = write!(
            self.out,
            "<path d=\"{}\" fill=\"none\" stroke=\"{paint}\" stroke-width=\"{}\"{cap}{join}{dash}{}/>",
            path(shape),
            num(style.width),
            at(transform)
        );
    }

    fn push_clip(&mut self, transform: Affine, shape: &BezPath) {
        let bounds = transform.transform_rect_bbox(shape.bounding_box());
        if bounds.x0 <= 0.5 && bounds.y0 <= 0.5 && bounds.x1 >= self.size.0 - 0.5 && bounds.y1 >= self.size.1 - 0.5 && shape.elements().len() <= 10 {
            // The whole box: nothing to clip (a rounded corner is a few
            // more segments, and is still written).
            self.open.push(0);
            return;
        }
        let id = self.id("c");
        let _ = write!(self.defs, "<clipPath id=\"{id}\"><path d=\"{}\"{}/></clipPath>", path(shape), at(transform));
        let _ = write!(self.out, "<g clip-path=\"url(#{id})\">");
        self.open.push(1);
    }

    fn push_opacity(&mut self, transform: Affine, alpha: f32, shape: &BezPath) {
        self.push_clip(transform, shape);
        let _ = write!(self.out, "<g opacity=\"{}\">", num(f64::from(alpha)));
        if let Some(groups) = self.open.last_mut() {
            *groups += 1;
        }
    }

    fn pop(&mut self) {
        for _ in 0..self.open.pop().unwrap_or(0) {
            self.out.push_str("</g>");
        }
    }

    fn handles_text(&self) -> bool {
        true
    }

    fn text(&mut self, transform: Affine, run: &TextRun) -> bool {
        self.waiting.clear();
        let (x, anchor) = match run.align {
            TextAlign::Left => (run.left, "start"),
            TextAlign::Center => (run.left + run.width / 2.0, "middle"),
            TextAlign::Right => (run.left + run.width, "end"),
        };
        // The baseline: Frame's ascent for its face, 0.8 of the size.
        let y = run.top + run.size * 0.8;
        let weight = run.weight.map(|w| format!(" font-weight=\"{}\"", num(w))).unwrap_or_default();
        let family = run.family.as_deref().unwrap_or("Inter");
        let spacing = if run.letter_spacing == 0.0 { String::new() } else { format!(" letter-spacing=\"{}\"", num(run.letter_spacing)) };
        let _ = write!(
            self.out,
            "<text x=\"{}\" y=\"{}\" font-size=\"{}\" font-family=\"{}, Fira Sans, DejaVu Sans, sans-serif\" fill=\"{}\" text-anchor=\"{anchor}\"{weight}{spacing}{}>{}</text>",
            num(x),
            num(y),
            num(run.size),
            escape(family),
            css(run.color),
            at(transform),
            escape(&run.text)
        );
        true
    }
}

/// A path's `d`, its numbers short.
fn path(shape: &BezPath) -> String {
    use kurbo::PathEl;
    let mut d = String::with_capacity(shape.elements().len() * 16);
    let p = |d: &mut String, pt: kurbo::Point| {
        d.push_str(&num(pt.x));
        d.push(',');
        d.push_str(&num(pt.y));
    };
    for el in shape.elements() {
        match *el {
            PathEl::MoveTo(a) => {
                d.push('M');
                p(&mut d, a);
            }
            PathEl::LineTo(a) => {
                d.push('L');
                p(&mut d, a);
            }
            PathEl::QuadTo(a, b) => {
                d.push('Q');
                p(&mut d, a);
                d.push(' ');
                p(&mut d, b);
            }
            PathEl::CurveTo(a, b, c) => {
                d.push('C');
                p(&mut d, a);
                d.push(' ');
                p(&mut d, b);
                d.push(' ');
                p(&mut d, c);
            }
            PathEl::ClosePath => d.push('Z'),
        }
    }
    d
}

/// `transform` as an attribute, nothing for the identity.
fn at(transform: Affine) -> String {
    if transform == Affine::IDENTITY { String::new() } else { format!(" transform=\"{}\"", matrix(transform)) }
}

fn matrix(t: Affine) -> String {
    let [a, b, c, d, e, f] = t.as_coeffs();
    format!("matrix({} {} {} {} {} {})", num(a), num(b), num(c), num(d), num(e), num(f))
}

/// A colour as SVG paint: `rgb(…)`, or `rgba(…)` when it isn't opaque.
pub(super) fn css(color: Color) -> String {
    let [r, g, b, a] = color.to_rgba8().to_u8_array();
    if a == 255 { format!("rgb({r},{g},{b})") } else { format!("rgba({r},{g},{b},{})", num(f64::from(a) / 255.0)) }
}

/// A number short: three places, no trailing zeros.
fn num(v: f64) -> String {
    let s = format!("{:.2}", if v.abs() < 5e-3 { 0.0 } else { v });
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Text safe in markup.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_never_minus_zero() {
        assert_eq!(num(1.0), "1");
        assert_eq!(num(0.25), "0.25");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(1.23456), "1.23");
    }

    #[test]
    fn a_slots_own_fill_is_its_ink_and_is_not_painted() {
        let mut svg = Svg::new("k", (100.0, 100.0));
        let at = Rect::new(0.0, 0.0, 10.0, 4.0);
        svg.slot("peaks", at, "<path d=\"M0 0\" fill=\"currentColor\"/>");
        svg.fill(Affine::IDENTITY, Fill::NonZero, &Brush::Solid(Color::from_rgb8(255, 0, 0)), None, &at.to_path(0.1));
        let (out, inks) = svg.finish(10.0, 4.0, "black");
        assert_eq!(inks, [("peaks".to_owned(), "rgb(255,0,0)".to_owned())]);
        assert!(out.contains("fill=\"rgb(255,0,0)\""), "{out}");
        assert_eq!(out.matches("<path").count(), 1, "only the view's content: {out}");
    }

    #[test]
    fn a_slot_with_no_fill_of_its_own_takes_the_default() {
        let mut svg = Svg::new("k", (100.0, 100.0));
        svg.slot("peaks", Rect::new(0.0, 0.0, 10.0, 4.0), "<rect fill=\"currentColor\"/>");
        svg.fill(Affine::IDENTITY, Fill::NonZero, &Brush::Solid(Color::from_rgb8(1, 2, 3)), None, &Rect::new(0.0, 0.0, 3.0, 3.0).to_path(0.1));
        let (out, _) = svg.finish(10.0, 4.0, "gold");
        assert!(out.contains("fill=\"gold\""), "{out}");
        assert!(out.contains("rgb(1,2,3)"), "the other fill is painted: {out}");
    }

    #[test]
    fn clip_ids_start_with_the_instance_key() {
        let mut svg = Svg::new("item-7", (100.0, 100.0));
        svg.push_clip(Affine::IDENTITY, &Rect::new(0.0, 0.0, 1.0, 1.0).to_path(0.1));
        svg.pop();
        let (out, _) = svg.finish(1.0, 1.0, "black");
        assert!(out.contains("id=\"item-7-c1\"") && out.contains("url(#item-7-c1)"), "{out}");
    }

    #[test]
    fn a_clip_around_the_whole_box_is_not_written() {
        let mut svg = Svg::new("k", (10.0, 4.0));
        svg.push_clip(Affine::IDENTITY, &Rect::new(0.0, 0.0, 10.0, 4.0).to_path(0.1));
        svg.fill(Affine::IDENTITY, Fill::NonZero, &Brush::Solid(Color::from_rgb8(1, 2, 3)), None, &Rect::new(0.0, 0.0, 3.0, 3.0).to_path(0.1));
        svg.pop();
        let (out, _) = svg.finish(10.0, 4.0, "black");
        assert!(!out.contains("clip"), "{out}");
        assert!(out.contains("d=\"M0,0L3,0L3,3L0,3Z\""), "short numbers: {out}");
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
    }
}
