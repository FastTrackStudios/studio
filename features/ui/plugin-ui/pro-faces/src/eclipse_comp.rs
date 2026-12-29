//! The compressor in Eclipse: the whole window is what was just played,
//! with the gain taken away as a curtain of ember light over it, its curve
//! at the left on the same scale, and the controls in the dark below.

use frame::document::proto::{NodeId, Paint, Size, Stroke, StrokeAlign, StrokeCap, TextAlign};
use frame::feed::proto::{Curve, CurvePoint, ValueFormat};
use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Command, Condition, Control, ControlKind, CurveInput, CurveRef, DragMode, DragRule, HandleAxis, InputSource, Interact,
    ParamAddr, Placement, PlotRange, PlotStyle, Show, SlotRole, Uses, WheelRule, Zoom,
};
use frame::surface::proto::{Chord, EntryId};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId};

use comp::id;

use crate::eclipse::{self, Form, Knob, Screen, at, number, set};
use crate::eclipse_eq::{names, options};
use crate::eclipse_menu::{self as menus, Above, Face, Icon, Row, Wave};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

const NS: &str = "comp";
const POWER: &str = "comp/on";
/// Which drawer is open: none, the bands', the side chain's, the engine's.
const DRAWER: &str = "comp/drawer";
const PANE_SHOWN: &str = "comp/curve";
const SCALE: &str = "comp/scale";
/// The band whose controls the bands' drawer shows.
const BAND: &str = "comp/band";

/// What the scale spans, dB.
const SCALES: [f64; 3] = [30.0, 60.0, 90.0];

/// Where the window's parts are on one screen.
#[derive(Clone, Copy)]
struct Room {
    on: Screen,
    w: f64,
    head: f64,
    bottom: f64,
    /// The history ends here; the scale and the meters stand right of it.
    right: f64,
    /// 0 dB, and how far down the scale's end is.
    zero: f64,
    tall: f64,
    /// The curve's pane.
    pane: f64,
    /// How large the knobs are beside a desk's; the big ones.
    k: f64,
    big: f64,
    /// The big knobs' middles, and those of the row under them.
    row: f64,
    under: f64,
    columns: [f64; 6],
}

impl Room {
    fn new(on: Screen) -> Self {
        let (head, bottom, right, k) = (on.head, on.bottom(), on.side(118.0), on.pick(1.0, 1.28));
        let columns = if on.touch {
            [0.142, 0.292, 0.445, 0.598, 0.748, 0.888]
        } else {
            [0.142, 0.292, 0.443, 0.594, 0.744, 0.884]
        };
        Self {
            on,
            w: on.w,
            head,
            bottom,
            right,
            zero: head + 20.0,
            tall: bottom - head - 20.0,
            pane: right * 0.325,
            k,
            big: on.pick(40.0, 39.0 * k),
            row: bottom - on.pick(172.0, 214.0),
            under: bottom - on.pick(49.0, 56.0),
            columns: columns.map(|at| at * right),
        }
    }

    /// A drawer's place and size, and how large it is drawn.
    fn tray(&self) -> (f64, f64, f64, f64) {
        (14.0, self.head + 18.0, TRAY.0, TRAY.1)
    }

    fn drawers(&self) -> f64 {
        self.on.pick(1.0, 1.17)
    }
}

use crate::eclipse::EMBER;

/// The compressor's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn comp() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, comp::parameters());
        let mut scene = plugin_faces::face::canvas("Compressor", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.comp.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    let feeds = [
        ("in", "input"),
        ("out", "output"),
        ("gr", "gain_reduction"),
        ("in_trace", "input_trace"),
        ("out_trace", "output_trace"),
        ("gr_trace", "gain_reduction_trace"),
        ("beats", "beat_trace"),
        ("spectrum", "spectrum"),
        ("spectrum_key", "spectrum_sidechain"),
        ("band_1", "band_reduction_1"),
        ("band_2", "band_reduction_2"),
        ("band_3", "band_reduction_3"),
        ("band_4", "band_reduction_4"),
        ("band_5", "band_reduction_5"),
        ("band_6", "band_reduction_6"),
    ];
    Pro {
        effect: "comp",
        name: "Compressor",
        description: "Every part of the compressor: its levels and gain as they were just played, its curve, styles and timing, up to six bands, the side chain and its EQ, and the engine's own.",
        schema: effect_schemas::COMP_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::comp()],
        controls: sheet.controls,
        views: sheet.views,
        meters: feeds
            .into_iter()
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// The profile that is played with two controls of its own.
fn la2a(sheet: &Sheet) -> Condition {
    let place = comp::profiles::profile_index(comp::profiles::LA2A).map_or(2.0, |at| at as f64);
    Condition::any_of(sheet.address(id::PROFILE), &[place])
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size {
            width: g.w,
            height: g.on.h,
        };
        n.clips_content = true;
        n.fills = vec![draw::solid(eclipse::GROUND)];
    }
    sheet.local("drawer", "Drawer", &["Closed", "Bands", "Side chain", "Engine"]);
    let scales = Parameter {
        default: 1.0,
        ..Parameter::choice(ParameterId::name("scale"), "Scale", &["30 dB", "60 dB", "90 dB"])
    };
    sheet.local_as("scale", scales);
    sheet.local_as("curve", Parameter::toggle(ParameterId::name("curve"), "Curve", true));

    eclipse::well(b, root, (g.w, g.head, g.bottom));
    for i in 0..=6 {
        b.add(
            root,
            draw::rect("line", 0.0, g.zero + f64::from(i) * g.tall / 6.0 - 0.5, g.right, 1.0, hair(0.05)),
        );
    }
    let mut window = draw::frame("levels", 0.0, g.head, g.right + 2.0, g.bottom - g.head);
    window.clips_content = true;
    let window = b.add(root, window);
    // 0 dB is its middle: the scale is picked by how far it spans.
    let plot = b.add(
        window,
        draw::frame("plot", 0.0, g.zero - g.head - g.tall, g.right + 2.0, g.tall * 2.0),
    );
    history(b, g, plot);

    // A model with controls of its own has neither this curve nor these.
    let measured = la2a(sheet);
    let own = shown_while(b, g, root, "compressor", measured.clone().negated());
    pane(b, g, own);
    let open = shown_while(b, g, own, "threshold beside the curve", Condition::on(PANE_SHOWN));
    threshold(b, g, open, g.pane);
    let closed = shown_while(b, g, own, "threshold", Condition::on(PANE_SHOWN).negated());
    threshold(b, g, closed, 0.0);

    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    deck(b, g, root);
    let own = shown_while(b, g, root, "controls", measured.clone().negated());
    pane_switch(b, g, own);
    controls(b, g, sheet, own, above);
    let own = shown_while(b, g, root, "model's controls", measured);
    model(b, g, sheet, own);
    sheet.take(id::MIX);
    knob(
        b,
        root,
        sheet,
        (id::MIX, "Mix", "%"),
        (g.columns[5] + 8.0, g.row + 89.0 * g.k),
        26.0 * g.k,
        number(0, false),
    );
    scales_and_meters(b, g, root);

    eclipse::header(b, root, g.on, "Compressor", POWER);
    menus::window(b, root, g.on, "Compressor");
    footer(b, g, sheet, root, above);
    bands(b, g, sheet, above);
    side_chain(b, g, sheet, above);
    engine(b, g, sheet, root, above);
    // Menus and drawers stand over everything.
    if let Some(floating) = b.scene.node_mut(root) {
        floating.children.retain(|id| *id != above.root);
        floating.children.push(above.root);
    }
    if g.on.touch {
        eclipse::for_fingers(b);
    }
}

