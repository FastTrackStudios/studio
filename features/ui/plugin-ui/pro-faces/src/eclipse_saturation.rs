//! The saturator in Eclipse: its light grows hotter with the drive and the
//! sound (`eclipse_heat`). Over the whole window is what was heard, grey,
//! and in red what the curve put on top of it; at the left the curve
//! itself, lit as far as the sound reaches along it, over the harmonics it
//! makes; the controls stand in the dark below, round the drive. As one
//! circuit the emphasis is over the sound, as bands the splits are. The
//! modulation and the engine are drawers.

mod curve;
mod graph;
mod lists;
mod modulation;

use frame::document::proto::{NodeId, NodeKind, Paint, Size, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::motion::proto::{Motion, Target};
use frame::surface::kit::draw;
use frame::surface::proto::{
    Binding, ButtonMode, Command, Condition, Control, ControlKind, CurveInput, CurveRef, Interact, ParamAddr, PlotRange, PlotStyle,
    SlotRole, Uses,
};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};
use saturation::id;
use saturation::multiband::{self as mb, indexed_id};
use saturation::profiles::PROFILES;

use crate::eclipse::{self, Form, Knob, Screen, Theme, at, number, set};
use crate::eclipse_eq::names;
use crate::eclipse_heat::{Heat, push};
use crate::eclipse_menu::{self as menus, Above, Face, Icon, Row};
use crate::kit::{Sheet, contract};
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::RED;

const NS: &str = "sat";
const POWER: &str = "sat/on";
/// Which drawer is open: none, the modulation's, the engine's.
const DRAWER: &str = "sat/drawer";
const PANE_SHOWN: &str = "sat/curve";
/// The band whose controls are shown, and the emphasis' point.
const BAND: &str = "sat/band";
const POINT: &str = "sat/point";
const BANDS: usize = mb::MAX_BANDS;

/// Red from an ember to as hot as it gets, and light in it from red to
/// nearly white: both evenly to the eye.
const EMBER: &str = "#7d2229";
const WARM: &str = "#bd2a30";
const HOT: &str = "#f32624";
const HOTTEST: &str = "#ff492f";
const GLOWING: &str = "#ef806c";
const WHITE_HOT: &str = "#ffb69e";
const PALEST: &str = "#ffe2d0";

/// Where the window's parts are on one screen.
#[derive(Clone, Copy)]
struct Room {
    on: Screen,
    w: f64,
    head: f64,
    bottom: f64,
    /// The graph ends here; the scale and the meters stand right of it.
    right: f64,
    /// The curve's pane.
    pane: f64,
    /// The drive's middle and its size: everything stands round it.
    disc: (f64, f64),
    r: f64,
    /// How large the controls are beside a desk's.
    k: f64,
    /// The small row under them.
    row: f64,
    columns: [f64; 7],
}

impl Room {
    fn new(on: Screen) -> Self {
        let (right, bottom, k) = (on.side(118.0), on.bottom(), on.pick(1.0, 1.28));
        let columns = if on.touch {
            [0.135, 0.285, 0.385, 0.625, 0.72, 0.815, 0.925]
        } else {
            [0.13, 0.285, 0.38, 0.625, 0.72, 0.815, 0.925]
        };
        Self {
            on,
            w: on.w,
            head: on.head,
            bottom,
            right,
            pane: right * 0.325,
            disc: (right * 0.5 + on.pick(4.0, 0.0), bottom - on.pick(148.0, 186.0)),
            r: on.pick(55.0, 56.0 * k),
            k,
            row: bottom - on.pick(38.0, 46.0),
            columns: columns.map(|at| at * right),
        }
    }

    /// Where the drive's light ends and the graph is clear.
    fn clear(&self) -> f64 {
        self.disc.1 - self.r
    }

    /// Where the dark the controls stand in begins.
    fn deck(&self) -> f64 {
        self.clear() - self.on.pick(18.0, 20.0) - 34.0
    }

    /// The knobs beside the drive: their middle and their size.
    fn knobs(&self) -> (f64, f64) {
        (self.disc.1 - 2.0, 27.0 * self.k)
    }

    /// A drawer's left upper corner, and how large it is drawn.
    fn tray(&self) -> (f64, f64, f64) {
        let k = self.on.pick(1.0, 1.12);
        ((self.w - TRAY * k) / 2.0, self.head + self.on.pick(24.0, 34.0), k)
    }
}

/// How wide a drawer is.
const TRAY: f64 = 960.0;

