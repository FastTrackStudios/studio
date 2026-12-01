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
//! slot's place in paint order, drawn in `currentColor`, which is written
//! as the slot's `arg:ink` (Frame's slot arguments). So a pack styles what
//! only the engine can supply (peaks, notes, swatches) by its slot's
//! arguments, and the view never decides a colour. A slot with no ink is
//! drawn in the ink the view passes as the default.

use std::fmt::Write as _;

use frame::theme::runtime::{Canvas, TextAlign, TextRun};
use kurbo::{Affine, BezPath, Rect, RoundedRect, Shape as _, Stroke};
use peniko::{Brush, Color, Fill};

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
    /// Each slot's name and ink.
    inks: Vec<(String, String)>,
}

impl<'a> Svg<'a> {
    pub(super) fn new(key: &'a str, size: (f64, f64)) -> Self {
        Self { key, size, out: String::with_capacity(1024), defs: String::new(), next_id: 0, open: Vec::new(), inks: Vec::new() }
    }

    /// The view's content for slot `name`: written now, in paint order, in
    /// `ink` (its `currentColor`; `None`: the default ink, written when the
    /// picture is finished).
    pub(super) fn slot(&mut self, name: &str, ink: Option<String>, content: &str) {
        let ink = ink.unwrap_or_else(|| DEFAULT.to_owned());
        let _ = write!(self.out, "<g>{}</g>", content.replace("currentColor", &ink));
        self.inks.push((name.to_owned(), ink));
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
        let body = self.out.replace(DEFAULT, ink);
        let inks = self.inks.into_iter().map(|(name, found)| (name, if found == DEFAULT { ink.to_owned() } else { found })).collect();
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
}

impl Canvas for Svg<'_> {
    fn fill(&mut self, transform: Affine, rule: Fill, brush: &Brush, brush_transform: Option<Affine>, shape: &BezPath) {
        let paint = self.paint(brush, brush_transform);
        let rule = if matches!(rule, Fill::EvenOdd) { " fill-rule=\"evenodd\"" } else { "" };
        let _ = write!(self.out, "<path d=\"{}\" fill=\"{paint}\"{rule}{}/>", path(shape), at(transform));
    }

    fn stroke(&mut self, transform: Affine, style: &Stroke, brush: &Brush, shape: &BezPath) {
        let paint = self.paint(brush, None);
        let _ = write!(self.out, "<path d=\"{}\" fill=\"none\" stroke=\"{paint}\"{}{}/>", path(shape), stroke_attrs(style), at(transform));
    }

    fn fill_rounded(&mut self, transform: Affine, brush: &Brush, brush_transform: Option<Affine>, rect: &RoundedRect) {
        let paint = self.paint(brush, brush_transform);
        let _ = write!(self.out, "{} fill=\"{paint}\"{}/>", open_rect(rect), at(transform));
    }

    fn stroke_rounded(&mut self, transform: Affine, style: &Stroke, brush: &Brush, rect: &RoundedRect) {
        let paint = self.paint(brush, None);
        let _ = write!(self.out, "{} fill=\"none\" stroke=\"{paint}\"{}{}/>", open_rect(rect), stroke_attrs(style), at(transform));
    }

    fn push_clip_rounded(&mut self, transform: Affine, rect: &RoundedRect) {
        let bounds = transform.transform_rect_bbox(rect.rect());
        let square = rect.radii().as_single_radius().is_some_and(|r| r <= 0.0);
        if square && bounds.x0 <= 0.5 && bounds.y0 <= 0.5 && bounds.x1 >= self.size.0 - 0.5 && bounds.y1 >= self.size.1 - 0.5 {
            // The whole box: nothing to clip.
            self.open.push(0);
            return;
        }
        let id = self.id("c");
        let _ = write!(self.defs, "<clipPath id=\"{id}\">{}{}/></clipPath>", open_rect(rect), at(transform));
        let _ = write!(self.out, "<g clip-path=\"url(#{id})\">");
        self.open.push(1);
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

/// A rectangle's `<rect` and its box (and its corners, when they're one
/// radius), its tag left open for paint; four different corners as a path.
fn open_rect(rect: &RoundedRect) -> String {
    let r = rect.rect();
    match rect.radii().as_single_radius() {
        Some(radius) => {
            let rx = if radius > 0.0 { format!(" rx=\"{}\"", num(radius)) } else { String::new() };
            format!("<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{rx}", num(r.x0), num(r.y0), num(r.width()), num(r.height()))
        }
        None => format!("<path d=\"{}\"", path(&rect.to_path(0.1))),
    }
}

/// A stroke's width, caps, joins and dashes as attributes.
fn stroke_attrs(style: &Stroke) -> String {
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
    format!(" stroke-width=\"{}\"{cap}{join}{dash}", num(style.width))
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

/// The default ink until the picture is finished (a character no paint
/// or text holds).
const DEFAULT: &str = "\u{1}ink\u{1}";

/// A colour as SVG paint, from Frame's.
pub(super) fn ink_of(c: frame::theme::runtime::Rgba) -> String {
    let [r, g, b, a] = c.to_rgba8();
    if a == 255 { format!("rgb({r},{g},{b})") } else { format!("rgba({r},{g},{b},{})", num(f64::from(a) / 255.0)) }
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
    fn a_slots_ink_paints_its_content() {
        let mut svg = Svg::new("k", (10.0, 4.0));
        svg.slot("peaks", Some("rgb(255,0,0)".into()), "<path d=\"M0 0\" fill=\"currentColor\"/>");
        let (out, inks) = svg.finish(10.0, 4.0, "black");
        assert_eq!(inks, [("peaks".to_owned(), "rgb(255,0,0)".to_owned())]);
        assert!(out.contains("fill=\"rgb(255,0,0)\""), "{out}");
    }

    #[test]
    fn a_slot_with_no_ink_takes_the_default() {
        let mut svg = Svg::new("k", (10.0, 4.0));
        svg.slot("peaks", None, "<rect fill=\"currentColor\"/>");
        let (out, inks) = svg.finish(10.0, 4.0, "gold");
        assert!(out.contains("fill=\"gold\""), "{out}");
        assert_eq!(inks, [("peaks".to_owned(), "gold".to_owned())]);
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
    fn a_rectangle_is_a_rect_with_its_radius() {
        let mut svg = Svg::new("k", (100.0, 100.0));
        svg.fill_rounded(Affine::IDENTITY, &Brush::Solid(Color::from_rgb8(1, 2, 3)), None, &RoundedRect::new(2.0, 3.0, 12.0, 8.0, 3.0));
        svg.stroke_rounded(Affine::IDENTITY, &Stroke::new(1.0), &Brush::Solid(Color::from_rgb8(4, 5, 6)), &RoundedRect::new(0.0, 0.0, 5.0, 5.0, 0.0));
        let (out, _) = svg.finish(100.0, 100.0, "black");
        assert!(out.contains("<rect x=\"2\" y=\"3\" width=\"10\" height=\"5\" rx=\"2.5\" fill=\"rgb(1,2,3)\"/>"), "the radius as kurbo keeps it, at most half the short side: {out}");
        assert!(out.contains("<rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" fill=\"none\" stroke=\"rgb(4,5,6)\" stroke-width=\"1\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"), "a square one has no rx: {out}");
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(escape("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
    }
}