fn hair(alpha: f64) -> Paint {
    draw::solid(&at(eclipse::HAIR, alpha))
}

/// A frame the size of the window that is there while `when` holds.
fn shown_while(b: &mut Builder<'_>, g: Room, parent: NodeId, name: &str, when: Condition) -> NodeId {
    let holder = b.add(parent, draw::frame(name, 0.0, 0.0, g.w, g.on.h));
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(when);
    b.controls.insert(holder, shown);
    holder
}

fn spans() -> Zoom {
    Zoom::new(SCALE, SCALES.to_vec())
}

fn feed(name: &str, address: &str) -> CurveInput {
    CurveInput {
        name: name.into(),
        source: InputSource::Feed {
            id: EntryId::new(format!("{NS}/{address}")),
        },
    }
}

/// What went in, what came out and the gain between, as they were played.
fn history(b: &mut Builder<'_>, g: Room, plot: NodeId) {
    let size = (g.right + 2.0, g.tall * 2.0);
    let of = |series: &str, slots: &[(SlotRole, NodeId)]| {
        let mut control = Control::new(ControlKind::Curve {
            provider: "dynamics.history".into(),
            inputs: vec![
                feed("input", "in_trace"),
                feed("output", "out_trace"),
                feed("reduction", "gr_trace"),
                feed("beats", "beats"),
            ],
            series: Some(series.into()),
            style: PlotStyle::Area { baseline: -1000.0 },
            x: Axis::Linear { min: 0.0, max: 1.0 },
            y: PlotRange::linear(-60.0, 60.0),
        });
        control.zoom = Some(spans());
        slots.iter().fold(control, |c, (role, id)| c.slot(*role, id.0))
    };
    for (series, alpha) in [("beats", 0.05), ("bars", 0.12)] {
        let holder = b.add(plot, draw::frame(series, 0.0, 0.0, size.0, size.1));
        let line = eclipse::trace(b, holder, size, None, Some((hair(alpha), 1.0)));
        b.controls.insert(holder, of(series, &[(SlotRole::Trace, line)]));
    }
    // What was taken away: between the two.
    let holder = b.add(plot, draw::frame("going in", 0.0, 0.0, size.0, size.1));
    let taken = eclipse::trace(b, holder, size, Some(draw::solid(&at("#ff884a", 0.46))), None);
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#ffb487", 0.45)), 1.0)));
    let mut control = of("input", &[(SlotRole::Area, taken), (SlotRole::Trace, line)]);
    control.between = Some(CurveRef::series("output"));
    b.controls.insert(holder, control);

    // Where in the plot `y` of the window is, of its height.
    let down = |y: f64| (y - g.zero + g.tall) / size.1;
    let holder = b.add(plot, draw::frame("coming out", 0.0, 0.0, size.0, size.1));
    let from = down(g.head + 60.0);
    let body = draw::linear(
        180.0,
        &[
            (from, &at("#82aff0", 0.46)),
            (from + 0.6 * (1.0 - from), &at("#5a87c8", 0.2)),
            (1.0, &at("#3c5f96", 0.06)),
        ],
    );
    let area = eclipse::trace(b, holder, size, Some(body), None);
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#c8e1ff", 0.75)), 1.2)));
    b.controls
        .insert(holder, of("output", &[(SlotRole::Area, area), (SlotRole::Trace, line)]));

    // The reduction: a curtain of ember light from the top edge.
    let holder = b.add(plot, draw::frame("reduction", 0.0, 0.0, size.0, size.1));
    let curtain = draw::linear(180.0, &[(down(g.zero), &at(EMBER, 0.02)), (down(g.zero + 120.0), &at(EMBER, 0.34))]);
    let curtain = eclipse::trace(b, holder, size, Some(curtain), None);
    let light = eclipse::lit_traces(b, holder, size, (4.0, 2.5, 0.8), 1.25, |alpha| draw::solid(&at(EMBER, alpha)));
    let core = eclipse::trace(b, holder, size, None, Some((draw::solid("#ffd9c4"), 1.8)));
    let mut control = of("reduction", &[(SlotRole::Area, curtain)]);
    if let ControlKind::Curve { style, .. } = &mut control.kind {
        // Down from just over the window's top.
        *style = PlotStyle::Area { baseline: 1000.0 };
    }
    let control = light.into_iter().chain([core]).fold(control, |c, id| c.slot(SlotRole::Trace, id.0));
    b.controls.insert(holder, control);
}

fn dashed(
    name: &str,
    (x, y, w, h): (f64, f64, f64, f64),
    d: String,
    colour: &str,
    pen: f64,
    dash: [f64; 2],
) -> frame::document::proto::Node {
    let mut n = draw::path(name, x, y, w, h, d, draw::solid(colour));
    n.fills.clear();
    n.stroke = Stroke {
        paints: vec![draw::solid(colour)],
        weight: pen,
        align: StrokeAlign::Center,
        cap: StrokeCap::None,
        dash_pattern: dash.to_vec(),
        ..Stroke::default()
    };
    n
}

