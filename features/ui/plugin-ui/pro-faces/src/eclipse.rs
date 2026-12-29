//! Eclipse: the look of Studio's own effects. Dark caps stand in front of
//! a light, and the light says the value.
//!
//! Every token and every part an effect is built from is here and in
//! `eclipse_menu` (knob, fader, menu, button, handle, meter, header, bottom
//! bar, floating panel), and an effect draws no version of its own.
//!
//! # A new effect
//!
//! 1. Pick its colour, once, at the top of its file, and draw every part
//!    through it:
//!
//!    ```ignore
//!    pub(crate) const LOOK: Theme = Theme::BLUE;
//!
//!    LOOK.well(b, root, (on.w, on.head, on.bottom()));
//!    LOOK.header(b, root, on, "Delay", "delay/on");
//!    let (_, tinted) = LOOK.knob(b, root, &Knob { .. });
//!    ```
//!
//!    What it draws of its own takes `LOOK.light`, `LOOK.pale` and
//!    `LOOK.ground`, never a colour written out. Only what the light
//!    says is coloured: the ground, the type, hairlines and the music
//!    itself ([`heard`], `LOOK.level`) are grey in every effect, so the
//!    colour is always what the effect does (a compressor's reduction).
//! 2. Draw it for a [`Screen`], the desk's and the tablet's, with
//!    [`carry_font`] on each document and [`for_fingers`] on the tablet's;
//!    `eclipse_strip::small` is its picture in the mixer.
//! 3. Order: the well, the graph, the header, the bottom bar, then
//!    `LOOK.window` (track, preset, undo, A/B) with `LOOK.rest` in it, or
//!    `eclipse_menu::window_bar` in a drawer of its own: a look hides the
//!    window's bar, and these are the way back to it. Menus and floating
//!    panels come last (`Above`).
//! 4. A part whose colour follows a value (a band's, or how hard an effect
//!    works) gives back what is `tinted`: hand that to [`takes_colour`], or
//!    to a control with `tint` and `tint_shades` of its own.
//!
//! `eclipse_eq` (a graph with bands) and `eclipse_comp` (a history and a row
//! of knobs) are the two to copy from.
//!
//! # What goes wrong without an error
//!
//! - What a curve carries as its marker can't be pressed. A ring that is
//!   dragged along a line gets a value of its own and moves by that.
//! - A handle travels over the whole of its parent: make the parent exactly
//!   the plot.
//! - A curve that reads a feed is drawn again whenever the feed comes, 60
//!   times a second. One that stands still while sound plays reads parameters
//!   only.
//! - A moving curve costs by its points. The straight edge that closes a
//!   filled one needs two, not one for each point of the line above it.
//! - A place worked out while the package is written (the crest of a synced
//!   wave) is old once its processor changes: write the packages again, and
//!   have a test that compares the two.
//!
//! These do say so: a menu larger than its panel stops the generator, and a
//! mapped control that is shown nowhere is refused when the package loads (a
//! curve that reads the parameter shows it).
//!
//! The light is never blurred while it plays. A blurred line is a stack of
//! the line's own shape, each a little wider and fainter ([`falloff`]); a
//! blurred dot is a radial gradient. Both are plain fills.

use std::collections::HashSet;

use frame::document::proto::{
    Asset, Color, CornerRadii, Node, NodeId, NodeKind, Paint, PaintKind, Scene, Stroke, StrokeAlign, StrokeCap, StrokeJoin, TextAlign,
};
use frame::feed::proto::ValueFormat;
use frame::motion::proto::{Motion, Target};
use frame::surface::kit::draw::{self, Lettering};
use frame::surface::proto::{
    Binding, ButtonMode, Condition, Control, ControlKind, EntryId, Hold, Interact, Moved, Orientation, ParamAddr, SlotRole, Source, Zoom,
};
use frame::surface::widgets::Builder;

use crate::eclipse_heat::push;

// ── tokens ──────────────────────────────────────────────────────────────

/// How strong the light is: 1 as designed.
pub const GLOW: f64 = 1.0;
/// Every band's handle carries its number, not the picked one's alone.
pub const NUMBERED: bool = false;

pub const TEXT: &str = "#e4e4e4";
pub const BRIGHT: &str = "#f7f7f7";
pub const NAME: &str = "#c6c6c6";
pub const SCALE: &str = "#b5b5b5";
pub const DIM: &str = "#8f8f8f";
pub const FAINT: &str = "#626262";
/// Hairlines and empty tracks, always thin.
pub const HAIR: &str = "#c2c2c2";
/// The lit rim of a cap, a button and a menu.
pub const RIM: &str = "#d8d8d8";
pub const WHITE: &str = "#ffffff";
/// Something is wrong: as the "!" on an effect that isn't running.
pub const WARNING: &str = "#ffbc71";
/// What an engine reads where there is no sound.
const SILENT_DB: f64 = -120.0;

/// The stops of a gradient that is always the same.
type Stops<const N: usize> = [(f64, &'static str); N];

/// The dark everything stands on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ground {
    /// Behind a graph.
    pub well: Stops<3>,
    pub header: Stops<2>,
    /// The bottom bar, and the shade over an effect that is off.
    pub floor: &'static str,
    /// A floating panel.
    pub panel: Stops<3>,
    pub menu: Stops<2>,
    /// A button's body.
    pub raised: Stops<2>,
    /// A knob's cap.
    pub cap: Stops<3>,
    /// Inside a handle or a thumb.
    pub hole: &'static str,
    /// A picture in a strip of the mixer.
    pub strip: &'static str,
}

impl Ground {
    pub const GREY: Self = Self {
        well: [(0.0, "#181818"), (0.45, "#101010"), (1.0, "#0a0a0a")],
        header: [(0.0, "#060606"), (1.0, "#0d0d0d")],
        floor: "#0a0a0a",
        panel: [(0.0, "#252525"), (0.5, "#1b1b1b"), (1.0, "#141414")],
        menu: [(0.0, "#282828"), (1.0, "#191919")],
        raised: [(0.0, "#2e2e2e"), (1.0, "#1e1e1e")],
        cap: [(0.06, "#282828"), (0.55, "#151515"), (1.0, "#0a0a0a")],
        hole: "#0a0a0a",
        strip: "#111111",
    };
}

/// The light that falls into a graph from above: how bright, along its radius.
const SKY: [(f64, f64); 3] = [(0.0, 0.055), (0.5, 0.015), (1.0, 0.0)];

/// The colour of an effect: its light, over its ground.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub ground: Ground,
    /// Every light: behind knobs, buttons, menus and meters.
    pub light: &'static str,
    /// The light nearly white: a small lit word, a thin ring, the line
    /// through its light.
    pub pale: &'static str,
}

/// How far down the header reaches in the middle.
fn header_edge(on: Screen) -> f64 {
    on.head + 5.0
}

/// The header's outline: its lower edge hangs down in the middle, `down`
/// further than the header's own.
fn header_shape(on: Screen, down: f64) -> String {
    let (w, bow) = (on.w, 13.0);
    let radius = w * w / (8.0 * bow);
    let side = header_edge(on) - bow + down;
    format!("M 0 0 L {w} 0 L {w} {side:.2} A {radius:.1} {radius:.1} 0 0 1 0 {side:.2} Z")
}

impl Theme {
    const fn of(light: &'static str, pale: &'static str) -> Self {
        Self {
            ground: Ground::GREY,
            light,
            pale,
        }
    }

