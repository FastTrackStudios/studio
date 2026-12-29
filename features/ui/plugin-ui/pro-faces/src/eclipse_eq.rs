//! The EQ in Eclipse: the whole window is the graph, a light under every
//! band, and the picked band's controls in a panel that floats over it.

use effect_face::named;
use frame::document::proto::{NodeId, Paint, Size, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{
    AddRule, Assign, Axis, Binding, Chord, Command, Condition, Control, ControlKind, CurveInput, CurveRef, DragMode, DragRule, HandleAxis,
    Interact, ParamAddr, Placement, PlotRange, PlotStyle, Share, Show, SlotRole, Uses, WheelRule, Zoom,
};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Taper, Unit};

use crate::eclipse::{self, Form, Knob, Screen, Theme, Type, at, number};
use crate::eclipse_menu::{self as menus, Above, Face, Icon, Row};
use crate::kit::Sheet;
use crate::kit::{contract, table};
use crate::{Drawn, Pro};

mod regions;

/// Neutral: only the bands are coloured.
pub(crate) const LOOK: Theme = Theme::NEUTRAL;

const NS: &str = "eq";
const POWER: &str = "eq/on";
/// Which drawer is open.
const DRAWER: &str = "eq/drawer";

/// Where the graph's parts are on one screen.
#[derive(Clone, Copy)]
struct Graph {
    on: Screen,
    w: f64,
    head: f64,
    bottom: f64,
    /// The plot ends here; the scales and the meter stand right of it.
    right: f64,
    /// 0 dB, and the height of the whole range over it.
    zero: f64,
    tall: f64,
    /// The analyser's 0 dB.
    loud: f64,
    /// How large the band's panel is beside a desk's, and what a drawer is.
    k: f64,
    drawers: f64,
}

impl Graph {
    fn new(on: Screen) -> Self {
        let (head, bottom) = (on.head, on.bottom());
        let zero = head + (bottom - head) * 0.375;
        Self {
            on,
            w: on.w,
            head,
            bottom,
            right: on.side(118.0),
            zero,
            tall: zero - head - 34.0,
            loud: head + 16.0,
            k: on.pick(1.0, 1.22 * 1.08),
            drawers: on.pick(1.0, 1.2),
        }
    }

    /// The lower edge of the band's panel.
    fn dock(&self) -> f64 {
        self.bottom - self.on.pick(32.0, 32.0 * 1.22)
    }
}

const LOW: f64 = 14.0;
const HIGH: f64 = 23_500.0;
const RANGES: [f64; 6] = [3.0, 6.0, 12.0, 18.0, 24.0, 30.0];
const SLOPES: &[&str] = &[
    "0 dB/oct",
    "6 dB/oct",
    "12 dB/oct",
    "18 dB/oct",
    "24 dB/oct",
    "30 dB/oct",
    "36 dB/oct",
    "48 dB/oct",
    "72 dB/oct",
    "96 dB/oct",
    "Brickwall",
];
/// The shapes the graph draws; those with no gain, and the cuts.
const GRAPH_SHAPES: usize = 10;
const NO_GAIN: [f64; 4] = [3.0, 4.0, 5.0, 9.0];
const CUTS: [f64; 2] = [3.0, 4.0];
/// Shelves stand at half their gain on the graph, a flat tilt on the line.
const HALVES: [f64; 3] = [1.0, 2.0, 7.0];
/// The curves run on past the scale, up to under the header and down to the
/// bottom bar: how many times taller they are drawn than the scale is.
const OVER: f64 = 2.25;
/// How far an EQ's gain can move with the music and still count as still.
const STILL: [f64; 1] = [0.0];

fn across() -> Axis {
    Axis::Log { f_min: LOW, f_max: HIGH }
}

fn band_address(field: &str) -> String {
    format!("{NS}/b{{n}}_{field}")
}

/// The EQ's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn eq() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, eq::parameters());
        let mut scene = plugin_faces::face::canvas("EQ", |b, root| build(b, Graph::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.eq.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "eq",
        name: "EQ",
        description: "Every part of the EQ: 24 bands on the graph over the live spectrum, the picked band's controls beside it, the output, phase and the hardware models' own.",
        schema: effect_schemas::EQ_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::eq((1..=eq::BANDS).flat_map(|n| inputs(&n.to_string())).collect()),
        ],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/spectrum"), "spectrum".into()),
            (format!("{NS}/spectrum_pre"), "spectrum_input".into()),
            (format!("{NS}/out"), "output".into()),
        ]
        .into_iter()
        .chain((0..eq::BANDS).flat_map(|band| {
            [("now", "band_gain"), ("heard", "band_trigger")]
                .map(|(own, feed)| (format!("{NS}/b{}_{own}", band + 1), eq::band_id(feed, band)))
        }))
        .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, g: Graph, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size {
            width: g.w,
            height: g.on.h,
        };
        n.clips_content = true;
        n.fills = vec![draw::solid(LOOK.ground.floor)];
    }
    for band in 0..eq::BANDS {
        map_band(sheet, band);
    }
    sheet.map("range", eq::id::DB_RANGE, contract(sheet, eq::id::DB_RANGE), "");
    sheet.local("drawer", "Drawer", &["Closed", "Band", "Engine"]);

    // What stands still comes before the first thing that moves, or after the
    // last: only what is between them is drawn again with the music.
    LOOK.well(b, root, (g.w, g.head, g.bottom));
    grid(b, g, root);
    regions::ranges(b, g, root);
    spectrum(b, g, root);
    grid_end(b, g, root);
    let mut window = draw::frame("graph", 0.0, g.head, g.w, g.bottom - g.head);
    window.clips_content = true;
    let window = b.add(root, window);
    let plot = b.add(
        window,
        draw::frame("plot", 0.0, g.zero - g.head - g.tall * OVER, g.right, g.tall * 2.0 * OVER),
    );
    let each = b.add(plot, draw::frame("band {n}", 0.0, 0.0, g.right, g.tall * 2.0 * OVER));
    curves(b, g, plot, each);
    ruler(b, g, root);
    let handle = handles(b, g, plot, each);
    let band = each;
    regions::names(b, g, root);
    scales(b, g, root);
    LOOK.header(b, root, g.on, "EQ", POWER);
    LOOK.window(b, root, g.on, "EQ");
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    footer(b, g, sheet, root, above);
    let lists = Lists::new(b, above, band);
    // The band's panels make way for the engine's drawer.
    let own = b.add(above.root, draw::frame("the band's", 0.0, 0.0, g.w, g.on.h));
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(Condition::any_of(DRAWER, &[2.0]).negated());
    b.controls.insert(own, shown);
    for moving in [false, true] {
        panel(b, g, own, band, handle, moving, &lists);
    }
    trigger(b, g, own, band, handle);
    engine(b, g, sheet, root, above);
    // Menus stand over everything.
    if let Some(floating) = b.scene.node_mut(root) {
        floating.children.retain(|id| *id != above.root);
        floating.children.push(above.root);
    }
    if g.on.touch {
        eclipse::for_fingers(b);
    }
}

