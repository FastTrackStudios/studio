//! The gate in Eclipse: the sound with what the gate cut away in light, how
//! far it was open in a lane over it, the levels it opens and closes at to
//! pull, and one opening of it at the left with its times on handles.

use frame::document::proto::NodeId;
use frame::feed::proto::ValueFormat;
use frame::motion::proto::Target;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, CurveRef, DragMode, HandleAxis, PlotRange, PlotStyle, Share, SlotRole, Zoom};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use gate::id;

use crate::eclipse::{self, Screen, Theme, at, number};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, shown_while, whole};
use crate::eclipse_levels::{Drawing, Levels, TRACES, bead, button, handle, moves};
use crate::eclipse_menu::{Above, Face};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::YELLOW;

const NS: &str = "gate";
const POWER: &str = "gate/on";
const PANE: &str = "gate/pane";
const SCALE: &str = "gate/scale";
const SPANS: [f64; 3] = [30.0, 60.0, 90.0];

/// The pane's time, ms, even in octaves: the gate opens at [`BEGINS`].
const TIMES: Axis = Axis::Log { f_min: 3.0, f_max: 5000.0 };
const BEGINS: f64 = 4.5;
/// How often its attack is long the drawn hit lasts (`gate.shape`).
const OPENED: usize = 4;
/// What the pane is high, dB.
const DEEP: f64 = 90.0;

/// The gate's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn gate() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, gate::parameters());
        let mut scene = plugin_faces::face::canvas("Gate", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.gate.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "gate",
        name: "Gate",
        description: "Every part of the gate: what it let through and what it cut away as it was just played, the levels it opens and closes at, its times, its two styles and what it listens to.",
        schema: effect_schemas::GATE_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::gate()],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: TRACES
            .into_iter()
            .chain([("in", "input"), ("out", "output")])
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn drum() -> Condition {
    Condition::any_of(format!("{NS}/{}", id::STYLE), &[1.0])
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    // How far it turns down, said the same way in both styles.
    let range = Parameter::new(id::REDUCTION, "Range", Unit::Decibels, 0.0, 80.0, 80.0);
    sheet.map(id::REDUCTION, id::REDUCTION, range, "@linear{slope -1, at 0}");
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Shape", true));
    let scales = Parameter {
        default: 1.0,
        ..Parameter::choice(ParameterId::name("scale"), "Scale", &["30 dB", "60 dB", "90 dB"])
    };
    sheet.local_as("scale", scales);

    let zero = g.head + 64.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: 60.0,
        zoom: Some(Zoom::new(SCALE, SPANS.to_vec())),
    };
    ground(b, LOOK, g, root);
    let marks: Vec<f64> = (0..6).map(|i| -10.0 * f64::from(i)).collect();
    levels.lines(b, root, &marks);
    let shape = Shape::new(&levels);
    let pane = shown_while(b, g, root, "pane", Condition::on(PANE));
    shape.still(b, pane);
    levels.scale(b, root, &marks);

    // What moves.
    levels.beside_the_pane(b, root, PANE, |b, holder, from| {
        let window = levels.window(b, holder, from, g.bottom);
        levels.played(b, window, from);
        lane(b, &levels, window, from);
    });
    let now = shown_while(b, g, root, "now", Condition::on(PANE));
    shape.now(b, now);
    levels.meters(b, root, levels.zero, ("out", "out"));
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    let mut deck = Deck {
        look: LOOK,
        room: g,
        sheet,
        above,
    };
    deck.dark(b, root);
    levels.around(b, root, g.columns[0], (-70.0, 0.0));
    let held = shown_while(b, g, root, "times", Condition::on(PANE));
    shape.handles(b, &mut deck, held);

    // And what stands still over it.
    levels.beside_the_pane(b, root, PANE, |b, holder, from| {
        let classic = shown_while(b, g, holder, "where it closes", drum().negated());
        closes(b, &levels, classic, from);
        levels.threshold(b, holder, (id::THRESHOLD, "Threshold"), from);
    });
    levels.pane_switch(b, root, "Shape", PANE);
    controls(b, &mut deck, root);
    LOOK.header(b, root, g.on, "Gate", POWER);
    let heading = LOOK.window(b, root, g.on, "Gate");
    LOOK.rest(b, heading, g.on);
    let bar = LOOK.footer(b, root, g.on);
    deck.foot_choice(
        b,
        bar,
        ("scale", "Scale"),
        (14.0, 120.0 * g.on.pick(1.0, 1.15)),
        &["30 dB", "60 dB", "90 dB"],
    );
    finish(b, g, root, above);
}