    /// No colour of its own: the EQ, whose bands have theirs.
    pub const NEUTRAL: Self = Self::of("#bcbcbc", "#e8e8e8");
    /// The compressor.
    pub const YELLOW: Self = Self::of("#ffc928", "#fff0c2");
    /// Saturation.
    pub const RED: Self = Self::of("#ff4b3e", "#ffb9b0");
    /// Delay.
    pub const BLUE: Self = Self::of("#4aa8ff", "#a9d4ff");
    /// Reverb.
    pub const PURPLE: Self = Self::of("#a678ff", "#d9c6ff");
    /// Chorus and what else moves the sound.
    pub const CYAN: Self = Self::of("#2fdcec", "#aaf4fa");
}

const FAMILY: &str = "Instrument Sans";
const FONT: &[u8] = include_bytes!("../fonts/InstrumentSans.ttf");
/// The family's ascent, of its size.
const ASCENT: f64 = 0.97;
/// From a line's middle down to its baseline, of its size.
const BASELINE: f64 = 0.355;

/// The sweep of every knob.
const SWEEP: f64 = 270.0;

/// The document's font, carried in it.
pub fn carry_font(scene: &mut Scene) {
    let font = Asset::new("font/ttf", FONT.to_vec());
    scene.assets.insert(font.id.clone(), font);
}

/// What an effect is drawn for: how large, and how it is touched.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    pub w: f64,
    pub h: f64,
    /// The header's height, and the bottom bar's.
    pub head: f64,
    pub foot: f64,
    /// Played with fingers.
    pub touch: bool,
}

impl Screen {
    pub const DESK: Self = Self {
        w: 1040.0,
        h: 660.0,
        head: 48.0,
        foot: 36.0,
        touch: false,
    };
    pub const TABLET: Self = Self {
        w: 1180.0,
        h: 820.0,
        head: 56.0,
        foot: 48.0,
        touch: true,
    };
    /// A picture at the top of a phone's page (`eclipse_phone`), which has
    /// neither a header nor a bottom bar.
    pub const PHONE: Self = Self {
        w: 402.0,
        h: 240.0,
        head: 0.0,
        foot: 0.0,
        touch: true,
    };

    /// `desk`, or `touched` on a screen played with fingers.
    pub const fn pick(&self, desk: f64, touched: f64) -> f64 {
        if self.touch { touched } else { desk }
    }

    /// Where the bottom bar begins.
    pub const fn bottom(&self) -> f64 {
        self.h - self.foot
    }

    /// `x` from the right side of a desk's window, where the scales are.
    pub const fn side(&self, x: f64) -> f64 {
        self.w - x * self.pick(1.0, 1.08)
    }

    /// How much farther apart than a desk's the header's parts stand.
    pub const fn apart(&self) -> f64 {
        self.pick(1.0, 1.15)
    }
}

/// What is pressed or dragged is at least as large as a finger needs.
pub fn for_fingers(b: &mut Builder<'_>) {
    let small: Vec<(NodeId, f64, f64)> = b
        .controls
        .iter()
        .filter_map(|(id, control)| {
            let (w, h) = match control.kind {
                ControlKind::Button { .. } => (40.0, 36.0),
                ControlKind::Handle { .. } => (48.0, 48.0),
                _ => return None,
            };
            let n = b.scene.node(*id).filter(|n| n.fills.is_empty())?;
            let more = ((w - n.size.width).max(0.0) / 2.0, (h - n.size.height).max(0.0) / 2.0);
            (more != (0.0, 0.0)).then_some((*id, more.0, more.1))
        })
        .collect();
    for (id, x, y) in small {
        let Some(n) = b.scene.node_mut(id) else { continue };
        (n.transform.tx, n.transform.ty) = (n.transform.tx - x, n.transform.ty - y);
        (n.size.width, n.size.height) = (n.size.width + 2.0 * x, n.size.height + 2.0 * y);
        for child in n.children.clone() {
            if let Some(n) = b.scene.node_mut(child) {
                (n.transform.tx, n.transform.ty) = (n.transform.tx + x, n.transform.ty + y);
            }
        }
    }
}

/// A frame at `(x, y)` whose inside, `w × h`, is drawn `k` times as large.
pub fn enlarged(b: &mut Builder<'_>, parent: NodeId, (x, y, w, h): (f64, f64, f64, f64), k: f64) -> NodeId {
    let mut n = draw::frame("enlarged", x, y, w, h);
    (n.transform.a, n.transform.d) = (k, k);
    b.add(parent, n)
}