/// The saturator's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn saturation() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, saturation::parameters());
        let mut scene = plugin_faces::face::canvas("Saturation", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.saturation.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "saturation",
        name: "Saturation",
        description: "Every part of the saturator: the curve it plays and the harmonics that makes, its profiles and their circuit with the emphasis, up to six bands with their styles, eight modulation sources with 16 steps each, 50 routes and six pads.",
        schema: effect_schemas::SATURATION_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), strip()],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: feeds(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// What it listens to: an address each, and the engine's feed.
fn feeds() -> Vec<(String, String)> {
    // The parameters have the names `output` and `input` already.
    let named = [
        ("in", "input"),
        ("out", "output"),
        ("heard", "spectrum_input"),
        ("spectrum", "spectrum"),
    ];
    let whole = ["transfer", "reach", "harmonics"];
    let each = [
        ("transfer_band", BANDS),
        ("reach_band", BANDS),
        ("harmonics_band", BANDS),
        ("band_input", BANDS),
        ("band_drive", BANDS),
        ("source", mb::MAX_MOD_SOURCES),
        ("source_phase", mb::MAX_MOD_SOURCES),
        ("source_input", mb::MAX_MOD_SOURCES),
        ("slot", mb::MAX_MOD_SLOTS),
    ];
    let same =
        (whole.iter().map(ToString::to_string)).chain(each.iter().flat_map(|(name, n)| (1..=*n).map(move |i| format!("{name}_{i}"))));
    named
        .iter()
        .map(|(address, feed)| (address.to_string(), feed.to_string()))
        .chain(same.map(|name| (name.clone(), name)))
        .map(|(address, feed)| (format!("{NS}/{address}"), feed))
        .collect()
}

/// The bands play, not the circuit.
fn several(sheet: &Sheet) -> Condition {
    Condition::on(sheet.address(mb::id::MB_ENABLED))
}

/// There are at least `n` bands.
fn at_least(sheet: &Sheet, n: usize) -> Condition {
    Condition {
        at_least: n as f64 - 1.5,
        ..Condition::on(sheet.address(mb::id::MB_BAND_COUNT))
    }
}

fn to(address: &str, value: f64) -> Command {
    Command::Set {
        addr: ParamAddr::new(address),
        value,
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size {
            width: g.w,
            height: g.on.h,
        };
        n.clips_content = true;
        n.fills = vec![draw::solid(LOOK.ground.floor)];
    }
    sheet.local("drawer", "Drawer", &["Closed", "Modulation", "Engine"]);
    sheet.local("picker", "List", &["Closed", "Profiles", "Styles"]);
    sheet.local_as("curve", Parameter::toggle(ParameterId::name("curve"), "Curve", true));
    sheet.local("band", "Band", &["1", "2", "3", "4", "5", "6"]);
    sheet.local("point", "Emphasis point", &["1", "2", "3", "4", "5", "6"]);
    sheet.take(mb::id::MB_ENABLED);
    take_all(sheet);

    LOOK.well(b, root, (g.w, g.head, g.bottom));
    let one = shown_while(b, g, root, "circuit", several(sheet).negated());
    let many = shown_while(b, g, root, "bands", several(sheet));
    let circuit = Heat::new(
        b,
        one,
        "heat",
        &format!("norm({NS}/{})", id::DRIVE),
        &format!("{NS}/in"),
        &format!("norm({POWER})"),
    );
    let bands: Vec<Heat> = (1..=BANDS).map(|n| heat_of(b, many, sheet, n)).collect();
    let all = Heat::hottest(b, many, "heat_all", &bands);
    // The picked band's light is drawn for each: one shows at a time.
    let own = |n: usize| Condition::any_of(BAND, &[n as f64]);

    // Three times over the graph: what stands still behind the light; the
    // light, the sound in it and the dark the controls stand in, which are
    // drawn with every reading; and what stands still over them. Nothing
    // still may come between the lights.
    graphs(b, g, one, |b, here, from| graph::behind_circuit(b, g, here, from));
    graphs(b, g, many, |b, here, from| graph::behind_bands(b, g, sheet, here, from));

    let one = shown_while(b, g, root, "circuit", several(sheet).negated());
    sun(b, g, one, &circuit);
    graphs(b, g, one, |b, here, from| graph::circuit_playing(b, g, here, from, &circuit));
    let many = shown_while(b, g, root, "bands", several(sheet));
    for (n, heat) in bands.iter().enumerate() {
        let here = shown_while(b, g, many, "sun", own(n));
        sun(b, g, here, heat);
    }
    graphs(b, g, many, |b, here, from| {
        graph::bands_playing(b, g, sheet, here, from, &bands, &all)
    });
    deck(b, g, root);
    let one = shown_while(b, g, root, "circuit", several(sheet).negated());
    corona(b, g, one, &circuit);
    let many = shown_while(b, g, root, "bands", several(sheet));
    for (n, heat) in bands.iter().enumerate() {
        let here = shown_while(b, g, many, "corona", own(n));
        corona(b, g, here, heat);
    }

    let one = shown_while(b, g, root, "circuit", several(sheet).negated());
    graphs(b, g, one, |b, here, from| graph::over_circuit(b, g, sheet, here, from));
    let many = shown_while(b, g, root, "bands", several(sheet));
    graphs(b, g, many, |b, here, from| graph::over_bands(b, g, sheet, here, from));
    let here = shown_while(b, g, one, "curve", Condition::on(PANE_SHOWN));
    curve::pane(b, g, here, "", &circuit);
    let here = shown_while(b, g, many, "curve", Condition::on(PANE_SHOWN));
    let each = picked_band(b, g, here);
    curve::pane(b, g, each, "_band_{n}", &Heat::named("heat_{n}"));

    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    pane_switch(b, g, root);
    let one = shown_while(b, g, root, "the circuit's controls", several(sheet).negated());
    circuit_controls(b, g, sheet, one, above);
    let many = shown_while(b, g, root, "a band's controls", several(sheet));
    band_controls(b, g, sheet, many);
    graph::scales_and_meters(b, g, sheet, root);

    LOOK.header(b, root, g.on, "Saturation", POWER);
    LOOK.window(b, root, g.on, "Saturation");
    footer(b, g, sheet, root, above);
    modulation::drawer(b, g, sheet, above);
    engine(b, g, sheet, root, above);
    lists::profiles(b, g, sheet, above);
    lists::styles(b, g, sheet, above);
    // Menus and drawers stand over everything.
    if let Some(floating) = b.scene.node_mut(root) {
        floating.children.retain(|id| *id != above.root);
        floating.children.push(above.root);
    }
    if g.on.touch {
        eclipse::for_fingers(b);
    }
}

/// Records what is drawn for a band, a point, a source or a route by its
/// number (`{n}`): every one of them has all of its controls.
fn take_all(sheet: &mut Sheet) {
    for band in 0..BANDS {
        for base in [
            mb::id::BAND_STYLE,
            mb::id::BAND_DRIVE,
            mb::id::BAND_DYNAMICS,
            mb::id::BAND_TONE,
            mb::id::BAND_FEEDBACK,
            mb::id::BAND_FB_FREQ,
            mb::id::BAND_MIX,
            mb::id::BAND_LEVEL,
            mb::id::BAND_AUTO_GAIN,
            mb::id::BAND_SOLO,
            mb::id::BAND_MUTE,
            mb::id::BAND_BYPASS,
            "mb_drive_pan",
            "mb_level_pan",
            "mb_bass",
            "mb_mid",
            "mb_treble",
            "mb_presence",
        ] {
            sheet.take(&indexed_id(base, band));
        }
    }
    for point in 0..saturation::EMPHASIS_BANDS {
        for base in [id::EMPHASIS_SHAPE, id::EMPHASIS_FREQ, id::EMPHASIS_GAIN, id::EMPHASIS_Q] {
            sheet.take(&saturation::band_id(base, point));
        }
    }
    for split in 0..mb::MAX_CROSSOVERS {
        sheet.take(&indexed_id(mb::id::MB_XOVER_FREQ, split));
    }
    modulation::take(sheet);
}

/// The heat of band `n`, from 1: nothing while there are fewer.
fn heat_of(b: &mut Builder<'_>, parent: NodeId, sheet: &Sheet, n: usize) -> Heat {
    let own = |base: &str| format!("{NS}/{}", indexed_id(base, n - 1));
    // As its modulation has it, once that is heard.
    let driven = format!("or(feed({NS}/band_drive_{n},0),norm({}))", own(mb::id::BAND_DRIVE));
    let here = format!(
        "norm({POWER})*step({:.1},param({}))*(1-norm({}))",
        n as f64 - 1.5,
        sheet.address(mb::id::MB_BAND_COUNT),
        own(mb::id::BAND_BYPASS)
    );
    Heat::new(b, parent, &format!("heat_{n}"), &driven, &format!("{NS}/band_input_{n}"), &here)
}

fn hair(alpha: f64) -> Paint {
    draw::solid(&at(eclipse::HAIR, alpha))
}

/// A frame the size of the window that is there while `when` holds.
fn shown_while(b: &mut Builder<'_>, g: Room, parent: NodeId, name: &str, when: Condition) -> NodeId {
    let holder = b.add(parent, draw::frame(name, 0.0, 0.0, g.w, g.on.h));
    only(b, holder, when);
    holder
}

/// `part` of the graph twice in `holder`, from its left edge on: beside the
/// curve's pane while that is open, and as wide as it gets.
fn graphs(b: &mut Builder<'_>, g: Room, holder: NodeId, mut part: impl FnMut(&mut Builder<'_>, NodeId, f64)) {
    let open = Condition::on(PANE_SHOWN);
    for (from, when) in [(g.pane, open.clone()), (0.0, open.negated())] {
        let here = shown_while(b, g, holder, "graph", when);
        part(b, here, from);
    }
}