/// Band `band`'s addresses on the graph and in its panel (`b{n}_*`), each
/// writing its own parameter.
fn map_band(sheet: &mut Sheet, band: usize) {
    use eq::id as i;
    let n = band + 1;
    let id = |field: &str| eq::band_id(field, band);
    let (on, shape, _, _) = eq::band_default(band);
    sheet.map(
        &format!("b{n}_used"),
        &id(i::BAND_ON),
        Parameter::toggle(ParameterId::name("used"), "Used", on),
        "",
    );
    for (field, own) in [
        (i::BAND_FREQ, "freq"),
        (i::BAND_GAIN, "gain"),
        (i::BAND_PLACEMENT, "placement"),
        (i::BAND_FOCUS, "focus"),
        (i::BAND_DYN_RANGE, "dyn_range"),
        (i::BAND_DYN_THRESHOLD, "threshold"),
        (i::BAND_DYN_ATTACK, "attack"),
        (i::BAND_DYN_RELEASE, "release"),
        (i::BAND_DYN_AUTO, "auto"),
        (i::BAND_DYN_RELATIVE, "relative"),
        (i::BAND_DYN_KEY, "key"),
        (i::BAND_SPECTRAL, "spectral"),
        (i::BAND_SPECTRAL_DENSITY, "density"),
        (i::BAND_SPECTRAL_TILT, "tilt"),
        (i::BAND_SIDE_FILTERED, "filtered"),
        (i::BAND_SIDE_LOW, "side_low"),
        (i::BAND_SIDE_HIGH, "side_high"),
    ] {
        let shown = contract(sheet, &id(field));
        sheet.map(&format!("b{n}_{own}"), &id(field), shown, "");
    }
    // The graph's Q; the contract holds √2 times it.
    let q = contract(sheet, &id(i::BAND_Q));
    let shown = Parameter::new(
        ParameterId::name("q"),
        "Q",
        Unit::Number { decimals: 2 },
        q.min / eq::Q_SCALE,
        q.max / eq::Q_SCALE,
        q.default / eq::Q_SCALE,
    )
    .with_taper(Taper::Logarithmic);
    sheet.map(
        &format!("b{n}_q"),
        &id(i::BAND_Q),
        shown,
        &format!("@linear{{slope {}, at 0}}", eq::Q_SCALE),
    );
    let shapes = Parameter {
        default: shape as f64,
        ..Parameter::choice(ParameterId::name("shape"), "Shape", &eq::SHAPES[..GRAPH_SHAPES])
    };
    sheet.map(&format!("b{n}_shape"), &id(i::BAND_SHAPE), shapes, &table(GRAPH_SHAPES));
    let slope = contract(sheet, &id(i::BAND_SLOPE)).default;
    let slopes = Parameter {
        default: slope,
        ..Parameter::choice(ParameterId::name("slope"), "Slope", SLOPES)
    };
    sheet.map(&format!("b{n}_slope"), &id(i::BAND_SLOPE), slopes, &table(SLOPES.len()));
    // On while it sounds; the contract's is on while it's bypassed.
    let sounds = Parameter::toggle(ParameterId::name("on"), "On", true);
    sheet.map(&format!("b{n}_on"), &id(i::BAND_BYPASS), sounds, "@linear{slope -1, at 1}");
}

fn hair(alpha: f64) -> Paint {
    draw::solid(&at(eclipse::HAIR, alpha))
}

fn grid(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    let tall = g.bottom - g.head;
    let x = across();
    for decade in [10.0, 100.0, 1000.0, 10_000.0] {
        for step in 1..10 {
            let hz = decade * f64::from(step);
            if (20.0..=20_000.0).contains(&hz) {
                let strong = step == 1 && hz >= 100.0;
                let line = draw::rect(
                    "line",
                    x.to_unit(hz) * g.right - 0.5,
                    g.head,
                    1.0,
                    tall,
                    hair(if strong { 0.1 } else { 0.042 }),
                );
                b.add(root, line);
            }
        }
    }
    for (name, y, colour, alpha) in levels(g) {
        b.add(root, draw::rect(name, 0.0, y - 0.5, g.right, 1.0, draw::solid(&at(colour, alpha))));
    }
}

/// The grid's lines across: name, height, colour and strength.
fn levels(g: Graph) -> impl Iterator<Item = (&'static str, f64, &'static str, f64)> {
    (-4..=6_i32).filter_map(move |i| {
        let y = g.zero + f64::from(i) * g.tall / 4.0;
        match i {
            0 => Some(("zero", y, eclipse::RIM, 0.24)),
            _ => (y < g.bottom).then_some(("line", y, eclipse::HAIR, 0.05)),
        }
    })
}

/// The grid's right end, where the spectrum melts away over it: as strong
/// again as the melting took from it.
fn grid_end(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    for (name, y, colour, alpha) in levels(g) {
        let back = draw::linear(90.0, &[(0.0, &at(colour, 0.0)), (1.0, &at(colour, alpha))]);
        b.add(root, draw::rect(name, g.right - MELT, y - 0.5, MELT, 1.0, back));
    }
    // The one line down that stands there.
    let x = across().to_unit(20_000.0) * g.right;
    let gone = 1.0 - (g.right - x) / MELT;
    let tall = g.bottom - g.head;
    b.add(root, draw::rect("line", x - 0.5, g.head, 1.0, tall, hair(0.042 * gone)));
}

/// How far from its right end the spectrum melts away.
const MELT: f64 = 70.0;

/// What goes in as a line, what comes out as a body of light.
fn spectrum(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    let size = (g.right, g.bottom - g.loud);
    let (body, line) = eclipse::heard();
    for (name, stream, area, line) in [
        ("going in", "spectrum_pre", None, draw::solid("#b4b4b438")),
        ("coming out", "spectrum", Some(body), line),
    ] {
        let holder = b.add(root, draw::frame(name, 0.0, g.loud, size.0, size.1));
        let mut control = Control::new(ControlKind::Plot {
            style: PlotStyle::Line,
            x: across(),
            y: PlotRange::linear(-90.0, 0.0),
        })
        .bound(Binding::stream(format!("{NS}/{stream}")));
        if let Some(fill) = area {
            control = control.slot(SlotRole::Area, eclipse::trace(b, holder, size, Some(fill), None).0);
        }
        control = control.slot(SlotRole::Trace, eclipse::trace(b, holder, size, None, Some((line, 1.0))).0);
        control.to_edges = true;
        let hidden = if stream == "spectrum" { 1.0 } else { 2.0 };
        control.show_if = Some(Condition::any_of(format!("{NS}/analyser"), &[hidden, 3.0]).negated());
        b.controls.insert(holder, control);
    }
    // It melts away at its right end, into the ground as it is there.
    const SLICE: f64 = 24.0;
    let mut y = g.head;
    while y < g.bottom {
        let ground = LOOK.ground_at((g.w, g.head, g.bottom), (g.right - 30.0, y + SLICE / 2.0));
        let melt = draw::linear(90.0, &[(0.0, &format!("{ground}00")), (1.0, &format!("{ground}ff"))]);
        b.add(root, draw::rect("melt", g.right - MELT, y, MELT, SLICE.min(g.bottom - y), melt));
        y += SLICE;
    }
}

/// What `eq.response` reads for one band, `n` a number or `{n}`.
fn inputs(n: &str) -> Vec<CurveInput> {
    let address = |field: &str| format!("{NS}/b{n}_{field}");
    let mut out: Vec<CurveInput> = ["freq", "gain", "q", "shape", "on", "used", "dyn_range"]
        .iter()
        .map(|field| CurveInput::param(format!("b{n}_{field}"), address(field)))
        .collect();
    out.push(CurveInput::param(format!("b{n}_slope_index"), address("slope")));
    out
}

fn zoom() -> Zoom {
    Zoom::new(format!("{NS}/range"), RANGES.iter().map(|r| r * OVER).collect())
}

fn response(inputs: Vec<CurveInput>, series: &str) -> Control {
    let mut control = Control::new(ControlKind::Curve {
        provider: "eq.response".into(),
        inputs,
        series: Some(series.into()),
        style: PlotStyle::Area { baseline: 0.0 },
        x: across(),
        y: PlotRange::linear(-12.0 * OVER, 12.0 * OVER),
    });
    control.zoom = Some(zoom());
    control
}

/// `band_gain` of band `{n}`: the gain it is at now.
fn now() -> String {
    format!("{NS}/b{{n}}_now")
}