/// `hex` (`#rrggbb`) at `alpha`.
#[must_use]
pub fn at(hex: &str, alpha: f64) -> String {
    format!("{hex}{:02x}", (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

// ── colour by frequency ─────────────────────────────────────────────────

/// Colour is pitch: long waves warm, short waves cool.
#[must_use]
pub fn hue(hz: f64) -> String {
    let t = ((hz / 40.0).ln() / (14_000.0_f64 / 40.0).ln()).clamp(0.0, 1.0);
    oklch(0.79, 0.125 + 0.02 * (t * 3.1).sin(), 44.0 + 246.0 * t.powf(1.05))
}

fn oklch(l: f64, c: f64, h: f64) -> String {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let cube = |v: f64| v * v * v;
    let long = cube(l + 0.396_337_777_4 * a + 0.215_803_757_3 * b);
    let mid = cube(l - 0.105_561_345_8 * a - 0.063_854_172_8 * b);
    let short = cube(l - 0.089_484_177_5 * a - 1.291_485_548 * b);
    let linear = [
        4.076_741_662_1 * long - 3.307_711_591_3 * mid + 0.230_969_929_2 * short,
        -1.268_438_004_6 * long + 2.609_757_401_1 * mid - 0.341_319_396_5 * short,
        -0.004_196_086_3 * long - 0.703_418_614_7 * mid + 1.707_614_701 * short,
    ];
    let byte = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        let shown = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (shown * 255.0).round() as u8
    };
    format!("#{:02x}{:02x}{:02x}", byte(linear[0]), byte(linear[1]), byte(linear[2]))
}

/// The colours over a logarithmic span of frequencies, evenly spaced.
#[must_use]
pub fn hues(low: f64, high: f64) -> Vec<String> {
    (0..=24).map(|i| hue(low * (high / low).powf(f64::from(i) / 24.0))).collect()
}

// ── light ───────────────────────────────────────────────────────────────

/// How bright a line `width` wide and blurred by `blur` (its standard
/// deviation) is, `far` from its middle, of 1.
fn blurred(width: f64, blur: f64, far: f64) -> f64 {
    let k = blur * std::f64::consts::SQRT_2;
    0.5 * (erf((far + width / 2.0) / k) - erf((far - width / 2.0) / k))
}

fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    (1.0 - poly * (-x * x).exp()).copysign(x)
}

/// A blurred line as a stack of plain ones, widest first: how far each
/// reaches from the middle, and its opacity over those before it.
pub fn falloff(width: f64, blur: f64, strength: f64, step: f64) -> Vec<(f64, f64)> {
    let reach = width / 2.0 + 2.2 * blur;
    let count = (reach / step).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(count);
    let mut under = 0.0;
    for i in 0..count {
        let far = reach - i as f64 * step;
        let bright = (strength * blurred(width, blur, far - step / 2.0)).min(0.995);
        let alpha = 1.0 - (1.0 - bright) / (1.0 - under);
        if alpha > 0.002 {
            out.push((far, alpha));
            under = bright;
        }
    }
    out
}

/// The ends of an arc that is one ring of a blurred one: its light goes
/// `past` where the line ends (or stops short of it), and is round there.
fn soft_ends(b: &mut Builder<'_>, arc: NodeId, past: f64, blur: f64) {
    if let Some(n) = b.scene.node_mut(arc) {
        n.stroke.dash_offset = past;
        n.corner_radii = CornerRadii::uniform((past + 1.5 * blur).max(0.0));
    }
}

/// A soft dot: `radius` of full light blurred by `blur`, as a gradient.
pub fn soft_dot(name: &str, (cx, cy): (f64, f64), radius: f64, blur: f64, colour: &str, strength: f64) -> Node {
    let reach = radius + 2.4 * blur;
    let stops: Vec<(f64, String)> = (0..=10)
        .map(|i| {
            let u = f64::from(i) / 10.0;
            // A disc thins out faster than a line of its width.
            let round = (1.0 - (-(radius * radius) / (2.0 * blur * blur)).exp()) / blurred(2.0 * radius, blur, 0.0);
            let edge = blurred(2.0 * radius, blur, u * reach);
            let bright = if i == 10 {
                0.0
            } else {
                edge * (round + (1.0 - round) * u.min(1.0) * 0.3)
            };
            (u, at(colour, bright * strength * GLOW))
        })
        .collect();
    let stops: Vec<(f64, &str)> = stops.iter().map(|(u, c)| (*u, c.as_str())).collect();
    draw::circle(name, cx, cy, reach, draw::radial(&stops))
}

pub fn vertical(top: &str, bottom: &str) -> Paint {
    draw::linear(180.0, &[(0.0, top), (1.0, bottom)])
}

fn line(paint: Paint, weight: f64) -> Stroke {
    Stroke {
        paints: vec![paint],
        weight,
        cap: StrokeCap::Round,
        join: StrokeJoin::Round,
        align: StrokeAlign::Center,
        ..Stroke::default()
    }
}

pub fn outline(mut n: Node, paint: Paint, weight: f64) -> Node {
    n.fills.clear();
    n.stroke = line(paint, weight);
    n
}

pub fn round(mut n: Node, radius: f64) -> Node {
    n.corner_radii = CornerRadii::uniform(radius);
    n
}

/// A trace the size of its plot, its geometry the plot's.
pub fn trace(b: &mut Builder<'_>, parent: NodeId, (w, h): (f64, f64), fill: Option<Paint>, stroke: Option<(Paint, f64)>) -> NodeId {
    let mut n = Node::new(NodeKind::Vector, if fill.is_some() { "area" } else { "line" });
    n.size = frame::document::proto::Size { width: w, height: h };
    n.fills = fill.into_iter().collect();
    if let Some((paint, weight)) = stroke {
        n.stroke = line(paint, weight);
    }
    b.add(parent, n)
}

/// The light of a line through a plot: the traces of its glow, widest first.
pub fn lit_traces(
    b: &mut Builder<'_>,
    parent: NodeId,
    size: (f64, f64),
    (width, blur, strength): (f64, f64, f64),
    step: f64,
    paint: impl Fn(f64) -> Paint,
) -> Vec<NodeId> {
    falloff(width, blur, strength * GLOW, step)
        .into_iter()
        .map(|(far, alpha)| trace(b, parent, size, None, Some((paint(alpha), far * 2.0))))
        .collect()
}

/// The music itself in a graph, as grey as its ground: its body, and the
/// line over it.
pub fn heard() -> (Paint, Paint) {
    let body = draw::linear(180.0, &[(0.15, "#a6a6a64d"), (0.55, "#8c8c8c2b"), (1.0, "#6e6e6e0d")]);
    (body, draw::solid("#cccccc6b"))
}

// ── type ────────────────────────────────────────────────────────────────

/// Figures stand as far apart as the widest of them needs.
pub const FIGURES: f64 = 0.06;

/// How a line of text is set.
#[derive(Clone, Copy)]
pub struct Type<'a> {
    /// Letter spacing, of its size.
    pub track: f64,
    pub size: f64,
    pub weight: f64,
    pub colour: &'a str,
    pub align: TextAlign,
}

/// `text` with its middle at `(x, y)`: `x` is its left end, its centre or
/// its right end by its alignment, in a box `w` wide.
pub fn text(b: &mut Builder<'_>, parent: NodeId, name: &str, text: &str, (x, y): (f64, f64), w: f64, t: Type<'_>) -> NodeId {
    let left = match t.align {
        TextAlign::Center => x - w / 2.0,
        TextAlign::Right => x - w,
        _ => x,
    };
    let top = y + (BASELINE - ASCENT) * t.size - 1.0;
    let mut node = draw::text(
        name,
        text,
        left - if t.align == TextAlign::Left { 1.0 } else { 2.0 },
        top,
        w + 2.0,
        t.size,
        t.colour,
        t.align,
    );
    if let NodeKind::Text(data) = &mut node.kind {
        data.letter_spacing = t.track * t.size;
    }
    b.add(parent, draw::lettered(node, &Lettering::family(FAMILY).weight(t.weight)))
}

pub const fn set(size: f64, weight: f64, colour: &str, align: TextAlign) -> Type<'_> {
    Type {
        track: 0.0,
        size,
        weight,
        colour,
        align,
    }
}

// ── parts ───────────────────────────────────────────────────────────────

/// Where a knob's name and value stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// The value and its unit on the cap, the name under it.
    Cap,
    /// A small one: the value on the cap, the name under it.
    Small,
    /// A small one in a row: name and value beside it.
    Beside,
}

/// What a knob is.
pub struct Knob<'a> {
    pub form: Form,
    pub address: &'a str,
    pub name: &'a str,
    pub unit: &'a str,
    pub at: (f64, f64),
    pub radius: f64,
    pub format: ValueFormat,
}

/// What a meter spans: 0 dB down to `floor`, or as far as `zoom` says. The
/// last `cut` of its height is not shown (it ends above what is under it).
pub struct Span {
    pub floor: f64,
    pub zoom: Option<Zoom>,
    pub cut: f64,
}