/// The curve, on the history's own scale, lit up to where the level is.
fn pane(b: &mut Builder<'_>, g: Room, own: NodeId) {
    let holder = shown_while(b, g, own, "curve", Condition::on(PANE_SHOWN));
    let tall = g.bottom - g.head;
    let mut window = draw::frame("pane", 0.0, g.head, g.pane, tall);
    window.clips_content = true;
    let window = b.add(holder, window);
    b.add(
        window,
        draw::rect("ground", 0.0, 0.0, g.pane, tall, draw::solid(&at("#090d18", 0.9))),
    );
    // Its middle is 0 dB in and 0 dB out.
    let size = (g.pane * 2.0, g.tall * 2.0);
    let plot = b.add(window, draw::frame("plot", 0.0, g.zero - g.head - g.tall, size.0, size.1));
    let level = Axis::Linear { min: -60.0, max: 60.0 };
    let zoom = Zoom { across: true, ..spans() };
    let inputs = || {
        let param = |name: &str, id: &str| CurveInput::param(name, format!("{NS}/{id}"));
        vec![
            param("threshold", id::THRESHOLD),
            param("ratio", id::RATIO),
            param("knee", id::KNEE),
            param("range", id::RANGE),
            param("mode", id::MODE),
        ]
    };
    let curve = |b: &mut Builder<'_>, series: &str, slots: Vec<(SlotRole, NodeId)>, holder: NodeId, more: Vec<CurveInput>| {
        let mut inputs = inputs();
        inputs.extend(more);
        let mut control = Control::new(ControlKind::Curve {
            provider: "comp.transfer".into(),
            inputs,
            series: Some(series.into()),
            style: PlotStyle::Line,
            x: level.clone(),
            y: PlotRange::linear(-60.0, 60.0),
        });
        control.zoom = Some(zoom.clone());
        b.controls
            .insert(holder, slots.into_iter().fold(control, |c, (role, id)| c.slot(role, id.0)));
    };
    let live = || {
        let stream = |name: &str, of: &str| CurveInput::stream(name, format!("{NS}/{of}"));
        vec![stream("level", "in"), stream("reduction", "gr"), stream("marker", "in")]
    };
    let frame = |b: &mut Builder<'_>, name: &str| b.add(plot, draw::frame(name, 0.0, 0.0, size.0, size.1));

    // Light where the threshold is, and a line down through it.
    let holder = frame(b, "where it begins");
    let reach = (300.0, size.1 * 2.0);
    let mark = b.add(holder, draw::frame("mark", 0.0, 0.0, reach.0, reach.1));
    let glow = draw::radial(&[(0.0, &at(eclipse::BLUE, 0.14 * eclipse::GLOW)), (1.0, &at(eclipse::BLUE, 0.0))]);
    b.add(mark, draw::circle("light", reach.0 / 2.0, reach.1 / 2.0, 150.0, glow));
    let line = format!("M {0} 0 V {1}", reach.0 / 2.0, reach.1);
    b.add(
        mark,
        dashed(
            "line",
            (0.0, 0.0, reach.0, reach.1),
            line,
            &at(eclipse::HAIR, 0.16),
            1.0,
            [2.0, 5.0],
        ),
    );
    let threshold = CurveInput::param("marker", format!("{NS}/{}", id::THRESHOLD));
    curve(b, "transfer", vec![(SlotRole::Marker, mark)], holder, vec![threshold]);

    let holder = frame(b, "unity");
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(eclipse::HAIR, 0.16)), 1.0)));
    if let Some(n) = b.scene.node_mut(line) {
        n.stroke.dash_pattern = vec![2.0, 5.0];
    }
    curve(b, "unity", vec![(SlotRole::Trace, line)], holder, Vec::new());
    let holder = frame(b, "transfer");
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(eclipse::RIM, 0.5)), 2.0)));
    curve(b, "transfer", vec![(SlotRole::Trace, line)], holder, Vec::new());
    let holder = frame(b, "lit");
    let mut slots: Vec<(SlotRole, NodeId)> = eclipse::lit_traces(b, holder, size, (5.0, 3.0, 1.0), 1.4, |alpha| {
        draw::solid(&at(eclipse::BLUE, alpha))
    })
    .into_iter()
    .map(|id| (SlotRole::Trace, id))
    .collect();
    slots.push((
        SlotRole::Trace,
        eclipse::trace(b, holder, size, None, Some((draw::solid("#eaf5ff"), 2.2))),
    ));
    curve(b, "lit", slots, holder, live());
    let holder = frame(b, "now");
    let dot = b.add(holder, draw::frame("dot", size.0 / 2.0 - 24.0, size.1 / 2.0 - 24.0, 48.0, 48.0));
    b.add(dot, eclipse::soft_dot("light", (24.0, 24.0), 9.0, 2.5, eclipse::BLUE, 1.0));
    b.add(dot, draw::circle("bead", 24.0, 24.0, 3.6, draw::solid(eclipse::WHITE)));
    curve(b, "now", vec![(SlotRole::Marker, dot)], holder, live());

    // At its loud end, a ring that is pulled down for more.
    let holder = frame(b, "ratio");
    const RING: f64 = 28.0;
    let ring = b.add(holder, draw::frame("ring", 0.0, 0.0, RING, RING));
    let grip = b.add(ring, draw::frame("Ratio", 0.0, 0.0, RING, RING));
    let c = RING / 2.0;
    b.add(grip, eclipse::soft_dot("halo", (c, c), 10.0, 2.5, eclipse::BLUE, 0.5));
    b.add(grip, draw::circle("ring", c, c, 7.85, draw::solid(eclipse::ICE)));
    b.add(grip, draw::circle("disc", c, c, 6.15, draw::solid(eclipse::GROUND)));
    let flat = || HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 });
    let ratio = Binding::param(format!("{NS}/{}", id::RATIO));
    let pulled = DragRule {
        chord: Chord::NONE,
        mode: DragMode::Wheel { per_px: -1.0 / 260.0 },
        when: None,
    };
    let control = Control::new(ControlKind::Handle {
        x: None,
        y: None,
        wheel: Some(ratio),
        x_map: flat(),
        y_map: flat(),
    })
    .interacting(Interact {
        drag: vec![pulled],
        ..Interact::default()
    });
    b.controls.insert(grip, control);
    curve(
        b,
        "transfer",
        vec![(SlotRole::Marker, ring)],
        holder,
        vec![CurveInput::constant("marker", -3.0)],
    );

    b.add(window, draw::rect("edge", g.pane - 1.0, 0.0, 1.0, tall, hair(0.16)));
}

/// Opens and shuts the curve's pane.
fn pane_switch(b: &mut Builder<'_>, g: Room, own: NodeId) {
    for open in [false, true] {
        let commands = vec![Command::Set {
            addr: ParamAddr::new(PANE_SHOWN),
            value: f64::from(u8::from(!open)),
        }];
        let switch = menus::labelled(
            b,
            own,
            "Curve",
            if open { Icon::Left } else { Icon::Right },
            (14.0, g.head + 14.0, g.on.pick(82.0, 100.0), g.on.pick(28.0, 34.0)),
            commands,
        );
        let shown = Condition::on(PANE_SHOWN);
        b.controls.get_mut(&switch).expect("a button").show_if = Some(if open { shown } else { shown.negated() });
    }
}

/// The threshold, a line across the levels with a handle at its end; the
/// wheel over it moves it too.
fn threshold(b: &mut Builder<'_>, g: Room, parent: NodeId, from: f64) {
    let mut window = draw::frame("levels", 0.0, g.head, g.right + 12.0, g.bottom - g.head);
    window.clips_content = true;
    let window = b.add(parent, window);
    let plot = b.add(
        window,
        draw::frame("plot", 0.0, g.zero - g.head - g.tall, g.right + 12.0, g.tall * 2.0),
    );
    let side = g.on.pick(26.0, 40.0);
    let w = g.right + 12.0 - from;
    let grip = b.add(plot, draw::frame("Threshold", from, g.tall - side / 2.0, w, side));
    let end = w - 12.0 - 14.0;
    b.add(
        grip,
        dashed(
            "line",
            (0.0, 0.0, w, side),
            format!("M 0 {0} H {end}", side / 2.0),
            &at(eclipse::ICE, 0.75),
            1.2,
            [5.0, 5.0],
        ),
    );
    let ring = b.add(grip, draw::frame("handle", w - 12.0 - 10.0 - side / 2.0, 0.0, side, side));
    let drawn = eclipse::handle(b, ring, g.on, side, "", eclipse::BLUE);
    if let Some(n) = b.scene.node_mut(drawn.picked) {
        n.visible = false;
    }
    let address = ParamAddr::new(format!("{NS}/{}", id::THRESHOLD));
    let mut control = Control::new(ControlKind::Handle {
        x: None,
        y: Some(Binding::param(address.0.clone())),
        wheel: Some(Binding::param(address.0.clone())),
        x_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
        y_map: HandleAxis::new(Axis::Linear { min: -60.0, max: 60.0 }),
    })
    .interacting(Interact {
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode: DragMode::YOnly,
            when: None,
        }],
        wheel: vec![WheelRule {
            chord: Chord::NONE,
            target: address,
            step: 0.5 / 60.0,
            when: None,
        }],
        ..Interact::default()
    });
    control.zoom = Some(spans());
    b.controls.insert(grip, control);
}

/// The dark the controls stand in.
fn deck(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let top = g.row - g.big - g.on.pick(27.0, 34.0);
    let night = |alpha: f64| at(eclipse::GROUND, alpha);
    let fall = draw::linear(
        180.0,
        &[(0.0, &night(0.0)), (0.16, &night(0.72)), (0.4, &night(0.93)), (1.0, &night(0.97))],
    );
    b.add(root, draw::rect("deck", 0.0, top, g.right + 4.0, g.bottom - top, fall));
}