/// Every band's own curve in its colour, and what they come to together: a
/// white line with the light of every frequency behind it.
///
/// `handles` is the repeat the bands' handles are in.
fn curves(b: &mut Builder<'_>, g: Graph, plot: NodeId, handles: NodeId) {
    let size = (g.right, g.tall * 2.0 * OVER);
    let each = b.add(plot, draw::frame("band {n} curves", 0.0, 0.0, size.0, size.1));
    b.controls.insert(each, bands());
    let holder = b.add(each, draw::frame("curve", 0.0, 0.0, size.0, size.1));
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid("#ffffff5c"), 1.1)));
    let own = |b: &mut Builder<'_>, holder: NodeId, series: &str, slots: &[(SlotRole, NodeId)]| {
        let mut inputs = inputs("{n}");
        if series == "b{n}_live" {
            inputs.push(CurveInput::stream("b{n}_gain_now", now()));
        }
        inputs.push(CurveInput::param("tint", band_address("freq")));
        let mut control = response(inputs, series);
        for (role, id) in slots {
            control = control.slot(*role, id.0).slot(SlotRole::Tint, id.0);
        }
        control.tint = eclipse::hues(LOW, HIGH);
        b.controls.insert(holder, control);
    };
    own(b, holder, "b{n}", &[(SlotRole::Trace, line)]);
    // What it adds or takes, filled. A cut takes everything: only its line.
    let body = b.add(each, draw::frame("body", 0.0, 0.0, size.0, size.1));
    let area = eclipse::trace(b, body, size, Some(draw::solid("#ffffff15")), None);
    own(b, body, "b{n}", &[(SlotRole::Area, area)]);
    b.controls.get_mut(&body).expect("just made").show_if = Some(Condition::any_of(band_address("shape"), &NO_GAIN).negated());

    // How far the music may move it: filled between, and the far curve.
    let reach = b.add(each, draw::frame("reach", 0.0, 0.0, size.0, size.1));
    let area = eclipse::trace(b, reach, size, Some(draw::solid("#ffffff26")), None);
    let line = eclipse::trace(b, reach, size, None, Some((draw::solid("#ffffff4d"), 1.0)));
    own(b, reach, "b{n}_dyn", &[(SlotRole::Area, area), (SlotRole::Trace, line)]);
    let control = b.controls.get_mut(&reach).expect("just made");
    control.between = Some(CurveRef::series("b{n}"));
    control.show_if = Some(Condition::any_of(band_address("dyn_range"), &STILL).negated());

    let moves = Condition::any_of(band_address("dyn_range"), &STILL).negated();
    // Where the music has it now.
    let live = b.add(each, draw::frame("now", 0.0, 0.0, size.0, size.1));
    let line = eclipse::trace(b, live, size, None, Some((draw::solid("#ffffff80"), 1.3)));
    own(b, live, "b{n}_live", &[(SlotRole::Trace, line)]);
    b.controls.get_mut(&live).expect("just made").show_if = Some(moves.clone());

    // The band that is picked, or under the hand, stands out.
    let strong = b.add(each, draw::frame("picked", 0.0, 0.0, size.0, size.1));
    let area = eclipse::trace(b, strong, size, Some(draw::solid("#ffffff22")), None);
    let line = eclipse::trace(b, strong, size, None, Some((draw::solid("#ffffffd8"), 1.4)));
    own(b, strong, "b{n}", &[(SlotRole::Area, area), (SlotRole::Trace, line)]);
    b.controls.get_mut(&strong).expect("just made").while_active = Some(handles.0);
    let reach = b.add(each, draw::frame("picked reach", 0.0, 0.0, size.0, size.1));
    let line = eclipse::trace(b, reach, size, None, Some((draw::solid("#ffffff3d"), 1.0)));
    own(b, reach, "b{n}_dyn", &[(SlotRole::Trace, line)]);
    let live = b.add(each, draw::frame("picked now", 0.0, 0.0, size.0, size.1));
    let line = eclipse::trace(b, live, size, None, Some((draw::solid("#ffffffe6"), 1.3)));
    own(b, live, "b{n}_live", &[(SlotRole::Trace, line)]);
    for id in [reach, live] {
        let control = b.controls.get_mut(&id).expect("just made");
        control.while_active = Some(handles.0);
        control.show_if = Some(moves.clone());
    }

    // The sum moves with the music only while a band does: until then it is
    // a still line, drawn once.
    sum(b, plot, size, "sum", true);
    sum(b, plot, size, "live", false);
}

/// The sum of all bands, there while no band moves by itself (`still`), or
/// while one does.
fn sum(b: &mut Builder<'_>, plot: NodeId, size: (f64, f64), series: &str, still: bool) {
    let holder = b.add(plot, draw::frame(&format!("{series} response"), 0.0, 0.0, size.0, size.1));
    let mut there = Control::new(ControlKind::Repeat {
        first: 1,
        count: 1,
        used: None,
    });
    let band = |n: usize| band_address("dyn_range").replace("{n}", &n.to_string());
    let when = (1..=eq::BANDS).map(|n| Condition::any_of(band(n), &STILL).negated()).collect();
    there.uses = Some(Uses {
        when,
        none: still,
        ..Uses::default()
    });
    b.controls.insert(holder, there);

    let sum = b.add(holder, draw::frame("response", 0.0, 0.0, size.0, size.1));
    let light = eclipse::lit_traces(b, sum, size, (5.0, 3.5, 0.8), 1.7, |alpha| {
        let stops: Vec<(f64, String)> = (0..=5)
            .map(|i| {
                let u = f64::from(i) / 5.0;
                (u, at(&eclipse::hue(across().from_unit(u)), alpha))
            })
            .collect();
        draw::linear(90.0, &stops.iter().map(|(u, c)| (*u, c.as_str())).collect::<Vec<_>>())
    });
    let core = eclipse::trace(b, sum, size, None, Some((draw::solid(eclipse::BRIGHT), 2.4)));
    let of = |n: usize| {
        let mut inputs = inputs(&n.to_string());
        if !still {
            inputs.push(CurveInput::stream(format!("b{n}_gain_now"), now().replace("{n}", &n.to_string())));
        }
        inputs
    };
    let mut control = response((1..=eq::BANDS).flat_map(of).collect(), series);
    for id in light.into_iter().chain([core]) {
        control = control.slot(SlotRole::Trace, id.0);
    }
    b.controls.insert(sum, control);
}

fn bands() -> Control {
    Control::new(ControlKind::Repeat {
        first: 1,
        count: eq::BANDS as u32,
        used: Some(ParamAddr::new(band_address("used"))),
    })
}

const fn small(colour: &str, align: TextAlign) -> Type<'_> {
    Type {
        track: 0.0,
        size: 11.5,
        weight: 450.0,
        colour,
        align,
    }
}

/// `t` for `words`, figures as far apart as they are set.
fn figures<'a>(words: &str, t: Type<'a>) -> Type<'a> {
    let all = words.chars().all(|c| c.is_ascii_digit());
    Type {
        track: if all { eclipse::FIGURES } else { t.track },
        ..t
    }
}

fn ruler(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    for (hz, name) in [
        (20.0, "20"),
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10_000.0, "10k"),
        (20_000.0, "20k"),
    ] {
        let x = across().to_unit(hz) * g.right;
        eclipse::text(
            b,
            root,
            "frequency",
            name,
            (x, g.bottom - 15.0),
            40.0,
            figures(name, small(eclipse::SCALE, TextAlign::Center)),
        );
    }
}