/// The parts that are lit, or that light falls on.
impl Theme {
    /// A knob: a dark cap, and light leaking out from behind it up to the
    /// value. What takes the band's colour is given back.
    pub fn knob(&self, b: &mut Builder<'_>, parent: NodeId, k: &Knob<'_>) -> (NodeId, Vec<NodeId>) {
        let (cx, cy) = k.at;
        let (r, big) = (k.radius, k.radius > 24.0);
        let reach = r + 7.0;
        let c = reach;
        let mut tinted = Vec::new();
        let mut slots = Vec::new();
        let root = b.add(parent, draw::frame(k.name, cx - reach, cy - reach, reach * 2.0, reach * 2.0));
        let off = if big { 3.0 } else { 2.2 };

        let arc = |b: &mut Builder<'_>, name: &str, inner: f64, outer: f64, fill: Paint| {
            let mut n = draw::frame(name, c - outer, c - outer, outer * 2.0, outer * 2.0);
            n.fills = vec![fill];
            n.stroke = Stroke {
                paints: vec![draw::solid("#00000000")],
                weight: outer - inner,
                ..Stroke::default()
            };
            b.add(root, n)
        };
        // From dim where it starts to full at the value (`arc_sweeps`). Rings on
        // rings add up faster than one would, so a ring over others that are
        // `under` bright is that much fainter where they are dim.
        let sweep = |alpha: f64, under: f64| {
            let whole = 1.0 - (1.0 - alpha) * (1.0 - under);
            let stops = [0.0, 0.25, 0.5, 0.75, 1.0].map(|u| {
                let dim = 0.12 + 0.88 * u;
                (u, at(self.light, 1.0 - (1.0 - dim * whole) / (1.0 - dim * under)))
            });
            draw::conic(0.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())))
        };
        let glows: &[(f64, f64, f64)] = if big {
            &[(17.0, 4.0, 1.2), (7.0, 1.5, 0.6)]
        } else {
            &[(8.0, 2.0, 0.8), (4.0, 0.8, 0.5)]
        };
        for (width, blur, step) in glows {
            let mut under = 0.0;
            for (far, alpha) in falloff(*width, *blur, GLOW, *step) {
                let id = arc(b, "light", r - 2.0, r + 1.0 + far, sweep(alpha, under));
                under = 1.0 - (1.0 - alpha) * (1.0 - under);
                soft_ends(b, id, far - width / 2.0, *blur);
                slots.push((SlotRole::ValueArc, id));
                tinted.push(id);
            }
        }
        let track = draw::sector(c, c, r + off - 0.6, r + off + 0.6, -SWEEP / 2.0, SWEEP / 2.0);
        b.add(
            root,
            draw::path("track", 0.0, 0.0, reach * 2.0, reach * 2.0, track, draw::solid(&at(HAIR, 0.17))),
        );
        let core = arc(
            b,
            "core",
            r + off * 0.35 - if big { 1.5 } else { 1.1 },
            r + off * 0.35 + if big { 1.5 } else { 1.1 },
            sweep(1.0, 0.0),
        );
        slots.push((SlotRole::ValueArc, core));
        tinted.push(core);

        // The bead of light where the value is.
        let needle = b.add(root, draw::frame("bead", 0.0, 0.0, reach * 2.0, reach * 2.0));
        let top = (c, c - r - off * 0.5);
        let (dot, blur, bead) = if big { (9.0, 3.0, 3.6) } else { (4.5, 1.5, 2.3) };
        tinted.push(b.add(needle, soft_dot("halo", top, dot, blur, self.light, 0.95)));
        b.add(needle, draw::circle("bead", top.0, top.1, bead, draw::solid(WHITE)));
        slots.push((SlotRole::Needle, needle));

        let cap = draw::radial_at(0.4, 0.225, 0.85, &self.ground.cap);
        b.add(root, draw::circle("cap", c, c, r - 0.8, cap));
        let rim = draw::linear(180.0, &[(0.0, &at(RIM, 0.34)), (0.4, &at(RIM, 0.07)), (1.0, &at(RIM, 0.03))]);
        b.add(
            root,
            outline(draw::circle("rim", c, c, r - 1.4, draw::solid(self.ground.hole)), rim, 1.0),
        );

        if k.form == Form::Beside {
            let left = c + r + 13.0;
            text(
                b,
                root,
                "name",
                k.name,
                (left, c - 7.5),
                90.0,
                set(11.5, 450.0, DIM, TextAlign::Left),
            );
            let value = text(b, root, "value", "", (left, c + 7.5), 90.0, set(12.5, 550.0, TEXT, TextAlign::Left));
            slots.push((SlotRole::Value, value));
            let mut control = Control::new(ControlKind::Knob { sweep_degrees: SWEEP })
                .bound(Binding::param(k.address))
                .formatted(k.format.clone());
            control.arc_sweeps = true;
            let control = slots.into_iter().fold(control, |control, (role, id)| control.slot(role, id.0));
            b.controls.insert(root, control);
            return (root, tinted);
        }
        let small = k.form == Form::Small;
        let (size, weight, up) = match (small, k.unit.is_empty()) {
            (true, _) => (10.5, 600.0, 0.0),
            (false, true) => (r * 0.46, 550.0, 0.0),
            (false, false) => (r * 0.46, 550.0, r * 0.09),
        };
        let value = text(
            b,
            root,
            "value",
            "",
            (c, c - up),
            r * 2.0,
            Type {
                track: FIGURES,
                ..set(size, weight, if small { TEXT } else { BRIGHT }, TextAlign::Center)
            },
        );
        if small {
            text(
                b,
                root,
                "name",
                k.name,
                (c, c + r + 17.0),
                80.0,
                set(11.0, 450.0, DIM, TextAlign::Center),
            );
        } else {
            if !k.unit.is_empty() {
                let unit = text(
                    b,
                    root,
                    "unit",
                    k.unit,
                    (c, c + r * 0.42),
                    r * 2.0,
                    set((r * 0.27).max(10.0), 450.0, DIM, TextAlign::Center),
                );
                // One that prints its own unit may change it (Hz, kHz).
                if k.format.unit.is_none() {
                    slots.push((SlotRole::Unit, unit));
                }
            }
            let under = if r > 36.0 { 24.0 } else { 21.0 };
            text(
                b,
                root,
                "name",
                k.name,
                (c, c + r + under),
                120.0,
                set(13.0, 500.0, NAME, TextAlign::Center),
            );
        }
        let mut control = Control::new(ControlKind::Knob { sweep_degrees: SWEEP })
            .bound(Binding::param(k.address))
            .formatted(k.format.clone())
            .slot(SlotRole::Value, value.0);
        control.arc_sweeps = true;
        for (role, id) in slots {
            control = control.slot(role, id.0);
        }
        b.controls.insert(root, control);
        (root, tinted)
    }

    /// A knob there is nothing to turn at: its cap and name, faint.
    pub fn idle(&self, b: &mut Builder<'_>, parent: NodeId, k: &Knob<'_>) -> NodeId {
        let (root, _) = self.knob(b, parent, k);
        let control = b.controls.remove(&root).expect("a knob");
        let mut shown = Control::new(ControlKind::Readout)
            .bound(Binding::param(k.address))
            .formatted(k.format.clone());
        for slot in control.slots {
            match slot.role {
                SlotRole::Value | SlotRole::Unit => shown = shown.slot(slot.role, slot.node),
                _ => {
                    if let Some(n) = b.scene.node_mut(NodeId(slot.node)) {
                        n.visible = false;
                    }
                }
            }
        }
        b.controls.insert(root, shown);
        if let Some(n) = b.scene.node_mut(root) {
            n.opacity = 0.25;
        }
        root
    }

    /// Round a knob, what moves its value by itself: how far it may go, and a
    /// dot where it is now (`now`, a feed).
    pub fn moved(&self, b: &mut Builder<'_>, parent: NodeId, k: &Knob<'_>, by: &str, now: &str) -> Vec<NodeId> {
        let c = k.radius + 16.0;
        let root = b.add(parent, draw::frame("moved", k.at.0 - c, k.at.1 - c, c * 2.0, c * 2.0));
        let mut control = Control::new(ControlKind::Gauge {
            sweep_degrees: SWEEP,
            floor_db: 0.0,
            ceiling_db: 0.0,
        })
        .bound(Binding::param(k.address));
        control.moved = Some(Moved {
            by: Some(ParamAddr::new(by)),
            now: Some(EntryId::new(now)),
        });
        let mut tinted = Vec::new();
        let light = falloff(9.0, 2.0, 0.6 * GLOW, 0.8)
            .into_iter()
            .map(|(far, alpha)| (k.radius + 7.0, far, alpha, far - 4.5));
        for (middle, far, alpha, past) in light.chain([(k.radius + 8.5, 1.5, 0.5, 0.0)]) {
            let outer = middle + far;
            let mut n = draw::frame("reach", c - outer, c - outer, outer * 2.0, outer * 2.0);
            n.fills = vec![draw::solid(&at(self.light, alpha))];
            n.stroke = Stroke {
                paints: vec![draw::solid("#00000000")],
                weight: far * 2.0,
                ..Stroke::default()
            };
            let arc = b.add(root, n);
            soft_ends(b, arc, past, if past == 0.0 { 0.0 } else { 2.0 });
            control = control.slot(SlotRole::ModArc, arc.0);
            tinted.push(arc);
        }
        let needle = b.add(root, draw::frame("now", 0.0, 0.0, c * 2.0, c * 2.0));
        b.add(needle, draw::circle("dot", c, c - k.radius - 8.5, 3.0, draw::solid(WHITE)));
        b.controls.insert(root, control.slot(SlotRole::ModNeedle, needle.0));
        tinted
    }

    /// The raised body of a button, `w × h`, in its frame.
    pub fn raised(&self, b: &mut Builder<'_>, root: NodeId, (w, h): (f64, f64)) {
        let radius = (h / 2.0).min(16.0);
        b.add(
            root,
            round(draw::rect("body", 0.0, 0.0, w, h, draw::linear(180.0, &self.ground.raised)), radius),
        );
        let edge = round(draw::frame("rim", 0.5, 0.5, w - 1.0, h - 1.0), radius - 0.5);
        b.add(root, outline(edge, vertical(&at(RIM, 0.3), &at(RIM, 0.06)), 1.0));
    }

    /// A tall slim fader with a ring for a thumb; what takes the band's colour.
    /// `heard` is the level it is held against, and its lowest and highest, dB;
    /// its value stands `k` times as far under it as on a desk.
    pub fn fader(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        name: &str,
        address: &str,
        (x, y, h, k): (f64, f64, f64, f64),
        heard: Option<(&str, f64, f64)>,
    ) -> (NodeId, Vec<NodeId>) {
        let w = 30.0;
        let mut tinted = Vec::new();
        let track = round(
            draw::rect("track", x - 2.5, y - 2.5, 5.0, h + 5.0, draw::solid(&at(HAIR, 0.17))),
            2.5,
        );
        b.add(parent, track);
        if let Some((stream, floor_db, ceiling_db)) = heard {
            let lane = b.add(parent, draw::frame("heard", x - w / 2.0, y, w, h));
            let kind = ControlKind::Gauge {
                sweep_degrees: 0.0,
                floor_db,
                ceiling_db,
            };
            let mut level = Control::new(kind).bound(Binding::stream(stream));
            let bars = falloff(6.0, 2.0, 0.7 * GLOW, 0.8).into_iter().chain([(1.5, 0.9)]);
            for (far, alpha) in bars {
                let bar = b.add(
                    lane,
                    round(
                        draw::rect("bar", w / 2.0 - far, 0.0, far * 2.0, h, draw::solid(&at(self.light, alpha))),
                        far,
                    ),
                );
                level = level.slot(SlotRole::Fill, bar.0);
                tinted.push(bar);
            }
            b.controls.insert(lane, level);
        }
        let root = b.add(parent, draw::frame(name, x - w / 2.0, y - 8.0, w, h + 16.0));
        let thumb = b.add(root, draw::frame("thumb", 0.0, 0.0, w, 16.0));
        let halo = b.add(thumb, soft_dot("halo", (w / 2.0, 8.0), 9.0, 2.0, self.light, 0.9));
        b.add(thumb, draw::circle("ring", w / 2.0, 8.0, 7.8, draw::solid(WHITE)));
        b.add(thumb, draw::circle("hole", w / 2.0, 8.0, 6.2, draw::solid(self.ground.hole)));
        let value = text(
            b,
            root,
            "value",
            "",
            (w / 2.0 + 1.0, 8.0 + h + 19.0 * k),
            60.0,
            Type {
                track: FIGURES,
                ..set(11.5, 550.0, TEXT, TextAlign::Center)
            },
        );
        let control = Control::new(ControlKind::Fader {
            orientation: Orientation::Vertical,
        })
        .bound(Binding::param(address))
        .formatted(number(1, true))
        .slot(SlotRole::Thumb, thumb.0)
        .slot(SlotRole::Value, value.0);
        b.controls.insert(root, control);
        tinted.push(halo);
        (root, tinted)
    }

    /// One channel of a level meter, grey as all of the music is, 4 wide, its middle at `x`, 0 dB at `y`.
    pub fn level(&self, b: &mut Builder<'_>, parent: NodeId, stream: &str, channel: u8, at_: (f64, f64, f64), span: &Span) {
        let colours = [(0.0, WHITE), (0.12, "#e2e2e2"), (0.45, "#b0b0b0"), (1.0, "#4c4c4c")];
        let gauge = ControlKind::Gauge {
            sweep_degrees: 0.0,
            floor_db: span.floor,
            ceiling_db: 0.0,
        };
        bar(b, parent, "level", (stream, Some(channel)), at_, span, (gauge, false), &colours);
    }

    /// One channel of what the effect adds to the music, as [`Self::level`]
    /// in its own light.
    pub fn added(&self, b: &mut Builder<'_>, parent: NodeId, stream: &str, channel: u8, at_: (f64, f64, f64), span: &Span) {
        let colours = [(0.0, self.pale), (0.3, self.light), (1.0, self.light)];
        let gauge = ControlKind::Gauge {
            sweep_degrees: 0.0,
            floor_db: span.floor,
            ceiling_db: 0.0,
        };
        bar(b, parent, "added", (stream, Some(channel)), at_, span, (gauge, false), &colours);
    }

    /// What is taken away: a meter that hangs from 0 dB.
    pub fn reduction(&self, b: &mut Builder<'_>, parent: NodeId, stream: &str, at_: (f64, f64, f64), span: &Span) {
        let colours = [(0.0, self.light), (1.0, self.light)];
        let gauge = ControlKind::Gauge {
            sweep_degrees: 0.0,
            floor_db: 0.0,
            ceiling_db: span.floor,
        };
        bar(b, parent, "reduction", (stream, None), at_, span, (gauge, true), &colours);
    }

    /// Draw a handle in `parent` (`size × size`), its light in `colour`.
    pub fn handle(&self, b: &mut Builder<'_>, parent: NodeId, on: Screen, size: f64, number: &str, colour: &str) -> Handle {
        let c = size / 2.0;
        let k = on.pick(1.0, 1.45);
        let mut tinted = Vec::new();
        let mut eclipse = |b: &mut Builder<'_>, name: &str, r: f64, (dot, blur, strength): (f64, f64, f64), pen: f64, numbered: bool| {
            let group = b.add(parent, draw::frame(name, 0.0, 0.0, size, size));
            tinted.push(b.add(group, soft_dot("halo", (c, c), dot, blur, colour, strength)));
            tinted.push(b.add(group, draw::circle("ring", c, c, r + pen / 2.0, draw::solid(colour))));
            b.add(group, draw::circle("disc", c, c, r - pen / 2.0, draw::solid(self.ground.hole)));
            // The bright upper limb.
            let limb = draw::sector(c, c, r - pen / 2.0, r + pen / 2.0, -45.0, 36.0);
            b.add(
                group,
                draw::path(
                    "limb",
                    0.0,
                    0.0,
                    size,
                    size,
                    limb,
                    draw::solid(&at(WHITE, if numbered { 1.0 } else { 0.75 })),
                ),
            );
            if numbered || NUMBERED {
                let s = if numbered { on.pick(11.0, 15.0) } else { on.pick(9.5, 13.0) };
                text(b, group, "number", number, (c, c), size, set(s, 600.0, WHITE, TextAlign::Center));
            }
            group
        };
        let rest = eclipse(b, "at rest", 7.5 * k, (7.5 * k + 3.0, 2.25, 0.55), 1.7, false);
        let picked = eclipse(b, "picked", 9.5 * k, (9.5 * k + 6.0, 3.5, 0.95), 2.2, true);
        Handle { picked, rest, tinted }
    }

    /// The block's power switch: its sign, with the light behind it while on.
    pub fn power(&self, b: &mut Builder<'_>, parent: NodeId, address: &str, (x, y, w, h): (f64, f64, f64, f64)) -> (NodeId, NodeId) {
        let root = b.add(parent, draw::frame("Power", x, y, w, h));
        let (cx, cy) = (w / 2.0, h / 2.0);
        let sign = |b: &mut Builder<'_>, into: NodeId, colour: &str| {
            let ((x0, y0), (x1, y1)) = (draw::polar(cx, cy, 6.2, 39.6), draw::polar(cx, cy, 6.2, -39.6));
            let d = format!(
                "M {x0:.2} {y0:.2} A 6.2 6.2 0 1 1 {x1:.2} {y1:.2} M {cx} {:.2} L {cx} {:.2}",
                cy - 7.0,
                cy - 2.2
            );
            b.add(
                into,
                outline(
                    draw::path("sign", 0.0, 0.0, w, h, d, draw::solid(colour)),
                    draw::solid(colour),
                    1.35,
                ),
            );
        };
        let off = b.add(root, draw::frame("off", 0.0, 0.0, w, h));
        sign(b, off, DIM);
        let on = b.add(root, draw::frame("on", 0.0, 0.0, w, h));
        let light = b.add(on, soft_dot("light", (cx, cy), 8.0, 3.5, self.light, 0.6));
        sign(b, on, WHITE);
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Toggle })
            .bound(Binding::param(address))
            .slot(SlotRole::On, on.0)
            .slot(SlotRole::Off, off.0);
        b.controls.insert(root, control);
        (root, light)
    }

    /// Everything under `root` that is drawn in the theme's light takes the
    /// colour of `ramp` that option `address` picks, but what is under `but`
    /// or follows something else already. In a repeated thing, `root` is
    /// that thing.
    pub fn follow(&self, b: &mut Builder<'_>, root: NodeId, address: &str, ramp: &[&str], but: &[NodeId]) {
        let own = draw::hex(self.light);
        let ours = |c: &Color| (c.r, c.g, c.b) == (own.r, own.g, own.b);
        let lit = |paint: &Paint| match &paint.kind {
            PaintKind::Solid { color } => ours(color),
            PaintKind::LinearGradient { stops, .. }
            | PaintKind::RadialGradient { stops, .. }
            | PaintKind::AngularGradient { stops, .. } => stops.iter().any(|stop| ours(&stop.color)),
            _ => false,
        };
        let follows: HashSet<_> = (b.controls.values())
            .flat_map(|c| c.slots_of(SlotRole::Tint).collect::<Vec<_>>())
            .collect();
        // In the tree's order: the ids are only made steady at the end.
        let mut found = Vec::new();
        let mut left = vec![root];
        while let Some(id) = left.pop() {
            let Some(n) = b.scene.node(id).filter(|_| !but.contains(&id)) else {
                continue;
            };
            left.extend(&n.children);
            if !follows.contains(&id.0) && n.fills.iter().chain(&n.stroke.paints).any(lit) {
                found.push(id);
            }
        }
        let mut colour = Control::new(ControlKind::Readout).bound(Binding::param(address));
        for id in found {
            colour = colour.slot(SlotRole::Tint, id.0);
        }
        colour.tint = ramp.iter().map(ToString::to_string).collect();
        colour.tint_shades = true;
        let holder = b.add(root, draw::frame("colour", 0.0, 0.0, 1.0, 1.0));
        b.controls.insert(holder, colour);
    }

    /// The ground of a graph from `head` to `foot`: night, a little light
    /// falling in from above.
    pub fn well(&self, b: &mut Builder<'_>, root: NodeId, (w, head, foot): (f64, f64, f64)) {
        let night = draw::linear(180.0, &self.ground.well);
        b.add(root, draw::rect("well", 0.0, head - 14.0, w, foot - head + 14.0, night));
        let sky = draw::radial(
            &SKY.map(|(u, alpha)| (u, at(WHITE, alpha)))
                .each_ref()
                .map(|(u, c)| (*u, c.as_str())),
        );
        b.add(root, draw::circle("sky", w / 2.0, head - 40.0, w * 0.52, sky));
    }

    /// The colour of [`Self::well`] at a point: its ground with the light on it.
    pub fn ground_at(&self, (w, head, foot): (f64, f64, f64), (x, y): (f64, f64)) -> String {
        let along = |stops: &[(f64, f64)], u: f64| {
            let i = stops.iter().rposition(|(at, _)| *at <= u).unwrap_or(0).min(stops.len() - 2);
            let ((u0, a), (u1, b)) = (stops[i], stops[i + 1]);
            a + (b - a) * ((u - u0) / (u1 - u0)).clamp(0.0, 1.0)
        };
        let down = (y - head + 14.0) / (foot - head + 14.0);
        let light = along(&SKY, (x - w / 2.0).hypot(y - head + 40.0) / (w * 0.52));
        let part = |i: usize| {
            let byte = |hex: &str| u8::from_str_radix(&hex[i..i + 2], 16).map_or(0.0, f64::from);
            let ground = along(&self.ground.well.map(|(u, hex)| (u, byte(hex))), down);
            (ground + (255.0 - ground) * light).round() as u8
        };
        format!("#{:02x}{:02x}{:02x}", part(1), part(3), part(5))
    }

    /// The header: its lower edge is a horizon with the light behind it. On it
    /// the block's power (`power_at`) and its name.
    pub fn header(&self, b: &mut Builder<'_>, parent: NodeId, on: Screen, title: &str, power_at: &str) -> NodeId {
        self.horizon(b, parent, on);
        self.header_bar(b, parent, on, title, power_at)
    }

    /// The light behind the header's lower edge, for a header whose light
    /// isn't always the same: draw it under [`Self::header_bar`].
    pub fn horizon(&self, b: &mut Builder<'_>, parent: NodeId, on: Screen) {
        let (w, edge) = (on.w, header_edge(on));
        let along = |stops: [(f64, String); 5]| draw::linear(90.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())));
        let light = |alpha: f64| {
            let side = at(self.light, 0.4 * alpha);
            let none = at(self.light, 0.0);
            along([
                (0.0, none.clone()),
                (0.28, side.clone()),
                (0.5, at(self.light, alpha)),
                (0.72, side),
                (1.0, none),
            ])
        };
        // Its middle is white hot, whatever its colour.
        let hot = |alpha: f64| {
            let (none, some) = (at(WHITE, 0.0), at(WHITE, 0.3 * alpha));
            along([
                (0.24, none.clone()),
                (0.4, some.clone()),
                (0.5, at(WHITE, 0.95 * alpha)),
                (0.6, some),
                (0.76, none),
            ])
        };
        let mut lit = |far: f64, alpha: f64| {
            for paint in [light(alpha), hot(alpha)] {
                b.add(parent, draw::path("light", 0.0, 0.0, w, edge + far, header_shape(on, far), paint));
            }
        };
        for (width, blur, strength, step) in [(10.0, 5.5, 0.55, 1.6), (3.0, 1.25, 0.7, 0.6)] {
            for (far, alpha) in falloff(width, blur, strength * GLOW, step) {
                lit(far, alpha);
            }
        }
        lit(0.6, 0.95);
    }

    /// [`Self::header`] without its light.
    pub fn header_bar(&self, b: &mut Builder<'_>, parent: NodeId, on: Screen, title: &str, power_at: &str) -> NodeId {
        let (w, h, edge) = (on.w, on.head, header_edge(on));
        // Switched off, all but the header, the bottom bar and what floats is in the shade.
        let shade = b.add(
            parent,
            draw::rect("off", 0.0, 0.0, w, on.h, draw::solid(&at(self.ground.floor, 0.55))),
        );
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(Condition::on(power_at).negated());
        b.controls.insert(shade, shown);
        let bar = b.add(
            parent,
            draw::path(
                "header",
                0.0,
                0.0,
                w,
                edge,
                header_shape(on, -0.5),
                draw::linear(180.0, &self.ground.header),
            ),
        );
        text(
            b,
            parent,
            "title",
            title,
            (54.0 * on.apart(), h / 2.0),
            160.0,
            Type {
                track: if title == "EQ" { EQ_TRACK } else { -0.015 },
                ..set(19.0, 600.0, BRIGHT, TextAlign::Left)
            },
        );
        let k = on.apart();
        self.power(b, parent, power_at, (14.0, h / 2.0 - 15.0 * k, 32.0 * k, 30.0 * k));
        bar
    }

    /// The bottom bar.
    pub fn footer(&self, b: &mut Builder<'_>, parent: NodeId, on: Screen) -> NodeId {
        let (y, w, h) = (on.bottom(), on.w, on.foot);
        let mut bar = draw::frame("bottom bar", 0.0, y, w, h);
        bar.fills = vec![draw::solid(self.ground.floor)];
        let bar = b.add(parent, bar);
        b.add(bar, draw::rect("rule", 0.0, 0.0, w, 1.0, draw::solid(&at(HAIR, 0.1))));
        bar
    }

    /// A floating panel, `w × h`: its shadow, its body, and the light along its
    /// upper edge that falls into it, `k` times as wide as a desk's.
    pub fn panel(&self, b: &mut Builder<'_>, parent: NodeId, name: &str, (w, h): (f64, f64), k: f64) -> Panel {
        // The band's bar is nearly a pill; what is taller is a sheet.
        let radius = if h < 200.0 { 46.0 * k } else { 26.0 };
        let root = b.add(parent, draw::frame(name, 0.0, 0.0, w, h));
        for i in 0..8 {
            let by = 30.0 - f64::from(i) * 4.0;
            let shadow = draw::rect("shadow", -by, 14.0 - by, w + 2.0 * by, h + 2.0 * by, draw::solid("#0000001c"));
            b.add(root, round(shadow, radius + by));
        }
        let mut body = round(draw::frame("body", 0.0, 0.0, w, h), radius);
        body.fills = vec![draw::linear(180.0, &self.ground.panel)];
        body.clips_content = true;
        let body = b.add(root, body);
        // As wide as the panel, so that its light can go all along it.
        let falls = [
            (0.0, at(self.light, 0.42 * GLOW)),
            (0.35, at(self.light, 0.15 * GLOW)),
            (1.0, at(self.light, 0.0)),
        ];
        let falls = draw::radial_at(0.5, 0.5, 240.0 * k / w, &falls.each_ref().map(|(u, c)| (*u, c.as_str())));
        let deep = w * 0.26;
        let spill = b.add(body, draw::rect("spill", 0.0, -deep / 2.0, w, deep, falls));
        let rim = round(draw::frame("rim", 0.5, 0.5, w - 1.0, h - 1.0), radius - 0.5);
        b.add(root, outline(rim, draw::solid(&at(HAIR, 0.13)), 1.0));

        // Only the upper edge is lit: it is cut under the corners.
        let mut upper = draw::frame("edge", -20.0, -20.0, w + 40.0, 28.0 + radius);
        upper.clips_content = true;
        let upper = b.add(root, upper);
        let u = |at: f64| 0.5 + (at - 0.5) * 420.0 * k / w;
        let ring = |paint: Paint, weight: f64| outline(round(draw::frame("light", 20.0, 20.0, w, h), radius), paint, weight);
        let along = |alpha: f64| {
            let (none, full) = (at(self.light, 0.0), at(self.light, 0.9 * alpha));
            draw::linear(
                90.0,
                // Said to both ends: a window fills up what is before the
                // first with something else.
                &[
                    (0.0, &none),
                    (u(0.0), &none),
                    (u(0.42), &full),
                    (0.5, &at(self.light, alpha)),
                    (u(0.58), &full),
                    (u(1.0), &none),
                    (1.0, &none),
                ],
            )
        };
        // Its middle is white hot, whatever the band's colour.
        let hot = |alpha: f64| {
            let none = at(WHITE, 0.0);
            draw::linear(
                90.0,
                &[
                    (0.0, &none),
                    (u(0.42), &none),
                    (0.5, &at(WHITE, alpha)),
                    (u(0.58), &none),
                    (1.0, &none),
                ],
            )
        };
        let (mut tinted, mut light) = (vec![spill], vec![spill]);
        let lines = falloff(4.0, 2.5, GLOW, 0.8)
            .into_iter()
            .map(|(far, alpha)| (far * 2.0, alpha))
            .chain([(1.5, 1.0)]);
        for (weight, alpha) in lines {
            let line = b.add(upper, ring(along(alpha), weight));
            tinted.push(line);
            light.push(line);
            light.push(b.add(upper, ring(hot(alpha), weight)));
        }
        Panel { root, tinted, light }
    }
}