/// `node`, which is no control itself, is there while `when` holds.
fn only(b: &mut Builder<'_>, node: NodeId, when: Condition) {
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(when);
    b.controls.insert(node, shown);
}

/// `node` is only this strong. One that is faint at times is drawn twice,
/// each shown in its time: with a motion it would count as moving.
fn fade(b: &mut Builder<'_>, node: NodeId, opacity: f64) {
    if let Some(n) = b.scene.node_mut(node) {
        n.opacity = opacity;
    }
}

/// What is drawn in it is the picked one's of `count`, `{n}` its number.
fn picked_of(b: &mut Builder<'_>, holder: NodeId, count: usize, by: &str) {
    let mut one = Control::new(ControlKind::Repeat {
        first: 1,
        count: count as u32,
        used: None,
    });
    one.uses = Some(Uses {
        when: vec![Condition::place(by)],
        ..Uses::default()
    });
    b.controls.insert(holder, one);
}

fn picked_band(b: &mut Builder<'_>, g: Room, parent: NodeId) -> NodeId {
    let each = b.add(parent, draw::frame("band {n}", 0.0, 0.0, g.w, g.on.h));
    picked_of(b, each, BANDS, BAND);
    each
}

// ── the light ───────────────────────────────────────────────────────────

/// The light behind the drive: an ember that is always there, red over it,
/// and white hot at the end. Three still pictures.
fn sun(b: &mut Builder<'_>, g: Room, parent: NodeId, heat: &Heat) {
    let (r, inner) = (g.r, g.r * 0.6);
    for (outer, stops, by) in [
        (
            r * 5.2,
            &[(0.0, "#72111d", 0.62), (0.4, "#650d18", 0.22), (1.0, "#590914", 0.0)][..],
            (1.1, 0.45),
        ),
        (
            r * 6.6,
            &[
                (0.0, "#d61b2a", 0.85),
                (0.22, "#c90d23", 0.42),
                (0.55, "#ac001e", 0.13),
                (1.0, "#940018", 0.0),
            ][..],
            (1.25, -0.12),
        ),
        (
            r * 3.7,
            &[(0.0, "#ff7550", 0.95), (0.3, "#ff402d", 0.46), (1.0, "#df2225", 0.0)][..],
            (1.75, -0.735),
        ),
    ] {
        heat.halo(b, parent, g.disc, (inner, outer), stops, by);
    }
}

/// The light comes through the dark of the controls again, round the drive.
fn corona(b: &mut Builder<'_>, g: Room, parent: NodeId, heat: &Heat) {
    let (r, inner) = (g.r, g.r * 0.85);
    for (outer, stops, by) in [
        (r * 1.9, &[(0.0, "#9e1423", 0.55), (1.0, "#86101d", 0.0)][..], (1.0, 0.35)),
        (
            r * 2.7,
            &[(0.0, "#ea2126", 0.8), (0.35, "#d40a1f", 0.45), (1.0, "#bb061e", 0.0)][..],
            (1.15, -0.1),
        ),
        (
            r * 1.75,
            &[(0.0, "#ffb285", 0.95), (0.35, "#ff573a", 0.75), (1.0, "#ea2221", 0.0)][..],
            (1.9, -0.95),
        ),
    ] {
        heat.halo(b, parent, g.disc, (inner, outer), stops, by);
    }
    behind_the_name(b, g, parent, heat);
}

/// The drive's name stands in its light: the hotter it is, the darker it is
/// behind the name.
fn behind_the_name(b: &mut Builder<'_>, g: Room, parent: NodeId, heat: &Heat) {
    let (x, y) = (g.disc.0, g.disc.1 + g.r + 24.0);
    let (w, h) = (27.0, 9.0);
    let own = b.add(parent, draw::frame("behind the name", x - 60.0, y - 30.0, 120.0, 60.0));
    let shade = b.add(own, draw::frame("dark", 0.0, 0.0, 120.0, 60.0));
    for (far, alpha) in eclipse::falloff(2.0 * h, 9.0, 0.8, 3.6) {
        let side = w - h + far;
        let patch = draw::rect(
            "shade",
            60.0 - side,
            30.0 - far,
            2.0 * side,
            2.0 * far,
            draw::solid(&at("#080808", alpha)),
        );
        b.add(shade, eclipse::round(patch, far));
    }
    heat.lights(b, shade, 1.3, 0.0);
}