/// The two scales and the output's meter, right of the plot.
fn scales(b: &mut Builder<'_>, g: Graph, root: NodeId) {
    for i in -4..=4_i32 {
        let y = g.zero + f64::from(i) * g.tall / 4.0;
        let names: Vec<String> = RANGES
            .iter()
            .map(|r| {
                let v = -f64::from(i) * r / 4.0;
                let digits = usize::from(v.fract() != 0.0) + usize::from((v * 10.0).fract() != 0.0);
                if i == 0 {
                    "0".into()
                } else {
                    format!("{}{:.digits$}", if v > 0.0 { "+" } else { "−" }, v.abs())
                }
            })
            .collect();
        let holder = b.add(root, draw::frame("gain", g.on.side(88.0) - 40.0, y - 8.0, 40.0, 16.0));
        let colour = if i == 0 { eclipse::TEXT } else { eclipse::SCALE };
        let value = eclipse::text(
            b,
            holder,
            "value",
            "",
            (40.0, 8.0),
            40.0,
            figures("0", small(colour, TextAlign::Right)),
        );
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let control = Control::new(ControlKind::Readout)
            .bound(Binding::param(format!("{NS}/range")))
            .formatted(ValueFormat::labels(&names))
            .slot(SlotRole::Value, value.0);
        b.controls.insert(holder, control);
    }
    let tall = g.bottom - g.loud;
    let shown = eclipse::Span {
        floor: -90.0,
        zoom: None,
        cut: 12.0,
    };
    for (channel, x) in [(0, g.on.side(37.0) + 5.0), (1, g.on.side(37.0) + 14.0)] {
        LOOK.level(b, root, &format!("{NS}/out"), channel, (x, g.loud, tall), &shown);
    }
    eclipse::peak(
        b,
        root,
        &format!("{NS}/out"),
        (g.on.side(37.0) + 9.0, g.head + 4.0),
        eclipse::TEXT,
        false,
    );
    // After the meters, whose light may reach them.
    for i in 1..9 {
        let y = g.loud + f64::from(i) * tall / 9.0;
        eclipse::text(
            b,
            root,
            "level",
            &format!("−{}", i * 10),
            (g.on.side(48.0), y),
            30.0,
            figures("0", small(eclipse::FAINT, TextAlign::Right)),
        );
    }
}

/// A gain on the graph: a shelf stands at half of its own.
fn halved(gain: Axis) -> HandleAxis {
    let mut axis = HandleAxis::new(gain);
    axis.scale = vec![Share {
        when: Some(Condition::any_of(band_address("shape"), &HALVES)),
        by: 0.5,
    }];
    axis
}

/// The bands' handles, and the empty graph under them: a double click adds
/// a band there.
fn handles(b: &mut Builder<'_>, g: Graph, plot: NodeId, each: NodeId) -> NodeId {
    let side = g.on.pick(26.0, 40.0);
    let gain = Axis::Linear {
        min: -12.0 * OVER,
        max: 12.0 * OVER,
    };
    let middle = g.tall * OVER;
    let readings = b.add(plot, draw::frame("band {n} reading", 0.0, 0.0, g.right, middle * 2.0));
    b.controls.insert(readings, bands());
    reading(b, g, readings);
    // Over the curves.
    crate::kit::to_front(b, each);
    b.controls.insert(each, bands());
    let handle = b.add(
        each,
        draw::frame("band {n} handle", (g.right - side) / 2.0, middle - side / 2.0, side, side),
    );
    let drawn = LOOK.handle(b, handle, g.on, side, "{n}", eclipse::WHITE);
    eclipse::asleep(b, &drawn, &band_address("on"));
    called(b, g, handle, side);
    let octave = 2.0_f64.ln() / (40.0_f64 / 0.025).ln();
    let notch = 1.15_f64.ln() / (40.0_f64 / 0.025).ln();
    let wheel = |chord, target: &str, step| WheelRule {
        chord,
        target: ParamAddr::new(band_address(target)),
        step,
        when: None,
    };
    let mut control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(band_address("freq"))),
        y: Some(Binding::param(band_address("gain"))),
        wheel: Some(Binding::param(band_address("q"))),
        x_map: HandleAxis::new(across()),
        y_map: halved(gain.clone()),
    })
    .interacting(Interact {
        selectable: true,
        removable: true,
        drag: vec![
            DragRule {
                chord: Chord::COMMAND,
                mode: DragMode::Wheel { per_px: octave / 60.0 },
                when: None,
            },
            DragRule {
                chord: Chord::OPTION,
                mode: DragMode::XOnly,
                when: None,
            },
            DragRule {
                chord: Chord::NONE,
                mode: DragMode::XOnly,
                when: Some(Condition::any_of(band_address("shape"), &NO_GAIN)),
            },
        ],
        wheel: vec![wheel(Chord::COMMAND, "gain", 1.0 / 60.0), wheel(Chord::NONE, "q", notch)],
        ..Interact::default()
    })
    .slot(SlotRole::Selected, drawn.picked.0);
    for id in drawn.tinted {
        control = control.slot(SlotRole::Tint, id.0);
    }
    control.zoom = Some(zoom());
    control.tint = eclipse::hues(LOW, HIGH);
    control.tint_shades = true;
    b.controls.insert(handle, control);

    // Where the music may take its gain to: a small ring on the far curve.
    const DOT: f64 = 16.0;
    let far = b.add(
        each,
        draw::frame("band {n} range", (g.right - DOT) / 2.0, middle - DOT / 2.0, DOT, DOT),
    );
    let ring = b.add(far, draw::circle("ring", DOT / 2.0, DOT / 2.0, 5.7, draw::solid("#ffffffcc")));
    b.add(far, draw::circle("hole", DOT / 2.0, DOT / 2.0, 4.3, draw::solid(LOOK.ground.hole)));
    let mut reach = halved(gain.clone());
    reach.after = vec![ParamAddr::new(band_address("gain"))];
    let mut control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(band_address("freq"))),
        y: Some(Binding::param(band_address("dyn_range"))),
        wheel: None,
        x_map: HandleAxis::new(across()),
        y_map: reach,
    })
    .interacting(Interact {
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode: DragMode::YOnly,
            when: None,
        }],
        ..Interact::default()
    })
    .slot(SlotRole::Tint, ring.0);
    control.zoom = Some(zoom());
    control.tint = eclipse::hues(LOW, HIGH);
    control.show_if = Some(Condition::any_of(band_address("dyn_range"), &STILL).negated());
    b.controls.insert(far, control);

    let mut marquee = draw::stroked(draw::frame("marquee", 0.0, 0.0, 10.0, 10.0), &at(LOOK.pale, 0.6), 1.0);
    marquee.fills = vec![draw::solid(&at(LOOK.light, 0.12))];
    marquee.visible = false;
    let marquee = b.add(plot, marquee);
    let add = AddRule {
        repeat: each.0,
        x: Some(ParamAddr::new(band_address("freq"))),
        y: Some(ParamAddr::new(band_address("gain"))),
        set: vec![Assign::new(band_address("q"), 1.0), Assign::new(band_address("on"), 1.0)],
        zones: Vec::new(),
    };
    let mut control = Control::new(ControlKind::Canvas {
        x: across(),
        y: gain,
        add: Some(add),
    })
    .slot(SlotRole::Marquee, marquee.0);
    control.zoom = Some(zoom());
    b.controls.insert(plot, control);
    handle
}

/// What a band is called, over its handle: as the region it is in, or by
/// hand.
fn called(b: &mut Builder<'_>, g: Graph, handle: NodeId, side: f64) {
    const WIDE: f64 = 140.0;
    let k = g.on.pick(1.0, 1.2);
    let (x, y) = ((side - WIDE) / 2.0, side / 2.0 - 32.0 * k);
    let holder = b.add(handle, draw::frame("called", x, y, WIDE, 16.0 * k));
    let words = eclipse::set(11.5 * k, 550.0, eclipse::TEXT, TextAlign::Center);
    let value = eclipse::text(b, holder, "value", "", (WIDE / 2.0, 8.0 * k), WIDE, words);
    let says = Control::new(ControlKind::Readout).bound(Binding::param(named::band("{n}")));
    b.controls.insert(holder, says.slot(SlotRole::Value, value.0));
}