/// A bar of light in its track; `hangs` turns it upside down.
#[allow(clippy::too_many_arguments, reason = "a bar is its place, its scale and its light")]
fn bar(
    b: &mut Builder<'_>,
    parent: NodeId,
    name: &str,
    (stream, channel): (&str, Option<u8>),
    (x, y, h): (f64, f64, f64),
    span: &Span,
    (kind, hangs): (ControlKind, bool),
    colours: &[(f64, &str)],
) {
    let (wide, shown) = (40.0, h - span.cut);
    let mut window = draw::frame(name, x - wide / 2.0, y - 8.0, wide, shown + 8.0);
    window.clips_content = true;
    let window = b.add(parent, window);
    b.add(
        window,
        round(
            draw::rect("track", wide / 2.0 - 2.0, 8.0, 4.0, shown, draw::solid(&at(HAIR, 0.13))),
            2.0,
        ),
    );
    let mut root = draw::frame(name, 0.0, 8.0, wide, h);
    if hangs {
        (root.transform.d, root.transform.ty) = (-1.0, 8.0 + h);
    }
    let root = b.add(window, root);
    let ramp = |alpha: f64| {
        let stops: Vec<(f64, String)> = colours.iter().map(|(u, c)| (*u, at(c, alpha))).collect();
        draw::linear(180.0, &stops.iter().map(|(u, c)| (*u, c.as_str())).collect::<Vec<_>>())
    };
    let mut control = Control::new(kind);
    let mut binding = Binding::stream(stream);
    if let Source::Stream { channel: of, .. } = &mut binding.source {
        *of = channel;
    }
    control.binding = Some(binding);
    control.zoom.clone_from(&span.zoom);
    for (far, alpha) in falloff(5.0, 2.5, 0.6 * GLOW, 1.1) {
        let glow = b.add(
            root,
            round(draw::rect("light", wide / 2.0 - far, 0.0, far * 2.0, h, ramp(alpha)), far),
        );
        control = control.slot(SlotRole::Uncovered, glow.0);
    }
    let lit = b.add(root, round(draw::rect("bar", wide / 2.0 - 2.0, 0.0, 4.0, h, ramp(1.0)), 2.0));
    let peak = b.add(root, draw::rect("peak", wide / 2.0 - 3.0, 0.0, 6.0, 1.5, draw::solid(colours[0].1)));
    control = control.slot(SlotRole::Uncovered, lit.0).slot(SlotRole::PeakHold, peak.0);
    b.controls.insert(root, control);
}