/// A knob for parameter `id`, already taken.
fn knob(
    b: &mut Builder<'_>,
    parent: NodeId,
    sheet: &Sheet,
    (id, name, unit): (&str, &str, &str),
    at: (f64, f64),
    radius: f64,
    format: ValueFormat,
) -> NodeId {
    let address = sheet.address(id);
    eclipse::knob(
        b,
        parent,
        &Knob {
            form: Form::Cap,
            address: &address,
            name,
            unit,
            at,
            radius,
            format,
            colour: eclipse::BLUE,
        },
    )
    .0
}

fn plain() -> ValueFormat {
    ValueFormat {
        decimals: None,
        short: true,
        ..number(0, false)
    }
}

/// What a waveshaper does to a sine, by its place in the contract.
const WAVES: [Wave; 7] = [
    Wave::Rounded,
    Wave::Uneven,
    Wave::Square,
    Wave::Bright,
    Wave::Cubic,
    Wave::Clipped,
    Wave::Leaning,
];
const CHARACTERS: [&str; 7] = ["Tape", "Tube", "Transistor", "Bright", "Cubic", "Clip", "Asymmetric"];

fn controls(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, own: NodeId, above: Above) {
    let [a, ratio, middle, attack, release, side] = g.columns;
    // The level now, round the threshold's knob.
    let reach = g.big + 10.0;
    let ring = b.add(own, draw::frame("level", a - reach, g.row - reach, reach * 2.0, reach * 2.0));
    let mut arc = draw::frame("arc", 0.0, 0.0, reach * 2.0, reach * 2.0);
    arc.fills = vec![draw::solid(&at(eclipse::BLUE, 0.5))];
    arc.stroke = Stroke {
        paints: vec![draw::solid("#00000000")],
        weight: 2.0,
        ..Stroke::default()
    };
    let arc = b.add(ring, arc);
    let kind = ControlKind::Gauge {
        sweep_degrees: 270.0,
        floor_db: -60.0,
        ceiling_db: 0.0,
    };
    b.controls.insert(
        ring,
        Control::new(kind)
            .bound(Binding::stream(format!("{NS}/in")))
            .slot(SlotRole::ValueArc, arc.0),
    );

    for (id, name, unit, x, format) in [
        (id::THRESHOLD, "Threshold", "dB", a, number(1, false)),
        (
            id::RATIO,
            "Ratio",
            ": 1",
            ratio,
            number(1, false).mark(comp::RATIO_INFINITY_SENTINEL, "∞"),
        ),
    ] {
        sheet.take(id);
        let made = knob(b, own, sheet, (id, name, unit), (x, g.row), g.big, format);
        let bound = b.controls.get_mut(&made).and_then(|c| c.binding.as_mut());
        if let (id::RATIO, Some(bound)) = (id, bound) {
            bound.curve = ratio_curve();
        }
    }
    for (id, name, sync, note, x) in [
        (id::ATTACK, "Attack", id::ATTACK_SYNC, id::ATTACK_NOTE, attack),
        (id::RELEASE, "Release", id::RELEASE_SYNC, id::RELEASE_NOTE, release),
    ] {
        sheet.take(id);
        let free = knob(b, own, sheet, (id, name, "ms"), (x, g.row), g.big, plain());
        b.controls.get_mut(&free).expect("a knob").show_if = Some(Condition::on(sheet.address(sync)).negated());
        // In time with the song its length is a note.
        let held = knob(b, own, sheet, (note, name, "note"), (x, g.row), g.big, ValueFormat::default());
        b.controls.get_mut(&held).expect("a knob").show_if = Some(Condition::on(sheet.address(sync)));
    }
    sheet.take(id::MAKEUP);
    knob(
        b,
        own,
        sheet,
        (id::MAKEUP, "Gain", "dB"),
        (side + 8.0, g.row - 14.0 * g.k),
        26.0 * g.k,
        number(1, true),
    );
    for (id, x, y) in [
        (id::AUTO_RELEASE, release + g.big * 0.72 + 4.0, g.row - g.big - 3.0),
        (id::AUTO_MAKEUP, side + 8.0 + 26.0 * g.k * 0.72 + 5.0, g.row - 39.0 * g.k - 3.0),
    ] {
        sheet.take(id);
        menus::word(b, own, "Auto", &sheet.address(id), (x, y, 30.0, 20.0));
    }

    let (style, character) = (sheet.address(id::STYLE), sheet.address(id::CHARACTER));
    let rows = options(sheet, id::STYLE, &style);
    sheet.take(id::STYLE);
    let list = menus::menu(b, above, "styles", 150.0, rows, None);
    menus::choice(
        b,
        own,
        "Style",
        &style,
        (middle - 64.0 * g.k, g.row - 24.0 * g.k, 128.0 * g.k, 36.0 * g.k),
        Face::Main,
        &[],
        (list, &[]),
    );
    sheet.take(id::CHARACTER);
    let icons = WAVES.map(Icon::Wave);
    let rows = CHARACTERS.iter().zip(icons).enumerate();
    let rows = rows
        .map(|(i, (name, icon))| Row::option(name, &character, i as f64).with(icon))
        .collect();
    let list = menus::menu(b, above, "characters", 140.0, rows, None);
    menus::choice(
        b,
        own,
        "Character",
        &character,
        (middle - 64.0 * g.k, g.row + 22.0 * g.k, 128.0 * g.k, 28.0 * g.k),
        Face::Soft,
        &icons,
        (list, &CHARACTERS),
    );

    for (id, name, x, format) in [
        (id::KNEE, "Knee", a, ValueFormat::decimals(0)),
        (id::RANGE, "Range", ratio, ValueFormat::decimals(0)),
        (id::DRIVE, "Drive", middle, ValueFormat::decimals(0)),
        (id::LOOKAHEAD, "Lookahead", attack, ValueFormat::decimals(1)),
        (id::HOLD, "Hold", release, ValueFormat::decimals(0)),
    ] {
        sheet.take(id);
        let free = beside(b, own, sheet, (id, name), ((x - 32.0 * g.k, g.under), 15.0 * g.k), format);
        if id == id::HOLD {
            let timed = Condition::on(sheet.address(id::HOLD_SYNC));
            b.controls.get_mut(&free).expect("a knob").show_if = Some(timed.clone().negated());
            let held = beside(
                b,
                own,
                sheet,
                (id::HOLD_NOTE, name),
                ((x - 32.0 * g.k, g.under), 15.0 * g.k),
                ValueFormat::default(),
            );
            b.controls.get_mut(&held).expect("a knob").show_if = Some(timed);
        }
    }
}

fn beside(
    b: &mut Builder<'_>,
    parent: NodeId,
    sheet: &Sheet,
    (id, name): (&str, &str),
    (at, radius): ((f64, f64), f64),
    format: ValueFormat,
) -> NodeId {
    let address = sheet.address(id);
    eclipse::knob(
        b,
        parent,
        &Knob {
            form: Form::Beside,
            address: &address,
            name,
            unit: "",
            at,
            radius,
            format,
            colour: eclipse::BLUE,
        },
    )
    .0
}

/// The measured model's two controls, in the others' place.
fn model(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, own: NodeId) {
    for (id, name, x) in [
        (id::LA2A_PEAK_REDUCTION, "Peak reduction", g.columns[1]),
        (id::LA2A_GAIN, "Gain", g.columns[3]),
    ] {
        sheet.take(id);
        knob(b, own, sheet, (id, name, "%"), (x, g.row), g.big, number(0, false));
    }
}