/// The dark the controls stand in.
fn deck(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let top = g.deck();
    let night = |alpha: f64| at("#080808", alpha);
    let fall = draw::linear(
        180.0,
        &[(0.0, &night(0.0)), (0.22, &night(0.6)), (0.5, &night(0.78)), (1.0, &night(0.93))],
    );
    b.add(root, draw::rect("deck", 0.0, top, g.right + 4.0, g.bottom - top, fall));
}

// ── the controls ────────────────────────────────────────────────────────

/// Opens and shuts the curve's pane.
fn pane_switch(b: &mut Builder<'_>, g: Room, root: NodeId) {
    for open in [false, true] {
        let switch = menus::labelled(
            b,
            root,
            "Curve",
            if open { Icon::Left } else { Icon::Right },
            (14.0, g.head + 14.0, g.on.pick(82.0, 100.0), g.on.pick(28.0, 34.0)),
            vec![to(PANE_SHOWN, f64::from(u8::from(!open)))],
        );
        let shown = Condition::on(PANE_SHOWN);
        b.controls.get_mut(&switch).expect("a button").show_if = Some(if open { shown } else { shown.negated() });
    }
}

fn plain() -> ValueFormat {
    ValueFormat {
        decimals: None,
        short: true,
        ..number(0, false)
    }
}

/// A place left and right, its middle said.
fn pan() -> ValueFormat {
    number(0, true).mark(0.0, "C")
}

/// A big knob or a middling one, its value and unit on it.
fn cap(
    b: &mut Builder<'_>,
    parent: NodeId,
    (address, name, unit): (&str, &str, &str),
    at: (f64, f64),
    radius: f64,
    format: ValueFormat,
) -> NodeId {
    let knob = Knob {
        form: Form::Cap,
        address,
        name,
        unit,
        at,
        radius,
        format,
    };
    LOOK.knob(b, parent, &knob).0
}

fn beside(b: &mut Builder<'_>, g: Room, parent: NodeId, (address, name): (&str, &str), x: f64, format: ValueFormat) -> NodeId {
    let knob = Knob {
        form: Form::Beside,
        address,
        name,
        unit: "",
        at: (x + 14.0 * g.k, g.row),
        radius: 14.0 * g.k,
        format,
    };
    LOOK.knob(b, parent, &knob).0
}

/// The drive, in the middle of its light.
fn drive(b: &mut Builder<'_>, g: Room, parent: NodeId, address: &str) {
    let knob = cap(b, parent, (address, "Drive", "%"), g.disc, g.r, number(0, false));
    if let Some(name) = child(b, knob, "name") {
        recolour(b, name, eclipse::BRIGHT);
    }
}

fn child(b: &Builder<'_>, parent: NodeId, name: &str) -> Option<NodeId> {
    let children = &b.scene.node(parent)?.children;
    children
        .iter()
        .copied()
        .find(|id| b.scene.node(*id).is_some_and(|n| n.name == name))
}

fn recolour(b: &mut Builder<'_>, text: NodeId, colour: &str) {
    if let Some(n) = b.scene.node_mut(text)
        && matches!(n.kind, NodeKind::Text(_))
    {
        n.fills = vec![draw::solid(colour)];
    }
}

/// Percentages the circuit has from 0 to 100 with its own at 50, as how far
/// they are from it.
const TRIMMED: &str = "@linear{slope 0.005, at 0.5}";

fn circuit_controls(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, one: NodeId, above: Above) {
    for id in [id::BIAS, id::SAG, id::TILT, id::CHARACTER_A, id::CHARACTER_B] {
        let shown = Parameter::new(id, id, Unit::Other("%".into()), -100.0, 100.0, 0.0);
        sheet.map(id, id, shown, TRIMMED);
    }
    sheet.take(id::DRIVE);
    drive(b, g, one, &sheet.address(id::DRIVE));

    let [first, a, second, bias, sag, tilt, _] = g.columns;
    let (y, r) = g.knobs();
    lists::opener(b, g, one, "Profile", &sheet.address(id::PROFILE), lists::PROFILES, &[]);
    sheet.take(id::PROFILE);
    let family = |profile: &str| {
        let mine = saturation::profiles::CATEGORIES.iter().find(|c| c.profiles.contains(&profile));
        mine.map_or("", |c| c.label)
    };
    let families: Vec<&str> = PROFILES.iter().map(|p| family(p.id)).collect();
    let holder = b.add(one, draw::frame("family", first - 60.0, g.disc.1 + 25.0 * g.k - 10.0, 120.0, 20.0));
    let value = eclipse::text(
        b,
        holder,
        "value",
        "",
        (60.0, 10.0),
        120.0,
        set(g.on.pick(12.0, 13.0), 450.0, eclipse::DIM, TextAlign::Center),
    );
    let says = Control::new(ControlKind::Readout)
        .bound(Binding::param(sheet.address(id::PROFILE)))
        .formatted(ValueFormat::labels(&families))
        .slot(SlotRole::Value, value.0);
    b.controls.insert(holder, says);

    let trims: [(&str, f64, Said); 5] = [
        (id::CHARACTER_A, a, |p| characters(p).0),
        (id::CHARACTER_B, second, |p| characters(p).1),
        (id::BIAS, bias + 0.01 * g.right, |_| "Bias"),
        (id::SAG, sag + 0.045 * g.right, |p| {
            if matches!(p, "clip" | "crush") { "Dither" } else { "Sag" }
        }),
        (id::TILT, tilt + 0.08 * g.right, |_| "Tilt"),
    ];
    for (id, x, said) in trims {
        let knob = cap(b, one, (&sheet.address(id), said(""), "%"), (x, y), r, number(0, true));
        named_by_profile(b, sheet, knob, said);
    }

    emphasis_controls(b, g, one, above);
}

/// What a control is called, by the id of the profile.
type Said = fn(&str) -> &'static str;