/// The furthest reading of `stream`, held a while, with its middle at `at_`:
/// silence as "−∞", and one over 0 dB with its plus, in the warning colour.
pub fn peak(b: &mut Builder<'_>, parent: NodeId, stream: &str, (x, y): (f64, f64), colour: &str, lowest: bool) {
    let root = b.add(parent, draw::frame("peak", x - 20.0, y - 8.0, 40.0, 16.0));
    let value = text(
        b,
        root,
        "value",
        "",
        (20.0, 8.0),
        40.0,
        Type {
            track: FIGURES,
            ..set(11.0, 450.0, colour, TextAlign::Center)
        },
    );
    let mut says = number(1, false);
    if !lowest {
        says = number(1, true).mark(SILENT_DB, "−∞");
        let colors = vec![colour.to_owned(), WARNING.to_owned()];
        let over = format!("or(param({}),0)", effect_face::host::over(stream));
        push(b, value, Motion::new(Target::Fill { colors }).input(over));
    }
    let mut control = Control::new(ControlKind::Readout)
        .bound(Binding::stream(stream))
        .formatted(says)
        .slot(SlotRole::Value, value.0);
    control.hold = Some(Hold {
        hold_ms: 3000.0,
        fall: 24.0,
        lowest,
    });
    b.controls.insert(root, control);
}