/// Between a band's gain and where the music may take it, a dotted line, and
/// a bright dot on it where the gain is now.
fn reading(b: &mut Builder<'_>, g: Graph, each: NodeId) {
    let size = (g.right, g.tall * 2.0 * OVER);
    let moves = Condition::any_of(band_address("dyn_range"), &STILL).negated();
    for live in [false, true] {
        let holder = b.add(each, draw::frame(if live { "gain now" } else { "way" }, 0.0, 0.0, size.0, size.1));
        let mut inputs = inputs("{n}");
        inputs.push(CurveInput::param("tint", band_address("freq")));
        let slots = if live {
            inputs.push(CurveInput::stream("b{n}_gain_now", now()));
            inputs.push(CurveInput::param("marker", band_address("freq")));
            let dot = b.add(holder, draw::frame("dot", 0.0, 0.0, 20.0, 20.0));
            let halo = b.add(dot, eclipse::soft_dot("halo", (10.0, 10.0), 5.0, 1.5, eclipse::WHITE, 1.0));
            b.add(dot, draw::circle("bead", 10.0, 10.0, 2.2, draw::solid(eclipse::WHITE)));
            vec![(SlotRole::Marker, dot), (SlotRole::Tint, halo)]
        } else {
            let line = eclipse::trace(b, holder, size, None, Some((draw::solid("#ffffff8c"), 1.2)));
            if let Some(n) = b.scene.node_mut(line) {
                n.stroke.dash_pattern = vec![1.5, 4.0];
            }
            vec![(SlotRole::Trace, line), (SlotRole::Tint, line)]
        };
        let mut control = response(inputs, if live { "b{n}_live" } else { "b{n}_reach" });
        for (role, id) in slots {
            control = control.slot(role, id.0);
        }
        control.tint = eclipse::hues(LOW, HIGH);
        control.tint_shades = live;
        control.show_if = Some(moves.clone());
        b.controls.insert(holder, control);
    }
}

/// The names of choice `address` (of `id`) as a menu's rows.
pub(crate) fn options(sheet: &Sheet, id: &str, address: &str) -> Vec<Row> {
    names(&contract(sheet, id))
        .iter()
        .enumerate()
        .map(|(i, name)| Row::option(name, address, i as f64))
        .collect()
}

pub(crate) fn names(choice: &Parameter) -> Vec<String> {
    match &choice.unit {
        Unit::Choice(names) => names.clone(),
        _ => Vec::new(),
    }
}

fn footer(b: &mut Builder<'_>, g: Graph, sheet: &mut Sheet, root: NodeId, above: Above) {
    let bar = LOOK.footer(b, root, g.on);
    sheet.local("analyser", "Analyser", &["In and out", "In only", "Out only", "Off"]);
    let analyser = sheet.address("analyser");
    let views = ["In and out", "In only", "Out only", "Off"].iter().enumerate();
    let range = sheet.address("range");
    let spans = RANGES.iter().enumerate();
    let lists = [
        (
            "Phase",
            sheet.address(eq::id::PHASE_MODE),
            options(sheet, eq::id::PHASE_MODE, &sheet.address(eq::id::PHASE_MODE)),
        ),
        (
            "Character",
            sheet.address(eq::id::CHARACTER),
            options(sheet, eq::id::CHARACTER, &sheet.address(eq::id::CHARACTER)),
        ),
        (
            "Analyser",
            analyser.clone(),
            views.map(|(i, name)| Row::option(name, &analyser, i as f64)).collect(),
        ),
        (
            "Scale",
            range.clone(),
            spans.map(|(i, r)| Row::option(&format!("±{r} dB"), &range, i as f64)).collect(),
        ),
    ];
    sheet.take(eq::id::PHASE_MODE);
    sheet.take(eq::id::CHARACTER);
    // Each as wide as the longest it can say, one after the other.
    let size = g.on.pick(12.0, 13.5);
    let taken = |name: &str, longest: f64| eclipse::width(name, size) + longest + 40.0;
    let mut x = 14.0;
    for (name, address, rows) in lists {
        let longest = rows.iter().map(|row| eclipse::width(&row.label, size)).fold(0.0, f64::max);
        let w = taken(name, longest);
        let opens = LOOK.menu(b, above, name, 160.0, rows, None);
        let format = (name == "Scale").then(|| ValueFormat::labels(&RANGES.map(|r| format!("±{r} dB")).each_ref().map(String::as_str)));
        eclipse::footer_item(b, bar, g.on, name, &address, (x, w), Some(opens), format);
        x += w;
    }
    let opens = regions::instruments(b, above);
    let w = taken("Regions", eclipse::width("Electric guitar", size));
    eclipse::footer_item(b, bar, g.on, "Regions", named::INSTRUMENT, (x, w), Some(opens), None);
    sheet.take(eq::id::DELTA);
    LOOK.switch(
        b,
        bar,
        "What it changes",
        Icon::Difference,
        &sheet.address(eq::id::DELTA),
        (g.w - 275.0, g.on.foot / 2.0),
    );
    let level = ValueFormat {
        sign: true,
        minus: true,
        ..ValueFormat::decimals(1)
    };
    for (id, name, x, w, format) in [
        (eq::id::GAIN_SCALE, "Amount", g.w - 244.0, 100.0, None),
        (eq::id::OUTPUT, "Output", g.w - 138.0, 124.0, Some(level)),
    ] {
        sheet.take(id);
        eclipse::footer_item(b, bar, g.on, name, &sheet.address(id), (x, w), None, format);
    }
}

/// The menus of a band.
struct Lists {
    shape: NodeId,
    slope: NodeId,
    placement: NodeId,
    key: NodeId,
}

impl Lists {
    fn new(b: &mut Builder<'_>, above: Above, band: NodeId) -> Self {
        let a = band_address;
        let set = |field: &str, value: f64| Command::Set {
            addr: ParamAddr::new(a(field)),
            value,
        };
        let shapes = eq::SHAPES[..GRAPH_SHAPES].iter().enumerate().map(|(i, name)| {
            let row = Row::option(name, &a("shape"), i as f64).with(Icon::Shape(i));
            if CUTS.contains(&(i as f64)) {
                row.also(vec![set("q", std::f64::consts::FRAC_1_SQRT_2), set("gain", 0.0)])
            } else if NO_GAIN.contains(&(i as f64)) {
                row.also(vec![set("gain", 0.0)])
            } else {
                row
            }
        });
        let shape = LOOK.menu(b, above, "shapes", 164.0, shapes.collect(), Some(band));
        let slopes = SLOPES.iter().enumerate().map(|(i, name)| Row::option(name, &a("slope"), i as f64));
        let slope = LOOK.menu(b, above, "slopes", 130.0, slopes.collect(), Some(band));
        let places = eq::PLACEMENTS
            .iter()
            .enumerate()
            .map(|(i, name)| Row::option(name, &a("placement"), i as f64).with(Icon::Place(i)));
        let placement = LOOK.menu(b, above, "places", 136.0, places.collect(), Some(band));
        let keys = KEYS.iter().enumerate().map(|(i, name)| Row::option(name, &a("key"), i as f64));
        let key = LOOK.menu(b, above, "what moves it", 136.0, keys.collect(), Some(band));
        Self {
            shape,
            slope,
            placement,
            key,
        }
    }
}

/// What moves a band that follows the music.
const KEYS: [&str; 2] = ["Own signal", "Side chain"];