/// A profile's own two controls.
fn characters(profile: &str) -> (&'static str, &'static str) {
    match profile {
        "triode" => ("Heat", "Grid"),
        "pentode" => ("Heat", "Screen"),
        "tape" => ("Bias", "Speed"),
        "tape_hot" => ("Bias", "Print"),
        "transformer" => ("Core", "Hysteresis"),
        "transistor" => ("Edge", "Gate"),
        "fuzz" => ("Fuzz", "Starve"),
        "clip" => ("Ceiling", "Knee"),
        "crush" => ("Bits", "Rate"),
        "deluxe" | "deluxe_parallel" => ("Crunch", "Darkness"),
        blue if blue.starts_with("bluebox") => ("Triode", "Saturation"),
        _ => ("Character A", "Character B"),
    }
}

/// The name under `knob` is the profile's own for it.
fn named_by_profile(b: &mut Builder<'_>, sheet: &Sheet, knob: NodeId, said: Said) {
    let Some(name) = child(b, knob, "name") else { return };
    let mut names: Vec<&str> = Vec::new();
    for profile in PROFILES {
        let name = said(profile.id);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names.len() < 2 {
        return;
    }
    let Some(template) = b.scene.node(name).cloned() else { return };
    for say in names {
        let holder = b.add(knob, draw::frame("named", 0.0, 0.0, 1.0, 1.0));
        let mut text = template.clone();
        text.id = draw::frame("", 0.0, 0.0, 0.0, 0.0).id;
        if let NodeKind::Text(data) = &mut text.kind {
            data.characters = say.into();
        }
        b.add(holder, text);
        let theirs: Vec<f64> = (PROFILES.iter().enumerate())
            .filter(|(_, p)| said(p.id) == say)
            .map(|(i, _)| i as f64)
            .collect();
        only(b, holder, Condition::any_of(sheet.address(id::PROFILE), &theirs));
    }
    if let Some(n) = b.scene.node_mut(name) {
        n.visible = false;
    }
}

/// The picked point of the emphasis, under the controls.
fn emphasis_controls(b: &mut Builder<'_>, g: Room, one: NodeId, above: Above) {
    let x = 0.03 * g.right;
    let quiet = set(g.on.pick(12.0, 13.0), 450.0, eclipse::DIM, TextAlign::Left);
    eclipse::text(b, one, "caption", "Emphasis", (x, g.row), 80.0, quiet);
    let count = saturation::EMPHASIS_BANDS;
    for point in 0..count {
        let here = shown_while(b, g, one, "point", Condition::any_of(POINT, &[point as f64]));
        let to_point = |n: usize| vec![to(POINT, n as f64)];
        menus::act(
            b,
            here,
            "The point before",
            Icon::Left,
            (x + 70.0 * g.k, g.row),
            to_point((point + count - 1) % count),
        );
        menus::act(
            b,
            here,
            "The point after",
            Icon::Right,
            (x + 110.0 * g.k, g.row),
            to_point((point + 1) % count),
        );
    }
    let each = b.add(one, draw::frame("point {n}", 0.0, 0.0, g.w, g.on.h));
    picked_of(b, each, count, POINT);
    let strong = set(14.0, 600.0, eclipse::WHITE, TextAlign::Center);
    eclipse::text(b, each, "number", "{n}", (x + 90.0 * g.k, g.row), 24.0, strong);
    let own = |base: &str| format!("{NS}/{base}_{{n}}");
    let shapes = [Icon::Shape(0), Icon::Shape(1), Icon::Shape(2)];
    let address = own(id::EMPHASIS_SHAPE);
    let says = ["Bell", "Low shelf", "High shelf"];
    let rows = says.iter().zip(shapes).enumerate();
    let rows = rows
        .map(|(i, (name, icon))| Row::option(name, &address, i as f64).with(icon))
        .collect();
    let list = LOOK.menu(b, above, "emphasis shapes", 150.0, rows, Some(each));
    let place = (x + 130.0 * g.k, g.row - 13.0 * g.k, 120.0 * g.k, 26.0 * g.k);
    LOOK.choice(b, each, "Shape", &address, place, Face::Soft, &shapes, (list, &says));
    for (base, name, x, format) in [
        (
            id::EMPHASIS_FREQ,
            "Frequency",
            0.605,
            ValueFormat {
                short: true,
                ..ValueFormat::default()
            },
        ),
        (
            id::EMPHASIS_GAIN,
            "Gain",
            0.735,
            ValueFormat {
                sign: true,
                minus: true,
                ..ValueFormat::decimals(1)
            },
        ),
        (id::EMPHASIS_Q, "Q", 0.865, number(2, false)),
    ] {
        beside(b, g, each, (&own(base), name), x * g.right, format);
    }
}

fn band_controls(b: &mut Builder<'_>, g: Room, sheet: &Sheet, many: NodeId) {
    let each = picked_band(b, g, many);
    let own = |base: &str| format!("{NS}/{base}_{{n}}");
    drive(b, g, each, &own(mb::id::BAND_DRIVE));
    let styles = names(&contract(sheet, &indexed_id(mb::id::BAND_STYLE, 0)));
    let styles: Vec<&str> = styles.iter().map(String::as_str).collect();
    lists::opener(b, g, each, "Style", &own(mb::id::BAND_STYLE), lists::STYLES, &styles);

    let [first, dynamics, tone, feedback, tuned, mix, level] = g.columns;
    let (y, r) = g.knobs();
    let quarter = 150.0 * g.k / 4.0;
    for (i, (name, base)) in [
        ("Solo", mb::id::BAND_SOLO),
        ("Mute", mb::id::BAND_MUTE),
        ("Auto", mb::id::BAND_AUTO_GAIN),
        ("Off", mb::id::BAND_BYPASS),
    ]
    .into_iter()
    .enumerate()
    {
        let x = first - 75.0 * g.k + i as f64 * quarter + 2.0;
        let place = (x, g.disc.1 + 15.0 * g.k, quarter - 4.0, 24.0 * g.k);
        LOOK.word(b, each, name, &own(base), place);
    }
    for (base, name, unit, x, format) in [
        (mb::id::BAND_DYNAMICS, "Dynamics", "%", dynamics, number(0, true)),
        (mb::id::BAND_TONE, "Tone", "%", tone, number(0, true)),
        (mb::id::BAND_FEEDBACK, "Feedback", "%", feedback, number(0, false)),
        (mb::id::BAND_FB_FREQ, "Tuned to", "Hz", tuned, plain()),
        (mb::id::BAND_MIX, "Mix", "%", mix, number(0, false)),
        (mb::id::BAND_LEVEL, "Level", "dB", level, number(1, true)),
    ] {
        let knob = |b: &mut Builder<'_>, format| cap(b, each, (&own(base), name, unit), (x, y), r, format);
        if base == mb::id::BAND_FB_FREQ {
            // It tunes the feedback: without any there is nothing to hear.
            let there = Condition {
                at_least: 0.001,
                ..Condition::on(own(mb::id::BAND_FEEDBACK))
            };
            let faint = knob(b, plain());
            fade(b, faint, 0.42);
            b.controls.get_mut(&faint).expect("a knob").show_if = Some(there.clone().negated());
            let clear = knob(b, format);
            b.controls.get_mut(&clear).expect("a knob").show_if = Some(there);
            continue;
        }
        let knob = knob(b, format);
        if base == mb::id::BAND_LEVEL {
            // Louder and quieter than 0 dB, which is not its middle.
            b.controls.get_mut(&knob).expect("a knob").arc_from = Some(0.0);
        }
    }
    let decibels = || ValueFormat {
        sign: true,
        minus: true,
        ..ValueFormat::decimals(1)
    };
    for (base, name, x, format) in [
        ("mb_bass", "Bass", 0.03, decibels()),
        ("mb_mid", "Mid", 0.155, decibels()),
        ("mb_treble", "Treble", 0.28, decibels()),
        ("mb_presence", "Presence", 0.6, decibels()),
        ("mb_drive_pan", "Drive pan", 0.735, pan()),
        ("mb_level_pan", "Level pan", 0.87, pan()),
    ] {
        beside(b, g, each, (&own(base), name), x * g.right, format);
    }
}

// ── the bottom bar and the drawers ──────────────────────────────────────

/// Two words that stand in each other's place: `label`, lit while `here`
/// holds, sends `there` or `back`.
fn tab(
    b: &mut Builder<'_>,
    parent: NodeId,
    label: &str,
    place: (f64, f64, f64, f64),
    size: f64,
    here: &Condition,
    (there, back): (Vec<Command>, Vec<Command>),
) -> [NodeId; 2] {
    [(false, there), (true, back)].map(|(lit, commands)| {
        let tab = LOOK.tab(b, parent, label, place, (size, lit), commands);
        b.controls.get_mut(&tab).expect("a tab").show_if = Some(if lit { here.clone() } else { here.clone().negated() });
        tab
    })
}

fn footer(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let bar = LOOK.footer(b, root, g.on);
    let (size, h, t) = (g.on.pick(12.0, 13.5), g.on.foot - 8.0, g.on.pick(1.0, 1.14));
    let wide = |name: &str| 18.0 + eclipse::width(name, size);
    let enabled = sheet.address(mb::id::MB_ENABLED);
    for (name, value, x) in [("Circuit", 0.0, 14.0), ("Bands", 1.0, 74.0)] {
        let here = Condition::any_of(enabled.as_str(), &[value]);
        let there = vec![to(&enabled, value), to(DRAWER, 0.0)];
        tab(b, bar, name, (x * t, 4.0, wide(name), h), size, &here, (there, Vec::new()));
    }
    let of_one = b.add(bar, draw::frame("the circuit's", 0.0, 0.0, g.w, g.on.foot));
    only(b, of_one, several(sheet).negated());
    let of_many = b.add(bar, draw::frame("the bands'", 0.0, 0.0, g.w, g.on.foot));
    only(b, of_many, several(sheet));

    let count = sheet.address(mb::id::MB_BAND_COUNT);
    sheet.take(mb::id::MB_BAND_COUNT);
    let rows = ["One band", "2 bands", "3 bands", "4 bands", "5 bands", "6 bands"]
        .iter()
        .enumerate();
    let rows = rows
        .map(|(i, label)| Row::option(label, &count, i as f64).also(vec![to(BAND, 0.0)]))
        .collect();
    let list = LOOK.menu(b, above, "bands", 140.0, rows, None);
    let one_to_six = Some(ValueFormat::labels(mb::BAND_COUNT_LABELS));
    eclipse::footer_item(b, of_many, g.on, "", &count, (140.0 * t, 52.0 * t), Some(list), one_to_six);

    for (name, value, x) in [("Modulation", 1.0, 212.0), ("Engine", 2.0, 310.0)] {
        let here = Condition::any_of(DRAWER, &[value]);
        let place = (x * t, 4.0, wide(name), h);
        tab(
            b,
            of_many,
            name,
            place,
            size,
            &here,
            (vec![to(DRAWER, value)], vec![to(DRAWER, 0.0)]),
        );
    }
    for (name, id, says, x, w) in [
        ("Channels", "mb_channels", &CHANNELS[..], 384.0, 166.0),
        ("Oversampling", mb::id::MB_OVERSAMPLE, &OVERSAMPLING[..], 554.0, 140.0),
    ] {
        let address = sheet.address(id);
        sheet.take(id);
        let rows = options(&address, says);
        let list = LOOK.menu(b, above, name, 140.0, rows, None);
        let says = Some(ValueFormat::labels(says));
        eclipse::footer_item(b, of_many, g.on, name, &address, (x * t, w * t), Some(list), says);
    }
    let output = || {
        Some(ValueFormat {
            sign: true,
            minus: true,
            ..ValueFormat::decimals(1)
        })
    };
    let whole = || Some(ValueFormat::decimals(0));
    let (mix, out) = (g.w - g.on.pick(230.0, 262.0), g.w - g.on.pick(134.0, 152.0));
    for (bar, mix_id, out_id) in [(of_one, id::MIX, id::OUTPUT), (of_many, mb::id::MB_MIX, mb::id::MB_OUTPUT)] {
        sheet.take(mix_id);
        sheet.take(out_id);
        let (x, w) = (out - mix, g.w - out - 4.0);
        eclipse::footer_item(b, bar, g.on, "Mix", &sheet.address(mix_id), (mix, x), None, whole());
        eclipse::footer_item(b, bar, g.on, "Output", &sheet.address(out_id), (out, w), None, output());
    }
    let auto = sheet.address(mb::id::MB_AUTO_GAIN);
    sheet.take(mb::id::MB_AUTO_GAIN);
    if !g.on.touch {
        let place = (g.w - 312.0, 4.0, wide("Auto gain"), h);
        let flips = || {
            vec![Command::Toggle {
                addr: ParamAddr::new(auto.as_str()),
            }]
        };
        tab(
            b,
            of_many,
            "Auto gain",
            place,
            size,
            &Condition::on(auto.as_str()),
            (flips(), flips()),
        );
    }
}

const CHANNELS: [&str; 2] = ["Left / Right", "Mid / Side"];
const OVERSAMPLING: [&str; 6] = ["Off", "2×", "4×", "8×", "16×", "32×"];
const RENDERED: [&str; 5] = ["As live", "4× best", "8× best", "16× best", "32× best"];
const SLOPES: [&str; 6] = ["As above", "6 dB/oct", "12 dB/oct", "24 dB/oct", "36 dB/oct", "48 dB/oct"];

fn options<S: AsRef<str>>(address: &str, says: &[S]) -> Vec<Row> {
    let rows = says.iter().enumerate();
    rows.map(|(i, label)| Row::option(label.as_ref(), address, i as f64)).collect()
}

/// Drawer `value`'s panel, `h` high, with a cross that closes it; what is
/// behind it is in the shade, and closes it too.
fn tray(b: &mut Builder<'_>, g: Room, above: Above, name: &str, value: f64, h: f64) -> NodeId {
    let shut = || vec![to(DRAWER, 0.0)];
    let holder = shown_while(b, g, above.root, name, Condition::any_of(DRAWER, &[value]));
    let mut shade = draw::frame("behind", 0.0, g.head + 6.0, g.w, g.bottom - g.head - 6.0);
    shade.fills = vec![draw::solid(&at("#060606", 0.5))];
    let shade = b.add(holder, shade);
    let pressed = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        press: shut(),
        ..Interact::default()
    });
    b.controls.insert(shade, pressed);
    let (x, y, k) = g.tray();
    let place = eclipse::enlarged(b, holder, (x, y, TRAY, h), k);
    let page = LOOK.panel(b, place, name, (TRAY, h), 1.0).root;
    menus::blocks(b, page, (TRAY, h));
    menus::act(b, page, "Close", Icon::Close, (TRAY - 32.0, 30.0), shut());
    page
}