/// The scale, the reduction's meter hanging from 0 dB and the output's, each
/// with its peak over it.
fn scales_and_meters(b: &mut Builder<'_>, g: Room, root: NodeId) {
    for i in 0..6 {
        let y = g.zero + f64::from(i) * g.tall / 6.0;
        let names: Vec<String> = SCALES
            .iter()
            .map(|s| {
                if i == 0 {
                    "0".into()
                } else {
                    format!("−{:.0}", s * f64::from(i) / 6.0)
                }
            })
            .collect();
        let holder = b.add(root, draw::frame("level", g.on.side(84.0) - 40.0, y - 8.0, 40.0, 16.0));
        let colour = if i == 0 { eclipse::TEXT } else { eclipse::SCALE };
        let value = eclipse::text(
            b,
            holder,
            "value",
            "",
            (40.0, 8.0),
            40.0,
            eclipse::Type {
                track: eclipse::FIGURES,
                ..set(11.5, 450.0, colour, TextAlign::Right)
            },
        );
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let control = Control::new(ControlKind::Readout)
            .bound(Binding::param(SCALE))
            .formatted(ValueFormat::labels(&names))
            .slot(SlotRole::Value, value.0);
        b.controls.insert(holder, control);
    }
    let place = |x: f64| (x, g.zero, g.tall);
    let shown = eclipse::Span {
        floor: -60.0,
        zoom: Some(spans()),
        cut: 12.0,
    };
    eclipse::reduction(b, root, &format!("{NS}/gr"), place(g.on.side(71.0) + 10.0), &shown);
    eclipse::peak(b, root, &format!("{NS}/gr"), (g.on.side(71.0) + 10.0, g.head + 4.0), EMBER, true);
    for (channel, x) in [(0, g.on.side(32.0) + 5.0), (1, g.on.side(32.0) + 14.0)] {
        eclipse::level(b, root, &format!("{NS}/out"), channel, place(x), &shown);
    }
    eclipse::peak(
        b,
        root,
        &format!("{NS}/out"),
        (g.on.side(32.0) + 9.0, g.head + 4.0),
        eclipse::TEXT,
        false,
    );
}

/// Opens drawer `value`, and closes it while it is open.
fn drawer(b: &mut Builder<'_>, g: Room, bar: NodeId, name: &str, value: f64, x: f64) {
    let size = g.on.pick(12.0, 13.5);
    let w = 18.0 + eclipse::width(name, size);
    for open in [false, true] {
        let here = Condition::any_of(DRAWER, &[value]);
        let commands = vec![Command::Set {
            addr: ParamAddr::new(DRAWER),
            value: if open { 0.0 } else { value },
        }];
        let tab = menus::tab(b, bar, name, (x, 4.0, w, g.on.foot - 8.0), size, open, commands);
        b.controls.get_mut(&tab).expect("a tab").show_if = Some(if open { here } else { here.negated() });
    }
}

fn footer(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let bar = eclipse::footer(b, root, g.on);
    drawer(b, g, bar, "Bands", 1.0, 14.0);
    drawer(b, g, bar, "Side chain", 2.0, 108.0);
    let (mode, over) = (sheet.address(id::MODE), sheet.address(id::OVERSAMPLING));
    sheet.take(id::MODE);
    sheet.take(id::OVERSAMPLING);
    let lists: [(&str, &str, f64, f64, &[&str]); 3] = [
        ("Mode", &mode, 232.0, 136.0, &MODES),
        ("Oversampling", &over, 376.0, 140.0, &["Off", "2×", "4×", "8×"]),
        ("Scale", SCALE, 532.0, 120.0, &["30 dB", "60 dB", "90 dB"]),
    ];
    for (name, address, x, w, says) in lists {
        let rows = says
            .iter()
            .enumerate()
            .map(|(i, label)| Row::option(label, address, i as f64))
            .collect();
        let list = menus::menu(b, above, name, 140.0, rows, None);
        let item = eclipse::footer_item(b, bar, g.on, name, address, (x, w), Some(list), None);
        b.controls.get_mut(&item).expect("an item").format = Some(ValueFormat::labels(says));
    }
    sheet.take(id::OUTPUT_LEVEL);
    eclipse::footer_item(
        b,
        bar,
        g.on,
        "Output",
        &sheet.address(id::OUTPUT_LEVEL),
        (g.w - 172.0, 158.0),
        None,
        Some(ValueFormat {
            sign: true,
            minus: true,
            ..ValueFormat::decimals(1)
        }),
    );
}

const MODES: [&str; 4] = ["Down", "Up", "Expand down", "Expand up"];
const KEYS: [&str; 2] = ["Own signal", "Side chain"];

/// A drawer's size, and where it stands: over the levels, clear of the knobs.
const TRAY: (f64, f64) = (876.0, 304.0);

/// Drawer `value`'s panel, with a cross that closes it.
fn tray(b: &mut Builder<'_>, g: Room, above: Above, name: &str, value: f64) -> NodeId {
    let holder = eclipse::enlarged(b, above.root, g.tray(), g.drawers());
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(Condition::any_of(DRAWER, &[value]));
    b.controls.insert(holder, shown);
    let page = eclipse::panel(b, holder, name, TRAY, 1.0).root;
    // What is behind it is not touched through it.
    menus::blocks(b, page, TRAY);
    menus::act(
        b,
        page,
        "Close",
        Icon::Close,
        (TRAY.0 - 32.0, 30.0),
        vec![Command::Set {
            addr: ParamAddr::new(DRAWER),
            value: 0.0,
        }],
    );
    page
}

fn caption(b: &mut Builder<'_>, page: NodeId, name: &str, (x, y): (f64, f64)) {
    eclipse::text(
        b,
        page,
        "caption",
        name,
        (x, y),
        200.0,
        set(12.0, 450.0, eclipse::DIM, TextAlign::Left),
    );
}

/// A raised choice of parameter `id`, `says` its options' names (or its own).
fn pick(
    b: &mut Builder<'_>,
    sheet: &mut Sheet,
    (page, above): (NodeId, Above),
    name: &str,
    id: &str,
    at: (f64, f64, f64, f64),
    says: &[&str],
) -> NodeId {
    let address = sheet.address(id);
    let rows = if says.is_empty() {
        options(sheet, id, &address)
    } else {
        says.iter()
            .enumerate()
            .map(|(i, label)| Row::option(label, &address, i as f64))
            .collect()
    };
    sheet.take(id);
    let list = menus::menu(b, above, name, at.2.max(150.0), rows, None);
    menus::choice(b, page, name, &address, at, Face::Raised, &[], (list, says)).0
}

/// The graph of a drawer: a spectrum behind what is set over it.
const GRAPH: (f64, f64, f64, f64) = (26.0, 66.0, 480.0, 210.0);

fn across() -> Axis {
    Axis::Log {
        f_min: 20.0,
        f_max: 20_000.0,
    }
}