/// The picked band's panel: it follows the band along the graph's foot.
/// One that moves with the music has its own part for that.
fn panel(b: &mut Builder<'_>, g: Graph, root: NodeId, band: NodeId, handle: NodeId, moving: bool, lists: &Lists) {
    let k = g.k;
    let size = ((if moving { 754.0 } else { 628.0 }) * k, PANEL * k);
    let spot = |x: f64, y: f64| (x * k, y * k);
    let place = |x: f64, y: f64, w: f64, h: f64| (x * k, y * k, w * k, h * k);
    // It keeps a little off the graph's ends.
    let holder = b.add(
        root,
        draw::frame(
            if moving { "moving band panel" } else { "band panel" },
            0.0,
            0.0,
            size.0 + 2.0 * EDGE,
            size.1,
        ),
    );
    let lead = draw::linear(180.0, &[(0.0, "#ffffff80"), (1.0, "#ffffff29")]);
    let lead = b.add(holder, draw::rect("lead", 0.0, 0.0, 1.2, 10.0, lead));
    let made = LOOK.panel(b, holder, "shell", size, k);
    let (shell, mut tinted, light) = (made.root, made.tinted, made.light);
    crate::kit::move_to(b, shell, EDGE, 0.0);
    tinted.push(lead);
    let a = band_address;
    tinted.push(LOOK.power(b, shell, &a("on"), place(20.0, 14.0, 28.0, 26.0)).1);
    menus::act(
        b,
        shell,
        "The band before",
        Icon::Left,
        spot(62.0, 27.0),
        vec![Command::SelectBefore],
    );
    menus::act(
        b,
        shell,
        "The band after",
        Icon::Right,
        spot(152.0, 27.0),
        vec![Command::SelectNext],
    );
    name_field(b, shell, place(77.0, 14.0, 60.0, 26.0), k);
    let shapes: Vec<Icon> = (0..GRAPH_SHAPES).map(Icon::Shape).collect();
    tinted.extend(
        LOOK.choice(
            b,
            shell,
            "Shape",
            &a("shape"),
            place(20.0, 49.0, 140.0, 32.0),
            Face::Raised,
            &shapes,
            (lists.shape, &[]),
        )
        .1,
    );
    // It is for a cut: faint on any other shape.
    for cuts in [true, false] {
        let (slope, _) = LOOK.choice(
            b,
            shell,
            "Slope",
            &a("slope"),
            place(20.0, 90.0, 140.0, 26.0),
            Face::Soft,
            &[],
            (lists.slope, &[]),
        );
        let here = Condition::any_of(a("shape"), &CUTS);
        b.controls.get_mut(&slope).expect("a button").show_if = Some(if cuts { here } else { here.negated() });
        if let (false, Some(n)) = (cuts, b.scene.node_mut(slope)) {
            n.opacity = 0.45;
        }
    }
    let (freq, gain, q, attack, release) = (a("freq"), a("gain"), a("q"), a("attack"), a("release"));
    let mut knobs = vec![
        (Form::Cap, &freq, "Frequency", "Hz", (218.0, 59.0), 30.0, ValueFormat::default()),
        (Form::Cap, &gain, "Gain", "dB", (318.0, 56.0), 38.0, number(1, true)),
        (Form::Cap, &q, "Q", "", (418.0, 59.0), 30.0, number(2, false)),
    ];
    if moving {
        knobs.push((Form::Small, &attack, "Attack", "%", (545.0, 66.0), 18.0, number(0, false)));
        knobs.push((Form::Small, &release, "Release", "%", (594.0, 66.0), 18.0, number(0, false)));
    }
    for (form, address, name, unit, at, radius, format) in knobs {
        let knob = Knob {
            form,
            address,
            name,
            unit,
            at: spot(at.0, at.1),
            radius: radius * k,
            format,
        };
        let (root, lit) = LOOK.knob(b, shell, &knob);
        tinted.extend(lit);
        if name == "Gain" {
            let without = Condition::any_of(a("shape"), &NO_GAIN);
            b.controls.get_mut(&root).expect("a knob").show_if = Some(without.clone().negated());
            let idle = LOOK.idle(b, shell, &knob);
            b.controls.get_mut(&idle).expect("a readout").show_if = Some(without);
            if moving {
                tinted.extend(LOOK.moved(b, shell, &knob, &a("dyn_range"), &now()));
            }
        }
    }
    eclipse::divider(b, shell, (466.0 * k, 12.0, size.1 - 24.0));
    let (left, wide) = if moving { (636.0, 98.0) } else { (478.0, 130.0) };
    if moving {
        let threshold = eq::band_position(0, eq::id::BAND_DYN_THRESHOLD).map(|at| eq::parameters().swap_remove(at));
        let (lowest, highest) = threshold.map_or((-80.0, 0.0), |p| (p.min, p.max));
        let by_hand = b.add(shell, draw::frame("by hand", 0.0, 0.0, size.0, size.1));
        let mut shown = Control::new(ControlKind::Readout).bound(Binding::param(a("auto")));
        shown.show_if = Some(Condition::on(a("auto")).negated());
        b.controls.insert(by_hand, shown);
        tinted.extend(
            LOOK.fader(
                b,
                by_hand,
                "Threshold",
                &a("threshold"),
                (493.0 * k, 22.0 * k, 74.0 * k, k),
                Some((&a("heard"), lowest, highest)),
            )
            .1,
        );
        // While it finds its own threshold there is nothing to set.
        let auto = LOOK.word(b, shell, "Auto", &a("auto"), place(474.0, 62.0, 40.0, 20.0));
        b.controls.get_mut(&auto).expect("a word").show_if = Some(Condition::on(a("auto")));
        eclipse::divider(b, shell, (624.0 * k, 12.0, size.1 - 24.0));
        menus::act(
            b,
            shell,
            "Dynamics",
            Icon::More,
            spot(606.0, 27.0),
            vec![Command::Set {
                addr: ParamAddr::new(DRAWER),
                value: 1.0,
            }],
        );
        eclipse::text(
            b,
            shell,
            "caption",
            "Dynamics",
            spot(558.0, 27.0),
            70.0,
            eclipse::set(12.0, 500.0, eclipse::NAME, TextAlign::Center),
        );
        LOOK.choice(
            b,
            shell,
            "What moves it",
            &a("key"),
            place(left, 90.0, wide, 26.0),
            Face::Soft,
            &[],
            (lists.key, &KEYS),
        );
    }
    let (_, heard) = LOOK.switch(b, shell, "Hear only this band", Icon::Listen, &a("focus"), spot(left + 15.0, 27.0));
    tinted.push(heard);
    let range = if moving { 0.0 } else { -6.0 };
    let commands = vec![Command::Set {
        addr: ParamAddr::new(a("dyn_range")),
        value: range,
    }];
    let middle = left + wide / 2.0;
    if moving {
        tinted.push(b.add(shell, eclipse::soft_dot("light", spot(middle, 27.0), 8.0, 3.5, LOOK.light, 0.6)));
    }
    menus::act(
        b,
        shell,
        "Follow the music",
        if moving { Icon::DynamicOn } else { Icon::Dynamic },
        spot(middle, 27.0),
        commands,
    );
    menus::act(
        b,
        shell,
        "Remove",
        Icon::Close,
        spot(left + wide - 15.0, 27.0),
        vec![Command::Remove],
    );
    let places: Vec<Icon> = (0..eq::PLACEMENTS.len()).map(Icon::Place).collect();
    tinted.extend(
        LOOK.choice(
            b,
            shell,
            "Placement",
            &a("placement"),
            place(left, 49.0, wide, 32.0),
            Face::Raised,
            &places,
            (lists.placement, &[]),
        )
        .1,
    );

    // Everything lit in it takes the band's colour.
    eclipse::takes_colour(b, shell, &freq, tinted);

    let mut follows = docked(g, band, handle, g.dock()).slot(SlotRole::Link, lead.0);
    for id in light {
        follows = follows.slot(SlotRole::Pointer, id.0);
    }
    let still = Condition::any_of(a("dyn_range"), &STILL);
    follows.show_if = Some(if moving { still.negated() } else { still });
    b.controls.insert(holder, follows);
}