fn caption(b: &mut Builder<'_>, page: NodeId, name: &str, (x, y): (f64, f64)) {
    let quiet = set(12.0, 450.0, eclipse::DIM, TextAlign::Left);
    eclipse::text(b, page, "caption", name, (x, y), 200.0, quiet);
}

/// A thin line across a drawer.
fn rule(b: &mut Builder<'_>, page: NodeId, y: f64) {
    b.add(page, draw::rect("rule", 28.0, y, TRAY - 56.0, 1.0, hair(0.1)));
}

/// The engine's own, behind the header's sign.
fn engine(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let here = Condition::any_of(DRAWER, &[2.0]);
    for open in [false, true] {
        let sign = menus::act(
            b,
            root,
            "Engine",
            if open { Icon::Close } else { Icon::More },
            (g.w - 29.0 * g.on.apart(), g.head / 2.0),
            vec![to(DRAWER, if open { 0.0 } else { 2.0 })],
        );
        b.controls.get_mut(&sign).expect("just made").show_if = Some(if open { here.clone() } else { here.clone().negated() });
    }
    let page = tray(b, g, above, "engine", 2.0, 268.0);
    menus::window_bar(b, page, (TRAY - 28.0 - 136.0, 218.0, 136.0));
    let circuit = b.add(page, draw::frame("the circuit's", 0.0, 0.0, TRAY, 268.0));
    only(b, circuit, several(sheet).negated());
    let quiet = set(13.0, 450.0, eclipse::DIM, TextAlign::Center);
    let note = "The circuit has no settings of its own here. The splits, the oversampling and the balance are the bands'.";
    eclipse::text(b, circuit, "note", note, (TRAY / 2.0, 118.0), 760.0, quiet);

    let bands = b.add(page, draw::frame("the bands'", 0.0, 0.0, TRAY, 268.0));
    only(b, bands, several(sheet));
    for (name, id, says, x, w) in [
        (
            "Crossover",
            mb::id::MB_XOVER_MODE,
            &["Minimum phase", "Linear phase"][..],
            24.0,
            150.0,
        ),
        ("Slope", mb::id::MB_XOVER_SLOPE, &SLOPES[1..], 186.0, 122.0),
        ("Channels", "mb_channels", &CHANNELS[..], 320.0, 132.0),
        ("Oversampling", mb::id::MB_OVERSAMPLE, &OVERSAMPLING[..], 464.0, 110.0),
        ("When rendering", mb::id::MB_OFFLINE_OS, &RENDERED[..], 586.0, 122.0),
    ] {
        if !matches!(id, "mb_channels" | mb::id::MB_OVERSAMPLE) {
            sheet.take(id);
        }
        let address = sheet.address(id);
        caption(b, bands, name, (x + 4.0, 28.0));
        let list = LOOK.menu(b, above, name, f64::max(w, 150.0), options(&address, says), None);
        LOOK.choice(b, bands, name, &address, (x, 42.0, w, 32.0), Face::Raised, &[], (list, says));
    }
    sheet.take("mb_unrestricted");
    LOOK.word(
        b,
        bands,
        "Free feedback",
        &sheet.address("mb_unrestricted"),
        (728.0, 42.0, 104.0, 32.0),
    );
    rule(b, bands, 94.0);

    caption(b, bands, "Slope of each split", (28.0, 116.0));
    for split in 0..mb::MAX_CROSSOVERS {
        let id = indexed_id("mb_slope", split);
        let address = sheet.address(&id);
        sheet.take(&id);
        let list = LOOK.menu(b, above, &format!("slope {}", split + 1), 140.0, options(&address, &SLOPES), None);
        let says: Vec<String> = SLOPES.iter().map(|s| format!("{}  {s}", split + 1)).collect();
        let says: Vec<&str> = says.iter().map(String::as_str).collect();
        let place = (24.0 + 116.0 * split as f64, 132.0, 108.0, 28.0);
        let (slope, _) = LOOK.choice(
            b,
            bands,
            &format!("Slope {}", split + 1),
            &address,
            place,
            Face::Soft,
            &[],
            (list, &says),
        );
        let there = format!("step({:.1},param({}))", split as f64 + 0.5, sheet.address(mb::id::MB_BAND_COUNT));
        push(b, slope, Motion::new(Target::Opacity).input(there).range(0.35, 1.0));
    }
    for (i, (id, name, format)) in [
        (mb::id::MB_INPUT, "Input", number(1, true)),
        ("mb_input_pan", "In balance", pan()),
        ("mb_output_pan", "Out balance", pan()),
    ]
    .into_iter()
    .enumerate()
    {
        sheet.take(id);
        small(b, bands, (&sheet.address(id), name), (56.0 + 104.0 * i as f64, 205.0), format);
    }
    sheet.take("mb_bypass");
    LOOK.word(
        b,
        bands,
        "Auto gain",
        &sheet.address(mb::id::MB_AUTO_GAIN),
        (350.0, 191.0, 78.0, 28.0),
    );
    LOOK.word(
        b,
        bands,
        "Bypass all bands",
        &sheet.address("mb_bypass"),
        (440.0, 191.0, 118.0, 28.0),
    );
}