fn graph(b: &mut Builder<'_>, page: NodeId, stream: &str) -> NodeId {
    let (x, y, w, h) = GRAPH;
    let mut ground = eclipse::round(draw::frame("graph", x, y, w, h), 14.0);
    ground.fills = vec![draw::solid(&at(eclipse::GROUND, 0.7))];
    ground.clips_content = true;
    let ground = b.add(page, ground);
    for hz in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
        let u = across().to_unit(hz) * w;
        b.add(ground, draw::rect("line", u - 0.5, 0.0, 1.0, h, hair(0.05)));
        if [100.0, 1000.0, 10_000.0].contains(&hz) {
            let name = if hz < 1000.0 {
                "100"
            } else if hz < 10_000.0 {
                "1k"
            } else {
                "10k"
            };
            eclipse::text(
                b,
                ground,
                "frequency",
                name,
                (u, h - 11.0),
                40.0,
                set(10.5, 450.0, eclipse::FAINT, TextAlign::Center),
            );
        }
    }
    let holder = b.add(ground, draw::frame("spectrum", 0.0, 0.0, w, h));
    let body = draw::linear(180.0, &[(0.15, "#78a5e14d"), (0.55, "#5f8ccd2b"), (1.0, "#466eaa0d")]);
    let area = eclipse::trace(b, holder, (w, h), Some(body), None);
    let line = eclipse::trace(b, holder, (w, h), None, Some((draw::solid("#aacdfa6b"), 1.0)));
    let mut control = Control::new(ControlKind::Plot {
        style: PlotStyle::Line,
        x: across(),
        y: PlotRange::linear(-90.0, 0.0),
    })
    .bound(Binding::stream(format!("{NS}/{stream}")))
    .slot(SlotRole::Area, area.0)
    .slot(SlotRole::Trace, line.0);
    control.to_edges = true;
    b.controls.insert(holder, control);
    ground
}

/// Up to six bands: how many and where they meet, over the spectrum, and
/// one's own controls beside it.
fn bands(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, above: Above) {
    let page = tray(b, g, above, "bands", 1.0);
    pick(
        b,
        sheet,
        (page, above),
        "Bands",
        "bands",
        (26.0, 20.0, 112.0, 32.0),
        &["One band", "2 bands", "3 bands", "4 bands", "5 bands", "6 bands"],
    );
    pick(b, sheet, (page, above), "Phase", "phase", (146.0, 20.0, 118.0, 32.0), &[]);
    let used = sheet.address("bands");
    let at_least = |n: usize| Condition {
        at_least: n as f64 - 0.5,
        ..Condition::on(&*used)
    };

    let ground = graph(b, page, "spectrum");
    let (_, _, w, h) = GRAPH;
    const BOX: f64 = 26.0;
    for split in 0..comp::CROSSOVERS.len() {
        let id = comp::band_id("split", split);
        sheet.take(&id);
        let grip = b.add(
            ground,
            draw::frame(&format!("Crossover {}", split + 1), (w - BOX) / 2.0, 0.0, BOX, h),
        );
        b.add(
            grip,
            draw::rect("line", BOX / 2.0 - 0.6, 0.0, 1.2, h, draw::solid(&at(eclipse::ICE, 0.6))),
        );
        let ring = b.add(grip, draw::frame("handle", 0.0, h * 0.34, BOX, BOX));
        let drawn = eclipse::handle(b, ring, g.on, BOX, "", eclipse::WHITE);
        if let Some(n) = b.scene.node_mut(drawn.picked) {
            n.visible = false;
        }
        let mut control = Control::new(ControlKind::Handle {
            x: Some(Binding::param(sheet.address(&id))),
            y: None,
            wheel: None,
            x_map: HandleAxis::new(across()),
            y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
        })
        .interacting(Interact {
            drag: vec![DragRule {
                chord: Chord::NONE,
                mode: DragMode::XOnly,
                when: None,
            }],
            ..Interact::default()
        });
        for id in drawn.tinted {
            control = control.slot(SlotRole::Tint, id.0);
        }
        control.tint = eclipse::hues(20.0, 20_000.0);
        control.tint_shades = true;
        control.show_if = Some(at_least(split + 1));
        b.controls.insert(grip, control);
    }

    // The bands there are, each with what it takes away under its number.
    let left = 530.0;
    let labels: Vec<String> = (1..=6).map(|n| n.to_string()).collect();
    sheet.local("band", "Band", &labels.iter().map(String::as_str).collect::<Vec<_>>());
    for (n, label) in labels.iter().enumerate() {
        let holder = b.add(page, draw::frame("band", left + 54.0 * n as f64, 62.0, 50.0, 36.0));
        let mut there = Control::new(ControlKind::Readout);
        there.show_if = Some(at_least(n));
        b.controls.insert(holder, there);
        for lit in [false, true] {
            let commands = vec![Command::Set {
                addr: ParamAddr::new(BAND),
                value: n as f64,
            }];
            let tab = menus::tab(b, holder, label, (0.0, 0.0, 50.0, 28.0), 12.0, lit, commands);
            let here = Condition::any_of(BAND, &[n as f64]);
            b.controls.get_mut(&tab).expect("a tab").show_if = Some(if lit { here } else { here.negated() });
        }
        eclipse::taken(b, holder, &format!("{NS}/band_{}", n + 1), (6.0, 31.0, 38.0));
    }

    for n in 0..6 {
        for field in BAND_FIELDS {
            sheet.take(&comp::band_id(&format!("mb_{field}"), n));
        }
    }
    let own = |field: &str| format!("{NS}/mb_{field}_{{n}}");
    let each = b.add(page, draw::frame("band {n}", 0.0, 0.0, TRAY.0, TRAY.1));
    let mut one = Control::new(ControlKind::Repeat {
        first: 1,
        count: 6,
        used: None,
    });
    one.uses = Some(Uses {
        when: vec![Condition::place(BAND)],
        ..Uses::default()
    });
    b.controls.insert(each, one);
    let styles = names(&contract(sheet, id::STYLE));
    let styles: Vec<&str> = styles.iter().map(String::as_str).collect();
    for (name, field, says, x) in [
        ("Style", "style", styles.as_slice(), left),
        ("Mode", "mode", &MODES[..], left + 110.0),
        ("Key", "scsrc", &KEYS[..], left + 220.0),
    ] {
        let address = own(field);
        let rows = says
            .iter()
            .enumerate()
            .map(|(i, label)| Row::option(label, &address, i as f64))
            .collect();
        let list = menus::menu(b, above, name, 150.0, rows, Some(each));
        menus::choice(b, each, name, &address, (x, 108.0, 106.0, 28.0), Face::Raised, &[], (list, says));
    }
    let first: [(&str, &str, ValueFormat); 5] = [
        ("threshold", "Threshold", number(1, false)),
        ("ratio", "Ratio", number(1, false).mark(comp::RATIO_INFINITY_SENTINEL, "∞")),
        ("attack", "Attack", plain()),
        ("release", "Release", plain()),
        ("knee", "Knee", number(0, false)),
    ];
    let second: [(&str, &str, ValueFormat); 4] = [
        ("range", "Range", number(0, false)),
        ("mix", "Mix", number(0, false)),
        ("schp", "Key from", plain().mark(20.0, "Off")),
        ("sclp", "Key to", plain().mark(20.0, "Off")),
    ];
    for (row, y) in [(&first[..], 170.0), (&second[..], 234.0)] {
        for (i, (field, name, format)) in row.iter().enumerate() {
            let at = (left + 30.0 + 66.0 * i as f64, y);
            let k = Knob {
                form: Form::Small,
                address: &own(field),
                name,
                unit: "",
                at,
                radius: 17.0,
                format: format.clone(),
                colour: eclipse::BLUE,
            };
            let (made, _) = eclipse::knob(b, each, &k);
            let bound = b.controls.get_mut(&made).and_then(|c| c.binding.as_mut());
            if let ("ratio", Some(bound)) = (*field, bound) {
                bound.curve = ratio_curve();
            }
        }
    }
    for (i, (field, name)) in [("solo", "Solo"), ("mute", "Mute"), ("bypass", "Bypass")].into_iter().enumerate() {
        menus::word(b, each, name, &own(field), (left + 262.0, 214.0 + 24.0 * i as f64, 60.0, 24.0));
    }
}

const BAND_FIELDS: [&str; 15] = comp::BAND_PARAMS;

/// Parameter `id` as the contract has it.
fn contract(sheet: &Sheet, id: &str) -> Parameter {
    crate::kit::contract(sheet, id)
}