/// What the band is called, or its number while it's called nothing: typed
/// into, and empty its region's name again.
fn name_field(b: &mut Builder<'_>, shell: NodeId, (x, y, w, h): (f64, f64, f64, f64), k: f64) {
    let mut field = draw::frame("Name", x, y, w, h);
    field.clips_content = true;
    let field = b.add(shell, field);
    let (middle, size) = ((w / 2.0, h / 2.0), 13.0 * k);
    let part = |b: &mut Builder<'_>, name: &str, w: f64, fill: &str| {
        let tall = 17.0 * k;
        b.add(field, draw::rect(name, middle.0, middle.1 - tall / 2.0, w, tall, draw::solid(fill)))
    };
    let over = eclipse::round(draw::rect("hover", 0.0, 0.0, w, h, draw::solid(&at(eclipse::HAIR, 0.1))), 8.0 * k);
    let over = b.add(field, over);
    let selected = part(b, "selected", 1.0, &at(LOOK.pale, 0.35));
    let centred = |colour| eclipse::set(size, 600.0, colour, TextAlign::Center);
    let number = eclipse::text(b, field, "number", "{n}", middle, w, centred(eclipse::WHITE));
    let name = eclipse::text(b, field, "value", "", middle, w, centred(eclipse::WHITE));
    let caret = part(b, "caret", 1.4 * k, eclipse::WHITE);
    let control = Control::new(ControlKind::TextField {
        click_to_edit: true,
        max_len: 24,
    })
    .bound(Binding::param(named::band("{n}")))
    .slot(SlotRole::Hovered, over.0)
    .slot(SlotRole::TextSelection, selected.0)
    .slot(SlotRole::Placeholder, number.0)
    .slot(SlotRole::Value, name.0)
    .slot(SlotRole::Caret, caret.0);
    b.controls.insert(field, control);
}

/// How far a band's panel keeps off the graph's ends.
const EDGE: f64 = 6.0;

/// How tall the band's panel is.
const PANEL: f64 = 138.0;

/// A panel that follows the picked band over all that is on the graph, its lower edge at `foot`.
fn docked(g: Graph, band: NodeId, handle: NodeId, foot: f64) -> Control {
    Control::new(ControlKind::Popover {
        anchor: Some(handle.0),
        placement: Placement::DockBottomOver,
        gap: g.zero + g.tall * OVER - foot,
        show: Show::Active,
        context: Some(band.0),
    })
}

/// What moves a band, in full: over the band's panel, while it is open.
fn trigger(b: &mut Builder<'_>, g: Graph, root: NodeId, band: NodeId, handle: NodeId) {
    let a = band_address;
    let (w, h) = (586.0, 112.0);
    let k = g.drawers;
    let holder = b.add(
        root,
        draw::frame(
            "band dynamics",
            (g.right - w * k) / 2.0,
            g.dock() - PANEL * g.k - 12.0 - h * k,
            w * k,
            h * k,
        ),
    );
    let inside = eclipse::enlarged(b, holder, (0.0, 0.0, w, h), k);
    let shell = LOOK.panel(b, inside, "shell", (w, h), 1.0).root;
    let title = |b: &mut Builder<'_>, x: f64, name: &str| {
        eclipse::text(
            b,
            shell,
            "caption",
            name,
            (x, 26.0),
            120.0,
            eclipse::set(12.0, 500.0, eclipse::NAME, TextAlign::Left),
        )
    };
    title(b, 30.0, "Threshold");
    LOOK.word(b, shell, "Auto", &a("auto"), (24.0, 44.0, 60.0, 26.0));
    LOOK.word(b, shell, "Relative", &a("relative"), (24.0, 74.0, 72.0, 26.0));
    eclipse::divider(b, shell, (112.0, 10.0, 92.0));
    title(b, 130.0, "Spectral");
    LOOK.word(b, shell, "On", &a("spectral"), (124.0, 44.0, 52.0, 26.0));
    LOOK.word(b, shell, "Tilt", &a("tilt"), (124.0, 74.0, 52.0, 26.0));
    let percent = ValueFormat {
        unit: Some(" %".into()),
        ..ValueFormat::decimals(0)
    };
    let beside = |address, name, at, format| Knob {
        form: Form::Beside,
        address,
        name,
        unit: "",
        at,
        radius: 15.0,
        format,
    };
    let (density, low, high) = (a("density"), a("side_low"), a("side_high"));
    LOOK.knob(b, shell, &beside(&density, "Density", (206.0, 66.0), percent));
    eclipse::divider(b, shell, (292.0, 10.0, 92.0));
    title(b, 310.0, "Trigger range");
    LOOK.word(b, shell, "On", &a("filtered"), (304.0, 54.0, 46.0, 26.0));
    LOOK.knob(b, shell, &beside(&low, "From", (374.0, 66.0), ValueFormat::default()));
    LOOK.knob(b, shell, &beside(&high, "To", (484.0, 66.0), ValueFormat::default()));
    menus::act(
        b,
        shell,
        "Close",
        Icon::Close,
        (w - 28.0, 26.0),
        vec![Command::Set {
            addr: ParamAddr::new(DRAWER),
            value: 0.0,
        }],
    );
    // Over the handles too: it covers the graph while it is open.
    let mut follows = docked(g, band, handle, 0.0);
    if let ControlKind::Popover { placement, gap, .. } = &mut follows.kind {
        (*placement, *gap) = (Placement::Pinned, 0.0);
    }
    follows.show_if = Some(Condition::any_of(DRAWER, &[1.0]));
    b.controls.insert(holder, follows);
}