/// Everything `tinted` takes the colour of the frequency at `address`.
pub fn takes_colour(b: &mut Builder<'_>, shell: NodeId, address: &str, tinted: Vec<NodeId>) {
    let mut colour = Control::new(ControlKind::Readout).bound(Binding::param(address));
    for id in tinted {
        colour = colour.slot(SlotRole::Tint, id.0);
    }
    colour.tint = hues(20.0, 24_000.0);
    colour.tint_shades = true;
    let holder = b.add(shell, draw::frame("band colour", 0.0, 0.0, 1.0, 1.0));
    b.controls.insert(holder, colour);
}

/// Something in the bottom bar: its name, dim, then its value, which is
/// dragged, or picked from the menu it opens.
#[allow(clippy::too_many_arguments, reason = "an item is its place, its value and what it opens")]
pub fn footer_item(
    b: &mut Builder<'_>,
    bar: NodeId,
    on: Screen,
    name: &str,
    address: &str,
    (x, w): (f64, f64),
    opens: Option<NodeId>,
    format: Option<ValueFormat>,
) -> NodeId {
    let root = b.add(bar, draw::frame(name, x, 4.0, w, on.foot - 8.0));
    let (size, mid) = (on.pick(12.0, 13.5), on.foot / 2.0 - 4.0);
    let named = width(name, size);
    text(
        b,
        root,
        "name",
        name,
        (9.0, mid),
        named + 4.0,
        set(size, 450.0, DIM, TextAlign::Left),
    );
    let value = text(
        b,
        root,
        "value",
        "",
        (9.0 + named + 7.0, mid),
        w - named - 20.0,
        set(size, 500.0, TEXT, TextAlign::Left),
    );
    let mut control = match opens {
        Some(_) => Control::new(ControlKind::Button { mode: ButtonMode::Cycle }),
        None => Control::new(ControlKind::Fader {
            orientation: Orientation::Horizontal,
        }),
    }
    .bound(Binding::param(address))
    .slot(SlotRole::Value, value.0);
    control.format = format;
    if let Some(menu) = opens {
        let mark = crate::eclipse_menu::mark(b, root, (9.0 + named + 7.0 + 10.0, mid), DIM);
        control = control.slot(SlotRole::After, mark.0).interacting(Interact {
            opens: Some(menu.0),
            ..Interact::default()
        });
    }
    b.controls.insert(root, control);
    root
}