/// What the compressor listens to: the key, its level and its own EQ.
fn side_chain(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, above: Above) {
    let page = tray(b, g, above, "side chain", 2.0);
    pick(b, sheet, (page, above), "Key", id::SC_SOURCE, (26.0, 20.0, 128.0, 32.0), &KEYS);
    sheet.take(id::SC_AUDITION);
    menus::switch(
        b,
        page,
        "Hear the key",
        Icon::Listen,
        &sheet.address(id::SC_AUDITION),
        (178.0, 36.0),
    );
    let off = |at: f64| ValueFormat::default().mark(at, "Off");
    for (id, name, x, format) in [
        (
            id::SC_LEVEL,
            "Level",
            228.0,
            ValueFormat {
                sign: true,
                ..ValueFormat::decimals(1)
            },
        ),
        (id::SIDECHAIN_HIGH_PASS, "From", 352.0, off(20.0)),
        (id::SIDECHAIN_LOW_PASS, "To", 476.0, off(20.0)),
    ] {
        sheet.take(id);
        beside(b, page, sheet, (id, name), ((x, 36.0), 15.0), format);
    }

    let ground = graph(b, page, "spectrum_key");
    let (_, _, w, h) = GRAPH;
    b.add(
        ground,
        draw::rect("zero", 0.0, h / 2.0 - 0.5, w, 1.0, draw::solid(&at(eclipse::RIM, 0.24))),
    );
    let slopes = format!("@lookup{{values ({})}}", comp::SC_SLOPES.join(" "));
    let mut inputs = Vec::new();
    for band in 0..comp::SC_EQ_BANDS {
        for base in [id::SC_SHAPE, id::SC_FREQ, id::SC_GAIN, id::SC_Q, id::SC_ON, id::SC_SLOPE] {
            sheet.take(&comp::band_id(base, band));
        }
        let n = band + 1;
        for (input, base) in [
            ("shape", id::SC_SHAPE),
            ("freq", id::SC_FREQ),
            ("gain", id::SC_GAIN),
            ("q", id::SC_Q),
            ("on", id::SC_ON),
        ] {
            inputs.push(CurveInput::param(
                format!("b{n}_{input}"),
                sheet.address(&comp::band_id(base, band)),
            ));
        }
        let slope = sheet.view(&format!("sc_slope_{n}"), &comp::band_id(id::SC_SLOPE, band), &slopes, (12.0, 96.0));
        inputs.push(CurveInput::param(format!("b{n}_slope"), slope));
    }
    const MOST: f64 = 27.0;
    let sum = b.add(ground, draw::frame("response", 0.0, 0.0, w, h));
    let light = eclipse::lit_traces(b, sum, (w, h), (4.0, 2.5, 0.7), 1.25, |alpha| {
        let hues = eclipse::hues(20.0, 20_000.0);
        let last = (hues.len() - 1) as f64;
        let stops: Vec<(f64, String)> = hues
            .iter()
            .enumerate()
            .step_by(4)
            .map(|(i, hue)| (i as f64 / last, at(hue, alpha)))
            .collect();
        draw::linear(90.0, &stops.iter().map(|(u, c)| (*u, c.as_str())).collect::<Vec<_>>())
    });
    let core = eclipse::trace(b, sum, (w, h), None, Some((draw::solid(eclipse::BRIGHT), 2.0)));
    let control = Control::new(ControlKind::Curve {
        provider: "eq.response".into(),
        inputs,
        series: Some("sum".into()),
        style: PlotStyle::Line,
        x: across(),
        y: PlotRange::linear(-MOST, MOST),
    });
    b.controls.insert(
        sum,
        light.into_iter().chain([core]).fold(control, |c, id| c.slot(SlotRole::Trace, id.0)),
    );

    const BOX: f64 = 26.0;
    let own = |base: &str| format!("{NS}/{base}_{{n}}");
    let gainless = || Condition::any_of(own(id::SC_SHAPE), &[3.0, 4.0]);
    let each = b.add(ground, draw::frame("key band {n}", 0.0, 0.0, w, h));
    b.controls.insert(
        each,
        Control::new(ControlKind::Repeat {
            first: 1,
            count: comp::SC_EQ_BANDS as u32,
            used: None,
        }),
    );
    let grip = b.add(each, draw::frame("key band {n} handle", (w - BOX) / 2.0, (h - BOX) / 2.0, BOX, BOX));
    let drawn = eclipse::handle(b, grip, g.on, BOX, "{n}", eclipse::WHITE);
    eclipse::asleep(b, &drawn, &own(id::SC_ON));
    let mut control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(own(id::SC_FREQ))),
        y: Some(Binding::param(own(id::SC_GAIN))),
        wheel: Some(Binding::param(own(id::SC_Q))),
        x_map: HandleAxis::new(across()),
        y_map: HandleAxis::new(Axis::Linear { min: -MOST, max: MOST }),
    })
    .interacting(Interact {
        selectable: true,
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode: DragMode::XOnly,
            when: Some(gainless()),
        }],
        ..Interact::default()
    })
    .slot(SlotRole::Selected, drawn.picked.0);
    for id in drawn.tinted {
        control = control.slot(SlotRole::Tint, id.0);
    }
    control.tint = eclipse::hues(20.0, 20_000.0);
    control.tint_shades = true;
    b.controls.insert(grip, control);

    // The picked band's own, right of the graph.
    let left = 530.0;
    let quiet = set(13.0, 450.0, eclipse::DIM, TextAlign::Center);
    eclipse::text(b, page, "note", "Pick a band on the graph", (left + 164.0, 170.0), 300.0, quiet);
    let (pw, ph) = (330.0, 214.0);
    let (k, (x, y, ..)) = (g.drawers(), g.tray());
    let holder = b.add(above.root, draw::frame("key band", x + left * k, y + 64.0 * k, pw * k, ph * k));
    let inside = eclipse::enlarged(b, holder, (0.0, 0.0, pw, ph), k);
    let mut shell = draw::frame("shell", 0.0, 0.0, pw, ph);
    shell.fills = vec![draw::linear(180.0, &[(0.0, "#161e31"), (1.0, "#0f1523")])];
    let shell = b.add(inside, eclipse::round(shell, 14.0));
    let mut tinted = vec![eclipse::power(b, shell, &own(id::SC_ON), (6.0, 6.0, 28.0, 26.0)).1];
    menus::act(b, shell, "The band before", Icon::Left, (51.0, 19.0), vec![Command::SelectBefore]);
    eclipse::text(
        b,
        shell,
        "number",
        "{n}",
        (73.0, 19.0),
        30.0,
        set(14.0, 600.0, eclipse::WHITE, TextAlign::Center),
    );
    menus::act(b, shell, "The band after", Icon::Right, (95.0, 19.0), vec![Command::SelectNext]);
    let shapes: Vec<Icon> = (0..comp::SC_SHAPE_LABELS.len()).map(Icon::Shape).collect();
    let address = own(id::SC_SHAPE);
    let rows = comp::SC_SHAPE_LABELS.iter().zip(&shapes).enumerate();
    let rows = rows
        .map(|(i, (name, icon))| Row::option(name, &address, i as f64).with(*icon))
        .collect();
    let list = menus::menu(b, above, "key shapes", 150.0, rows, Some(each));
    tinted.extend(
        menus::choice(
            b,
            shell,
            "Shape",
            &address,
            (8.0, 48.0, 130.0, 32.0),
            Face::Raised,
            &shapes,
            (list, &[]),
        )
        .1,
    );
    let address = own(id::SC_SLOPE);
    let says: Vec<String> = comp::SC_SLOPES.iter().map(|s| format!("{s} dB/oct")).collect();
    let says: Vec<&str> = says.iter().map(String::as_str).collect();
    let rows = says
        .iter()
        .enumerate()
        .map(|(i, label)| Row::option(label, &address, i as f64))
        .collect();
    let list = menus::menu(b, above, "key slopes", 130.0, rows, Some(each));
    let (slope, _) = menus::choice(
        b,
        shell,
        "Slope",
        &address,
        (146.0, 50.0, 112.0, 28.0),
        Face::Soft,
        &[],
        (list, &says),
    );
    b.controls.get_mut(&slope).expect("a button").show_if = Some(gainless());
    let (freq, gain, q) = (own(id::SC_FREQ), own(id::SC_GAIN), own(id::SC_Q));
    for (address, name, unit, x, format) in [
        (&freq, "Frequency", "Hz", 60.0, plain()),
        (&gain, "Gain", "dB", 165.0, number(1, true)),
        (&q, "Q", "", 270.0, number(2, false)),
    ] {
        let k = Knob {
            form: Form::Cap,
            address,
            name,
            unit,
            at: (x, 136.0),
            radius: 30.0,
            format,
            colour: eclipse::BLUE,
        };
        let (root, lit) = eclipse::knob(b, shell, &k);
        tinted.extend(lit);
        if name == "Gain" {
            b.controls.get_mut(&root).expect("a knob").show_if = Some(gainless().negated());
        }
    }
    eclipse::takes_colour(b, shell, &freq, tinted);
    let mut follows = Control::new(ControlKind::Popover {
        anchor: Some(grip.0),
        placement: Placement::Pinned,
        gap: 0.0,
        show: Show::Active,
        context: Some(each.0),
    });
    follows.show_if = Some(Condition::any_of(DRAWER, &[2.0]));
    b.controls.insert(holder, follows);
}