/// The engine's own, behind the header's sign: the model, how it works, the
/// analyser, and the picked model's controls.
fn engine(b: &mut Builder<'_>, g: Graph, sheet: &mut Sheet, root: NodeId, above: Above) {
    use eq::id as i;
    let toggle = |b: &mut Builder<'_>, value: f64, sign, at| {
        menus::act(
            b,
            root,
            "Engine",
            sign,
            at,
            vec![Command::Set {
                addr: ParamAddr::new(DRAWER),
                value,
            }],
        )
    };
    let at = (g.w - 29.0 * g.on.apart(), g.head / 2.0);
    let open = toggle(b, 2.0, Icon::More, at);
    b.controls.get_mut(&open).expect("just made").show_if = Some(Condition::any_of(DRAWER, &[2.0]).negated());
    let shut = toggle(b, 0.0, Icon::Close, at);
    b.controls.get_mut(&shut).expect("just made").show_if = Some(Condition::any_of(DRAWER, &[2.0]));

    let (w, h) = (840.0, 340.0);
    let k = g.drawers;
    let place = ((g.right - w * k) / 2.0, g.head + 34.0, w, h);
    let holder = eclipse::enlarged(b, above.root, place, k);
    let mut shown = Control::new(ControlKind::Readout).bound(Binding::param(DRAWER));
    shown.show_if = Some(Condition::any_of(DRAWER, &[2.0]));
    b.controls.insert(holder, shown);
    let page = LOOK.panel(b, holder, "engine panel", (w, h), 1.0).root;
    let title = |b: &mut Builder<'_>, name: &str, x: f64, y: f64| {
        eclipse::text(
            b,
            page,
            "caption",
            name,
            (x, y),
            150.0,
            eclipse::set(12.0, 450.0, eclipse::DIM, TextAlign::Left),
        );
    };
    let choose = |b: &mut Builder<'_>, sheet: &mut Sheet, name: &str, id: &str, (x, y, w): (f64, f64, f64)| {
        title(b, name, x + 4.0, y);
        let address = sheet.address(id);
        let rows = options(sheet, id, &address);
        sheet.take(id);
        let list = LOOK.menu(b, above, name, w.max(150.0), rows, None);
        LOOK.choice(b, page, name, &address, (x, y + 14.0, w, 32.0), Face::Raised, &[], (list, &[]))
            .0
    };
    for (n, (name, id)) in [
        ("Model", i::MODEL),
        ("Linear phase", i::LINEAR_PHASE_RES),
        ("Q follows gain", i::PROPORTIONAL_Q),
        ("Balance", i::OUTPUT_PAN_MID_SIDE),
        ("Analyser window", i::ANALYZER_RESOLUTION),
        ("Analyser fall", i::ANALYZER_SPEED),
    ]
    .into_iter()
    .enumerate()
    {
        choose(b, sheet, name, id, (30.0 + n as f64 * 131.0, 34.0, 122.0));
    }
    for (n, (id, name, format)) in [
        (i::OUTPUT_PAN, "Pan", number(2, true)),
        (i::TUNE_PEAK_Q, "Peak Q", number(3, false)),
        (
            i::ANALYZER_TILT,
            "Analyser tilt",
            ValueFormat {
                unit: Some(" dB/oct".into()),
                ..ValueFormat::decimals(1)
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        sheet.take(id);
        let address = sheet.address(id);
        LOOK.knob(
            b,
            page,
            &Knob {
                form: Form::Beside,
                address: &address,
                name,
                unit: "",
                at: (54.0 + n as f64 * 131.0, 118.0),
                radius: 15.0,
                format,
            },
        );
    }
    for (n, (id, name)) in [
        (i::AUTO_GAIN, "Auto gain"),
        (i::PHASE_INVERT, "Flip phase"),
        (i::AUTO_RANGE, "Auto scale"),
        (i::ANALYZER_FREEZE, "Freeze analyser"),
    ]
    .into_iter()
    .enumerate()
    {
        sheet.take(id);
        let wide = if n == 3 { 112.0 } else { 86.0 };
        LOOK.word(b, page, name, &sheet.address(id), (448.0 + n as f64 * 90.0, 105.0, wide, 26.0));
    }
    let mut rule = draw::linear(90.0, &[(0.0, &at_hair(0.0)), (0.5, &at_hair(0.17)), (1.0, &at_hair(0.0))]);
    rule.opacity = 1.0;
    b.add(page, draw::rect("rule", 30.0, 156.0, w - 60.0, 1.0, rule));
    models(b, sheet, page, above);
    menus::window_bar(b, page, (w - 166.0, h - 44.0, 136.0));
}

fn at_hair(alpha: f64) -> String {
    at(eclipse::HAIR, alpha)
}

/// A hardware model's own: which `model` values show it, its switches, its
/// stepped choices and its knobs.
type Model = (
    &'static [f64],
    &'static [(&'static str, &'static str)],
    &'static [(&'static str, &'static str)],
    &'static [(&'static str, &'static str)],
);

fn models(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, above: Above) {
    use eq::id as i;
    let all: [Model; 4] = [
        (
            &[1.0],
            &[(i::PULTEC_EQ_IN, "EQ in")],
            &[
                (i::PULTEC_LOW_FREQ, "Low"),
                (i::PULTEC_HIGH_BOOST_FREQ, "High boost at"),
                (i::PULTEC_HIGH_ATTEN_FREQ, "High cut at"),
            ],
            &[
                (i::PULTEC_LOW_BOOST, "Low boost"),
                (i::PULTEC_LOW_ATTEN, "Low cut"),
                (i::PULTEC_HIGH_BOOST, "High boost"),
                (i::PULTEC_BANDWIDTH, "Bandwidth"),
                (i::PULTEC_HIGH_ATTEN, "High cut"),
                (i::PULTEC_DRIVE, "Drive"),
                (i::PULTEC_TRIM, "Trim"),
            ],
        ),
        (
            &[2.0],
            &[(i::NEVE_EQ_IN, "EQ in"), (i::NEVE_PHASE, "Flip phase")],
            &[
                (i::NEVE_HPF, "High pass"),
                (i::NEVE_LOW_FREQ, "Low at"),
                (i::NEVE_MID_FREQ, "Mid at"),
            ],
            &[
                (i::NEVE_LOW_GAIN, "Low"),
                (i::NEVE_MID_GAIN, "Mid"),
                (i::NEVE_HIGH_GAIN, "High"),
                (i::NEVE_DRIVE, "Drive"),
                (i::NEVE_TRIM, "Trim"),
            ],
        ),
        (
            &[3.0],
            &[(i::API_EQ_IN, "EQ in")],
            &[
                (i::API_LOW_FREQ, "Low at"),
                (i::API_MID_FREQ, "Mid at"),
                (i::API_HIGH_FREQ, "High at"),
            ],
            &[
                (i::API_LOW_GAIN, "Low"),
                (i::API_MID_GAIN, "Mid"),
                (i::API_HIGH_GAIN, "High"),
                (i::API_DRIVE, "Drive"),
                (i::API_TRIM, "Trim"),
            ],
        ),
        (
            &[4.0, 5.0],
            &[(i::SSL_EQ_IN, "EQ in")],
            &[],
            &[
                (i::SSL_HPF, "High pass"),
                (i::SSL_LF_FREQ, "Low at"),
                (i::SSL_LMF_FREQ, "Low mid at"),
                (i::SSL_HMF_FREQ, "High mid at"),
                (i::SSL_HF_FREQ, "High at"),
                (i::SSL_LPF, "Low pass"),
                (i::SSL_LF_GAIN, "Low"),
                (i::SSL_LMF_GAIN, "Low mid"),
                (i::SSL_HMF_GAIN, "High mid"),
                (i::SSL_HF_GAIN, "High"),
                (i::SSL_DRIVE, "Drive"),
                (i::SSL_TRIM, "Trim"),
            ],
        ),
    ];
    let model = sheet.address(i::MODEL);
    let first = b.add(page, draw::frame("model", 0.0, 156.0, 840.0, 180.0));
    let mut shown = Control::new(ControlKind::Readout).bound(Binding::param(&*model));
    shown.show_if = Some(Condition::any_of(&*model, &[0.0]));
    b.controls.insert(first, shown);
    let quiet = eclipse::set(13.0, 450.0, eclipse::DIM, TextAlign::Center);
    eclipse::text(
        b,
        first,
        "note",
        "The parametric model is played on the graph. The other models show their own controls here.",
        (420.0, 90.0),
        640.0,
        quiet,
    );
    for (values, switches, steps, knobs) in all {
        let own = b.add(page, draw::frame("model", 0.0, 156.0, 840.0, 180.0));
        let mut shown = Control::new(ControlKind::Readout).bound(Binding::param(&*model));
        shown.show_if = Some(Condition::any_of(&*model, values));
        b.controls.insert(own, shown);
        for (n, (id, name)) in switches.iter().enumerate() {
            sheet.take(id);
            LOOK.word(b, own, name, &sheet.address(id), (30.0 + n as f64 * 90.0, 20.0, 82.0, 26.0));
        }
        for (n, (id, name)) in steps.iter().enumerate() {
            let address = sheet.address(id);
            let rows = options(sheet, id, &address);
            sheet.take(id);
            let x = 250.0 + n as f64 * 190.0;
            eclipse::text(
                b,
                own,
                "caption",
                name,
                (x, 33.0),
                80.0,
                eclipse::set(12.0, 450.0, eclipse::DIM, TextAlign::Left),
            );
            let list = LOOK.menu(b, above, name, 130.0, rows, None);
            LOOK.choice(
                b,
                own,
                name,
                &address,
                (x + 78.0, 17.0, 100.0, 32.0),
                Face::Raised,
                &[],
                (list, &[]),
            );
        }
        let rows = knobs.len() > 7;
        for (n, (id, name)) in knobs.iter().enumerate() {
            sheet.take(id);
            let address = sheet.address(id);
            let (at, radius) = if rows {
                ((190.0 + (n % 6) as f64 * 100.0, 40.0 + (n / 6) as f64 * 76.0), 18.0)
            } else {
                ((420.0 + (n as f64 - (knobs.len() as f64 - 1.0) / 2.0) * 104.0, 104.0), 26.0)
            };
            let form = if rows { Form::Small } else { Form::Cap };
            LOOK.knob(
                b,
                own,
                &Knob {
                    form,
                    address: &address,
                    name,
                    unit: "",
                    at,
                    radius,
                    format: ValueFormat {
                        unit: Some(String::new()),
                        ..ValueFormat::default()
                    },
                },
            );
        }
    }
}