/// Where the lane is under the header, and how tall it is.
const LANE: (f64, f64) = (20.0, 28.0);

/// How far the gate was open: a slim band of light over the levels.
fn lane(b: &mut Builder<'_>, levels: &Levels, window: NodeId, from: f64) {
    let size = (levels.room.right + 2.0, LANE.1);
    let mut plot = draw::frame("open", -from, LANE.0, size.0, size.1);
    plot.clips_content = false;
    let plot = b.add(window, plot);
    b.add(plot, draw::rect("shut", 0.0, size.1 - 0.5, size.0, 1.0, hair(0.1)));
    for (name, range, when) in [("classic", id::RANGE, drum().negated()), ("drum", id::REDUCTION, drum())] {
        let drawing = history(levels, range, PlotRange::linear(0.0, 1.0), size);
        let holder = b.add(plot, draw::frame(name, 0.0, 0.0, size.0, size.1));
        let body = eclipse::vertical(&at(LOOK.light, 0.42), &at(LOOK.light, 0.06));
        let mut slots = vec![(SlotRole::Area, eclipse::trace(b, holder, size, Some(body), None))];
        let lit = levels.lit(b, holder, size, (4.2, 2.5, 0.8), 1.5);
        slots.extend(lit.into_iter().map(|id| (SlotRole::Trace, id)));
        let mut control = drawing.curve("open", PlotStyle::Area { baseline: 0.0 }, slots);
        control.show_if = Some(when);
        b.controls.insert(holder, control);
    }
}

/// `gate.history`, its range parameter `range`.
fn history(levels: &Levels, range: &str, y: PlotRange, size: (f64, f64)) -> Drawing {
    Drawing {
        provider: "gate.history",
        inputs: vec![
            levels.feed("reduction", "gr_trace"),
            levels.param("range", range),
            levels.param("threshold", id::THRESHOLD),
            levels.param("hysteresis", id::HYSTERESIS),
        ],
        x: Axis::Linear { min: 0.0, max: 1.0 },
        y,
        size,
    }
}

/// The level the gate closes at under the one it opens at, with a point at
/// its end to pull.
fn closes(b: &mut Builder<'_>, levels: &Levels, parent: NodeId, from: f64) {
    let g = levels.room;
    let window = levels.window(b, parent, from, g.bottom);
    let size = (g.right + 2.0 - from, levels.tall * 2.0);
    let plot = b.add(window, draw::frame("plot", 0.0, levels.zero - g.head - levels.tall, size.0, size.1));
    let drawing = Drawing {
        provider: "gate.history",
        ..history(levels, id::RANGE, PlotRange::linear(-levels.span, levels.span), size)
    };
    let zoomed = |b: &mut Builder<'_>, id: NodeId| {
        let control = b.controls.get_mut(&id).expect("a curve");
        control.zoom.clone_from(&levels.zoom);
        control.between = None;
    };
    let between = drawing.body(b, plot, "opens", -1000.0, draw::solid(&at(LOOK.light, 0.07)));
    zoomed(b, between);
    b.controls.get_mut(&between).expect("a curve").between = Some(CurveRef::series("closes"));
    let line = drawing.line(b, plot, "closes", (draw::solid(&at(LOOK.pale, 0.4)), 1.0), Some([2.0, 5.0]));
    zoomed(b, line);

    let side = g.on.pick(20.0, 40.0);
    let grip = b.add(plot, draw::frame("Hysteresis", size.0 - 14.0 - side / 2.0, 0.0, side, side));
    b.add(
        grip,
        draw::circle("point", side / 2.0, side / 2.0, g.on.pick(3.4, 5.0), draw::solid(LOOK.pale)),
    );
    let mut down = HandleAxis::new(Axis::Linear {
        min: -levels.span,
        max: levels.span,
    })
    .after(&[&levels.address(id::THRESHOLD)], 0.0);
    down.scale = vec![Share { when: None, by: -1.0 }];
    let mut control = handle(None, Some((levels.address(id::HYSTERESIS), down)), DragMode::YOnly, 0.02);
    control.zoom.clone_from(&levels.zoom);
    b.controls.insert(grip, control);
}

/// One opening of the gate, on a scale of its own.
struct Shape<'a> {
    levels: &'a Levels,
    /// Its plot in the pane: from the top, and its size.
    top: f64,
    size: (f64, f64),
}

impl<'a> Shape<'a> {
    fn new(levels: &'a Levels) -> Self {
        let g = levels.room;
        let top = levels.zero - g.head;
        let foot = g.deck - g.head + g.on.pick(2.0, 6.0);
        Self {
            levels,
            top,
            size: (g.pane - 1.0, foot - top),
        }
    }