/// The engine's own, behind the header's sign.
fn engine(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let here = Condition::any_of(DRAWER, &[3.0]);
    for open in [false, true] {
        let commands = vec![Command::Set {
            addr: ParamAddr::new(DRAWER),
            value: if open { 0.0 } else { 3.0 },
        }];
        let sign = menus::act(
            b,
            root,
            "Engine",
            if open { Icon::Close } else { Icon::More },
            (g.w - 29.0 * g.on.apart(), g.head / 2.0),
            commands,
        );
        b.controls.get_mut(&sign).expect("just made").show_if = Some(if open { here.clone() } else { here.clone().negated() });
    }
    let page = tray(b, g, above, "engine", 3.0);
    let into = (page, above);
    for (name, id, x, w, says) in [
        ("Model", id::PROFILE, 26.0, 132.0, &[][..]),
        ("Listens to", id::LINK_MODE, 166.0, 108.0, &["Stereo", "Mid", "Side"][..]),
        ("Pans", id::PAN_MODE, 282.0, 118.0, &[][..]),
        ("Drive", id::CHARACTER_PLACE, 408.0, 118.0, &["After the gain", "Before it"][..]),
    ] {
        caption(b, page, name, (x + 4.0, 24.0));
        pick(b, sheet, into, name, id, (x, 36.0, w, 30.0), says);
    }
    for (id, name, x, w) in [
        (id::AUTO_THRESHOLD, "Auto threshold", 540.0, 104.0),
        (id::MS_MODE, "Mid / side", 650.0, 76.0),
        (id::DUCKING, "Ducking", 732.0, 66.0),
    ] {
        sheet.take(id);
        menus::word(b, page, name, &sheet.address(id), (x, 38.0, w, 26.0));
    }

    caption(b, page, "In time", (30.0, 96.0));
    for (i, (sync, note, name)) in [
        (id::ATTACK_SYNC, id::ATTACK_NOTE, "Attack"),
        (id::RELEASE_SYNC, id::RELEASE_NOTE, "Release"),
        (id::HOLD_SYNC, id::HOLD_NOTE, "Hold"),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 90.0 + 178.0 * i as f64;
        sheet.take(sync);
        menus::word(b, page, name, &sheet.address(sync), (x, 83.0, 66.0, 26.0));
        pick(b, sheet, into, name, note, (x + 70.0, 82.0, 90.0, 28.0), &[]);
    }
    menus::window_bar(b, page, (TRAY.0 - 26.0 - 136.0, 83.0, 136.0));

    let mut rule = draw::linear(
        90.0,
        &[
            (0.0, &at(eclipse::HAIR, 0.0)),
            (0.5, &at(eclipse::HAIR, 0.17)),
            (1.0, &at(eclipse::HAIR, 0.0)),
        ],
    );
    rule.opacity = 1.0;
    b.add(page, draw::rect("rule", 30.0, 124.0, TRAY.0 - 60.0, 1.0, rule));

    let whole = |n: u8| number(n, false);
    let pan = || number(2, true).mark(0.0, "C");
    let one = |at: f64| number(1, false).mark(at, "Off");
    let first: [(&str, &str, ValueFormat); 11] = [
        (id::INPUT, "Input", number(1, true)),
        (id::LINK, "Link", whole(0)),
        (id::RMS_MIX, "Peak / RMS", whole(0)),
        (id::FEEDBACK, "Feedback", whole(0)),
        (id::INERTIA, "Inertia", whole(0)),
        (id::INERTIA_DECAY, "Inertia decay", whole(0)),
        (id::EXPANDER_THRESHOLD, "Expand at", whole(0)),
        (id::EXPANDER_RATIO, "Expand by", one(1.0)),
        (id::UPWARD_THRESHOLD, "Lift at", whole(0)),
        (id::UPWARD_RATIO, "Lift by", one(1.0)),
        (id::CEILING, "Ceiling", whole(0)),
    ];
    let second: [(&str, &str, ValueFormat); 8] = [
        (id::INPUT_PAN, "Input pan", pan()),
        (id::WET_PAN, "Wet pan", pan()),
        (id::DRY_GAIN, "Dry", whole(0).mark(comp::DRY_OFF_DB, "Off")),
        (id::DRY_PAN, "Dry pan", pan()),
        (id::MIX_OVER, "Mix over", whole(0)),
        (id::OUTPUT_PAN, "Output pan", pan()),
        (id::MACRO_1, "Macro 1", whole(0)),
        (id::MACRO_2, "Macro 2", whole(0)),
    ];
    for (row, y) in [(&first[..], 160.0), (&second[..], 236.0)] {
        for (i, (id, name, format)) in row.iter().enumerate() {
            sheet.take(id);
            let k = Knob {
                form: Form::Small,
                address: &sheet.address(id),
                name,
                unit: "",
                at: (62.0 + 76.0 * i as f64, y),
                radius: 18.0,
                format: format.clone(),
                colour: eclipse::BLUE,
            };
            eclipse::knob(b, page, &k);
        }
    }
}

/// The ratio's knob turns as the ear hears it: evenly from 1:1 to 20:1 as a
/// logarithm, and at its end to the limit.
fn ratio_curve() -> Curve {
    const LAST: f64 = 0.96;
    let top = comp::RATIO_INFINITY_SENTINEL;
    let bent = (0..=24).map(|i| {
        let x = LAST * f64::from(i) / 24.0;
        CurvePoint {
            x,
            y: (20f64.powf(x) - 1.0) / (top - 1.0),
        }
    });
    Curve::Points {
        points: bent.chain([CurvePoint { x: 1.0, y: 1.0 }]).collect(),
    }
}