/// The two letters stand close together, as the font's own pairs have them.
const EQ_TRACK: f64 = -0.08;

/// How far a header's title goes from its left end.
#[must_use]
pub fn titled(title: &str) -> f64 {
    width(title, 19.0) + if title == "EQ" { 2.0 * EQ_TRACK * 19.0 } else { 0.0 }
}

/// The font's advances from a space on, at weight 500, in thousandths of its
/// size (`fonts/cut.py` prints them).
const ADVANCES: [u16; 95] = [
    287, 284, 417, 721, 623, 786, 761, 244, 423, 423, 419, 600, 265, 499, 265, 444, 600, 600, 600, 600, 600, 600, 600, 600, 600, 600, 265,
    265, 538, 538, 538, 574, 860, 731, 640, 744, 753, 634, 598, 764, 731, 254, 441, 702, 589, 902, 731, 790, 661, 796, 660, 623, 656, 708,
    731, 1088, 697, 688, 627, 423, 444, 423, 538, 446, 354, 546, 613, 543, 613, 567, 362, 613, 606, 250, 250, 546, 250, 931, 606, 591, 613,
    613, 383, 483, 392, 596, 530, 783, 569, 530, 505, 423, 238, 423, 538,
];

/// How wide `words` are set at `size`.
#[must_use]
pub fn width(words: &str, size: f64) -> f64 {
    let of = |c: char| (c as usize).checked_sub(0x20).and_then(|i| ADVANCES.get(i)).copied().unwrap_or(600);
    words.chars().map(|c| f64::from(of(c))).sum::<f64>() * size / 1000.0
}

/// The floating panel's shell.
pub struct Panel {
    pub root: NodeId,
    /// What takes the band's colour.
    pub tinted: Vec<NodeId>,
    /// The light, whose middle can stand where what the panel is for is.
    pub light: Vec<NodeId>,
}

/// A number of a value with a name elsewhere: with no unit, and the minus
/// sign as wide as the plus.
#[must_use]
pub fn number(decimals: u8, sign: bool) -> ValueFormat {
    ValueFormat {
        unit: Some(String::new()),
        sign,
        minus: true,
        ..ValueFormat::decimals(decimals)
    }
}

/// A thin upright divider that fades at both ends.
pub fn divider(b: &mut Builder<'_>, parent: NodeId, (x, y, h): (f64, f64, f64)) {
    let faint = at(HAIR, 0.0);
    let paint = draw::linear(180.0, &[(0.0, &faint), (0.5, &at(HAIR, 0.17)), (1.0, &faint)]);
    b.add(parent, draw::rect("divider", x, y, 1.0, h, paint));
}

/// A handle's parts in a box `size` wide: a small eclipse, the picked one's
/// larger with its number.
pub struct Handle {
    pub picked: NodeId,
    pub rest: NodeId,
    pub tinted: Vec<NodeId>,
}

/// A handle at rest is faint while its band is off (`on`, a switch).
pub fn asleep(b: &mut Builder<'_>, handle: &Handle, on: &str) {
    if let Some(n) = b.scene.node_mut(handle.rest) {
        n.motion.push(Motion {
            from: 0.35,
            ..Motion::new(Target::Opacity).input(format!("norm({on})"))
        });
    }
}

/// The handle `handle` draws in `grip`, faint at rest while `nothing` holds
/// and `always` doesn't: while its item changes nothing. It is drawn for
/// each, one of them shown: with a motion it would count as moving, and be
/// drawn again with every reading.
pub fn quiet(
    b: &mut Builder<'_>,
    grip: NodeId,
    nothing: Condition,
    always: Condition,
    handle: impl Fn(&mut Builder<'_>, NodeId) -> Handle,
) -> Handle {
    let only = |b: &mut Builder<'_>, node: NodeId, when: Condition| {
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(when);
        b.controls.insert(node, shown);
    };
    let size = b.scene.node(grip).map_or((0.0, 0.0), |n| (n.size.width, n.size.height));
    let holder = |b: &mut Builder<'_>, parent: NodeId| b.add(parent, draw::frame("drawn", 0.0, 0.0, size.0, size.1));
    let idle = holder(b, grip);
    only(b, idle, nothing.clone());
    for (when, opacity) in [(always.clone().negated(), 0.26), (always, 1.0)] {
        let own = holder(b, idle);
        only(b, own, when);
        let drawn = handle(b, own);
        for (node, opacity, visible) in [(drawn.rest, opacity, true), (drawn.picked, 1.0, false)] {
            if let Some(n) = b.scene.node_mut(node) {
                (n.opacity, n.visible) = (opacity, visible);
            }
        }
    }
    let drawn = handle(b, grip);
    only(b, drawn.rest, nothing.negated());
    drawn
}