    fn plot(&self, b: &mut Builder<'_>, window: NodeId, name: &str) -> NodeId {
        b.add(window, draw::frame(name, 0.0, self.top, self.size.0, self.size.1))
    }

    fn still(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let every = self.size.1 / 3.0;
        let marks: Vec<f64> = (0..4).map(|i| self.top + f64::from(i) * every).collect();
        let window = self.levels.pane(b, parent, &marks);
        let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.12)), (1.0, &at(LOOK.light, 0.0))]);
        b.add(window, draw::circle("light", g.pane * 0.3, self.top, 200.0, glow));
        for (name, release, range, when) in [
            ("classic", id::RELEASE, id::RANGE, drum().negated()),
            ("drum", id::LENGTH, id::REDUCTION, drum()),
        ] {
            let plot = self.plot(b, window, name);
            let mut shown = frame::surface::proto::Control::new(frame::surface::proto::ControlKind::Readout);
            shown.show_if = Some(when);
            b.controls.insert(plot, shown);
            let drawing = Drawing {
                provider: "gate.shape",
                inputs: vec![
                    self.levels.param("attack", id::ATTACK),
                    self.levels.param("hold", id::HOLD),
                    self.levels.param("release", release),
                    self.levels.param("range", range),
                    CurveInput::constant("drum", f64::from(u8::from(name == "drum"))),
                    CurveInput::constant("shift", BEGINS),
                ],
                x: TIMES,
                y: PlotRange::linear(-DEEP, 0.0),
                size: self.size,
            };
            let body = eclipse::vertical(&at(LOOK.light, 0.22), &at(LOOK.light, 0.02));
            drawing.body(b, plot, "shape", -DEEP - 40.0, body);
            let holder = b.add(plot, draw::frame("line", 0.0, 0.0, self.size.0, self.size.1));
            let lit = self.levels.lit(b, holder, self.size, (4.8, 3.0, 1.0), 1.2);
            drawing.traced(b, holder, "shape", lit);
        }
    }

    /// Where the gain is now, a light on the left edge.
    fn now(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let dot = bead(b, parent, LOOK, (12.0, g.head + self.top));
        let node = b.scene.node_mut(dot).expect("a bead");
        let gain = format!("clamp(0 - feed({NS}/gr, 0), 0, {DEEP}) / {DEEP}");
        moves(node, Target::Y, gain, (0.0, self.size.1));
    }

    /// Its times across, its range down.
    fn handles(&self, b: &mut Builder<'_>, deck: &mut Deck<'_>, parent: NodeId) {
        let g = self.levels.room;
        let side = g.on.pick(28.0, 44.0);
        let plot = b.add(parent, draw::frame("shape", 0.0, g.head + self.top, self.size.0, self.size.1));
        let attack = deck.sheet.address(id::ATTACK);
        let hold = deck.sheet.address(id::HOLD);
        let opened = [attack.as_str(); OPENED];
        let held = [&opened[..], &[hold.as_str()]].concat();
        let after = |ids: &[&str]| HandleAxis::new(TIMES).after(ids, BEGINS);
        let mut times = after(&[]);
        times.scale = vec![Share {
            when: None,
            by: OPENED as f64,
        }];
        let classic = shown_while(b, g, plot, "classic", drum().negated());
        let own = shown_while(b, g, plot, "drum", drum());
        // A handle travels over all of what it is in: that has to be the plot.
        for (parent, id, name, across, level) in [
            (classic, id::HOLD, "Hold", after(&opened), None),
            (classic, id::ATTACK, "Attack", times, None),
            (classic, id::RELEASE, "Release", after(&held), Some(id::RANGE)),
            (own, id::LENGTH, "Length", after(&[]), Some(id::REDUCTION)),
        ] {
            let mut over = draw::frame("over the plot", 0.0, 0.0, self.size.0, self.size.1);
            if let Some(range) = level {
                let down = self.stands(deck.sheet, range);
                moves(&mut over, Target::Y, format!("param({down})"), (0.0, self.size.1));
            }
            let over = b.add(parent, over);
            let grip = b.add(over, draw::frame(name, 0.0, -side / 2.0, side, side));
            self.levels.ring(b, grip, side);
            let address = deck.sheet.address(id);
            b.controls
                .insert(grip, handle(Some((address, across)), None, DragMode::XOnly, 0.02));
        }
        // How far it turns down, at the line's end.
        for (parent, id) in [(classic, id::RANGE), (own, id::REDUCTION)] {
            let over = b.add(parent, draw::frame("over the plot", 0.0, 0.0, self.size.0, self.size.1));
            let grip = b.add(over, draw::frame("Range", self.size.0 - side / 2.0 - 12.0, 0.0, side, side));
            let c = side / 2.0;
            let bar = draw::rect("bar", c - 9.0, c - 1.5, 18.0, 3.0, draw::solid(LOOK.pale));
            b.add(grip, eclipse::soft_dot("halo", (c, c), 7.0, 3.0, LOOK.light, 0.5));
            b.add(grip, eclipse::round(bar, 1.5));
            let down = HandleAxis::new(Axis::Linear { min: DEEP, max: 0.0 });
            let address = deck.sheet.address(id);
            b.controls.insert(grip, handle(None, Some((address, down)), DragMode::YOnly, 0.02));
        }
    }

    /// Where the line is one release after it began to close, or at the end
    /// of a length, of the plot's height: by how far it turns down.
    fn stands(&self, sheet: &mut Sheet, range: &str) -> String {
        let name = format!("{range}_stands");
        let address = sheet.address(&name);
        if sheet.views.iter().any(|view| view.address == address) {
            return address;
        }
        let left = if range == id::RANGE { (-1.0_f64).exp() } else { 0.0 };
        let sign = if range == id::RANGE { 1.0 } else { -1.0 };
        let steps = if range == id::RANGE { 45 } else { 40 };
        let points: Vec<String> = (0..=steps)
            .map(|i| 2.0 * f64::from(i))
            .map(|range| {
                let floor = 10.0_f64.powf(-range / 20.0);
                let level = -20.0 * (floor + (1.0 - floor) * left).log10() / DEEP;
                format!("({:.7} {:.1})", level.max(0.0) + 1e-6 * range, sign * range)
            })
            .collect();
        let law = format!("@curve{{points ({})}}", points.join(" "));
        sheet.view(&name, range, &law, (0.0, 1.0))
    }
}

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    let classic = shown_while(b, g, root, "classic", drum().negated());
    let own = shown_while(b, g, root, "drum", drum());
    deck.knob(b, root, (id::THRESHOLD, "Threshold", "dB"), big(first), number(1, false));
    deck.knob(b, classic, (id::RANGE, "Range", "dB"), big(second), whole());
    deck.knob(b, classic, (id::ATTACK, "Attack", "ms"), big(fourth), short());
    deck.knob(b, classic, (id::RELEASE, "Release", "ms"), big(fifth), whole());
    deck.beside(b, classic, (id::HYSTERESIS, "Hysteresis"), 0, ValueFormat::decimals(1));
    deck.beside(b, classic, (id::HOLD, "Hold"), 3, ValueFormat::decimals(0));
    deck.knob(b, own, (id::REDUCTION, "Range", "dB"), big(second), whole());
    deck.knob(b, own, (id::LENGTH, "Length", "ms"), big(fourth), whole());
    deck.knob(b, own, (id::DEBLEED, "Debleed", ""), big(fifth), number(0, true));
    let place = ((side + 8.0, g.row - 14.0 * g.k), 26.0 * g.k);
    let output = deck.knob(b, root, (id::OUTPUT, "Output", "dB"), place, number(1, true));
    b.controls.get_mut(&output).expect("a knob").arc_from = Some(0.0);

    let k = g.k;
    let main = (middle - 64.0 * k, g.row - 24.0 * k, 128.0 * k, 36.0 * k);
    let soft = (middle - 64.0 * k, g.row + 22.0 * k, 128.0 * k, 28.0 * k);
    deck.choice(b, root, (id::STYLE, "Style"), main, Face::Main, &["Classic", "Drum"], &[], false);
    deck.choice(b, own, (id::MODE, "Drum"), soft, Face::Soft, &gate::MODE_NAMES, &[], false);
    deck.choice(
        b,
        classic,
        (id::KEY, "Key"),
        soft,
        Face::Soft,
        &["Own sound", "Side chain"],
        &[],
        false,
    );
    for (id, name, x) in [(id::SIDECHAIN, "Side chain", first), (id::GHOST, "Ghost notes", middle)] {
        let address = deck.own(id);
        let (w, h) = (108.0 * k, 28.0 * k);
        button(b, LOOK, own, name, &address, (x - w / 2.0, g.under - h / 2.0, w, h));
    }
}

/// A short time: hundredths under a millisecond.
fn short() -> ValueFormat {
    ValueFormat {
        decimals: None,
        short: true,
        ..number(0, false)
    }
}