fn small(b: &mut Builder<'_>, parent: NodeId, (address, name): (&str, &str), at: (f64, f64), format: ValueFormat) -> NodeId {
    let knob = Knob {
        form: Form::Small,
        address,
        name,
        unit: "",
        at,
        radius: 20.0,
        format,
    };
    LOOK.knob(b, parent, &knob).0
}

// ── the strip ───────────────────────────────────────────────────────────

/// In a strip of the mixer: the curve, lit by its drive. As bands, each
/// one's.
fn strip() -> Drawn {
    crate::eclipse_strip::small(
        "Saturation in a strip",
        "fts.saturation.pro strip",
        46.0,
        |b, window, size| {
            let whole = |b: &mut Builder<'_>, name: &str| b.add(window, draw::frame(name, 0.0, 0.0, size.0, size.1));
            let enabled = Condition::on(format!("{NS}/{}", mb::id::MB_ENABLED));
            let one = whole(b, "circuit");
            only(b, one, enabled.clone().negated());
            let many = whole(b, "bands");
            only(b, many, enabled);
            let count = || format!("{NS}/{}", mb::id::MB_BAND_COUNT);
            let of_band = |n: usize| {
                let drive = format!("norm({NS}/{})", indexed_id(mb::id::BAND_DRIVE, n - 1));
                (drive, format!("step({:.1},param({}))", n as f64 - 1.5, count()))
            };
            let circuit = Heat::new(b, one, "heat", &format!("norm({NS}/{})", id::DRIVE), &format!("{NS}/in"), "1");
            let bands: Vec<Heat> = (1..=BANDS)
                .map(|n| {
                    let (drive, here) = of_band(n);
                    Heat::new(b, many, &format!("heat_{n}"), &drive, &format!("{NS}/band_input_{n}"), &here)
                })
                .collect();
            let all = Heat::hottest(b, many, "heat_all", &bands);
            for (holder, heat) in [(one, &circuit), (many, &all)] {
                let middle = (size.0 / 2.0, size.1 + 4.0);
                let ember = [(0.0, EMBER, 0.5), (0.5, EMBER, 0.2), (1.0, EMBER, 0.0)];
                heat.halo(b, holder, middle, (2.0, size.0 * 0.5), &ember, (0.0, 1.0));
                let hot = [(0.0, HOTTEST, 0.95), (0.5, HOT, 0.42), (1.0, HOT, 0.0)];
                heat.halo(b, holder, middle, (2.0, size.0 * 0.75), &hot, (1.2, -0.12));
            }
            b.add(window, draw::rect("line", 0.0, size.1 / 2.0 - 0.3, size.0, 0.6, hair(0.12)));
            b.add(window, draw::rect("line", size.0 / 2.0 - 0.3, 0.0, 0.6, size.1, hair(0.12)));
            curve::small(b, one, size, "", &circuit);
            for (n, heat) in bands.iter().enumerate() {
                let here = b.add(many, draw::frame("band", 0.0, 0.0, size.0, size.1));
                let there = Condition {
                    at_least: n as f64 - 0.5,
                    ..Condition::on(count())
                };
                only(b, here, there);
                curve::small(b, here, size, &format!("_band_{}", n + 1), heat);
            }
        },
        |_, _| {},
    )
}

/// The feeds a curve of how the sound is bent reads (`sat.bend`), those of
/// the circuit or of a band (`of`).
fn bent(of: &str) -> Vec<CurveInput> {
    vec![
        CurveInput::feed("transfer", format!("{NS}/transfer{of}")),
        CurveInput::feed("reach", format!("{NS}/reach{of}")),
    ]
}

/// A picture `effect-panel` draws: one of `provider`'s series.
fn pictured(
    provider: &str,
    inputs: Vec<CurveInput>,
    series: &str,
    style: PlotStyle,
    (x, y): (frame::surface::proto::Axis, PlotRange),
) -> Control {
    Control::new(ControlKind::Curve {
        provider: provider.into(),
        inputs,
        series: Some(series.into()),
        style,
        x,
        y,
    })
}

fn slotted(control: Control, role: SlotRole, nodes: impl IntoIterator<Item = NodeId>) -> Control {
    nodes.into_iter().fold(control, |c, id| c.slot(role, id.0))
}

fn between(mut control: Control, series: &str) -> Control {
    control.between = Some(CurveRef::series(series));
    control
}
