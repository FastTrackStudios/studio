//! The limiter in Eclipse: the sound as it was driven into the ceiling with
//! what the ceiling took from it in light, the ceiling to pull, and at the
//! left how a peak comes out of it.

use frame::document::proto::NodeId;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, PlotRange, PlotStyle, SlotRole};
use frame::surface::widgets::Builder;

use limiter::id;

use parameters::{Parameter, ParameterId, Unit};

use crate::eclipse::{self, Screen, Theme, at, number};
use crate::eclipse_deck::{Deck, Room, dashed, finish, ground, hair, shown_while, slotted, whole};
use crate::eclipse_levels::{Drawing, Levels, TRACES, bead, button, one_row};
use crate::eclipse_menu::Above;
use crate::kit::Sheet;
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::YELLOW;

/// The scale's top and the pane's left, dB; how far down the window goes.
const TOP: f64 = 12.0;
const QUIET: f64 = -30.0;
const SPAN: f64 = 36.0;

/// Which of the two limiters is drawn.
#[derive(Clone, Copy)]
struct Kind {
    effect: &'static str,
    ns: &'static str,
    name: &'static str,
    description: &'static str,
    schema: u32,
    parameters: fn() -> Vec<Parameter>,
    /// The last one of a mix: always held between the samples too, with how
    /// wide it plays and what it plays in mono.
    master: bool,
}

/// The limiter's own look.
#[must_use]
pub fn limiter() -> Pro {
    face(Kind {
        effect: "limiter",
        ns: "limiter",
        name: "Limiter",
        description: "Every part of the limiter: how hard the sound is driven into the ceiling and what the ceiling took from it as it was just played, how a peak comes out, and how high a converter draws it.",
        schema: effect_schemas::LIMITER_VERSION,
        parameters: limiter::parameters,
        master: false,
    })
}

/// The true peak limiter's, the last of a mix.
#[must_use]
pub fn master_limiter() -> Pro {
    face(Kind {
        effect: "master-limiter",
        ns: "master_limiter",
        name: "True peak limiter",
        description: "Every part of the true peak limiter: how hard the mix is driven into the ceiling and what the ceiling took from it, how high a converter draws it, how wide it plays and what it plays in mono.",
        schema: effect_schemas::MASTER_LIMITER_VERSION,
        parameters: limiter::master_parameters,
        master: true,
    })
}

/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
fn face(kind: Kind) -> Pro {
    let id = format!("fts.{}.pro", kind.effect);
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(kind.ns, (kind.parameters)());
        let mut scene = plugin_faces::face::canvas(kind.name, |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet, kind));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, &id), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: kind.effect,
        name: kind.name,
        description: kind.description,
        schema: kind.schema,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::limiter(&format!("{id} strip"), kind.ns),
        ],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: TRACES
            .into_iter()
            .chain([("in", "input"), ("out", "output"), ("peak", "output_true_peak")])
            .map(|(address, feed)| (format!("{}/{address}", kind.ns), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(format!("{}/on", kind.ns)),
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet, kind: Kind) {
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Curve", true));
    if kind.master {
        let wide = Parameter::new("width", "Width", Unit::Percent, 0.0, 200.0, 100.0);
        sheet.map("width", "width", wide, "@linear{slope 0.01, at 0}");
    }
    let shown = format!("{}/pane", kind.ns);
    let top = g.head + 20.0;
    let zero = top + (g.bottom - top) * TOP / (TOP + SPAN);
    let levels = Levels {
        look: LOOK,
        ns: kind.ns,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: SPAN,
        zoom: None,
    };
    ground(b, LOOK, g, root);
    let marks: Vec<f64> = (0..8).map(|i| TOP - 6.0 * f64::from(i)).collect();
    levels.lines(b, root, &marks);
    let shape = Shape::new(&levels, kind);
    let pane = shown_while(b, g, root, "pane", Condition::on(shown.as_str()));
    shape.still(b, pane);
    levels.scale(b, root, &marks);

    // What moves.
    levels.beside_the_pane(b, root, &shown, |b, holder, from| {
        let window = levels.window(b, holder, from, g.bottom);
        levels.played(b, window, from);
        levels.curtain(b, window, from, top);
    });
    let now = shown_while(b, g, root, "now", Condition::on(shown.as_str()));
    shape.now(b, now);
    levels.meters(b, root, top, ("out", "peak"));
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
    let columns: &[f64] = if kind.master {
        &[0.142, 0.314, 0.486, 0.686, 0.858]
    } else {
        &[0.17, 0.39, 0.61, 0.83]
    };
    levels.around(b, root, columns[0] * g.right, (-48.0, TOP));

    // And what stands still over it.
    levels.beside_the_pane(b, root, &shown, |b, holder, from| {
        levels.threshold(b, holder, (id::CEILING, "Ceiling"), from);
    });
    levels.pane_switch(b, root, "Curve", &shown);
    let big = |column: usize| ((columns[column] * g.right, g.row), g.big);
    let input = deck.knob(b, root, (id::INPUT, "Input", "dB"), big(0), number(1, true));
    b.controls.get_mut(&input).expect("a knob").arc_from = Some(0.0);
    deck.knob(b, root, (id::CEILING, "Ceiling", "dB"), big(1), number(1, false));
    deck.knob(b, root, (id::RELEASE, "Release", "ms"), big(2), whole());
    // A switch at a knob's shoulder, clear of the knob and of its light.
    let switch = |b: &mut Builder<'_>, address: String, name: &str, at| {
        button(b, LOOK, root, name, &address, at);
    };
    let at_shoulder = |column: usize, w: f64| {
        let (w, h) = (w * g.on.pick(1.0, 1.2), 22.0 * g.on.pick(1.0, 1.3));
        let x = columns[column] * g.right + g.big * 0.72 + 16.0;
        (x, g.row - g.big - h * 0.55, w, h)
    };
    if kind.master {
        let width = deck.knob(b, root, ("width", "Width", "%"), big(3), whole());
        b.controls.get_mut(&width).expect("a knob").arc_from = Some(100.0);
        deck.knob(b, root, ("mono_bass", "Mono bass", "Hz"), big(4), whole().mark(0.0, "Off"));
        switch(b, deck.own("match"), "Match", at_shoulder(0, 54.0));
    } else {
        deck.knob(b, root, (id::CHARACTER, "Character", "%"), big(3), whole());
        switch(b, deck.own(id::TRUE_PEAK), "True peak", at_shoulder(1, 74.0));
    }
    LOOK.header(b, root, g.on, kind.name, &format!("{}/on", kind.ns));
    let heading = LOOK.window(b, root, g.on, kind.name);
    LOOK.rest(b, heading, g.on);
    LOOK.footer(b, root, g.on);
    finish(b, g, root, above);
}

/// How a peak comes out, on the levels' own scale.
struct Shape<'a> {
    levels: &'a Levels,
    kind: Kind,
    size: (f64, f64),
}

impl<'a> Shape<'a> {
    fn new(levels: &'a Levels, kind: Kind) -> Self {
        Self {
            levels,
            kind,
            size: (levels.room.pane - 1.0, levels.tall * 2.0),
        }
    }

    fn drawing(&self, live: bool) -> Drawing {
        let character = if self.kind.master {
            // It turns down ahead of a peak and rounds nothing off.
            CurveInput::constant("character", 0.0)
        } else {
            self.levels.param("character", id::CHARACTER)
        };
        let mut inputs = vec![self.levels.param("ceiling", id::CEILING), character];
        if live {
            let level = |name: &str| CurveInput::stream(name, self.levels.address("held"));
            inputs.extend([level("level"), level("marker")]);
        }
        Drawing {
            provider: "limiter.curve",
            inputs,
            x: Axis::Linear { min: QUIET, max: TOP },
            y: PlotRange::linear(-SPAN, SPAN),
            size: self.size,
        }
    }

    fn plot(&self, b: &mut Builder<'_>, window: NodeId) -> NodeId {
        let top = self.levels.zero - self.levels.room.head - self.levels.tall;
        b.add(window, draw::frame("plot", 0.0, top, self.size.0, self.size.1))
    }

    fn still(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let marks: Vec<f64> = (0..8).map(|i| self.levels.y(TOP - 6.0 * f64::from(i)) - g.head).collect();
        let window = self.levels.pane(b, parent, &marks);
        let plot = self.plot(b, window);
        // Light where the ceiling is, and a line down through it.
        let holder = b.add(plot, draw::frame("where it begins", 0.0, 0.0, self.size.0, self.size.1));
        let mark = b.add(holder, draw::frame("mark", 0.0, 0.0, 300.0, self.size.1 * 2.0));
        let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.14)), (1.0, &at(LOOK.light, 0.0))]);
        b.add(mark, draw::circle("light", 150.0, self.size.1, 150.0, glow));
        let line = draw::path(
            "line",
            0.0,
            0.0,
            300.0,
            self.size.1 * 2.0,
            format!("M 150 0 V {}", self.size.1 * 2.0),
            hair(0.0),
        );
        let line = b.add(mark, eclipse::outline(line, hair(0.16), 1.0));
        dashed(b, line, [2.0, 5.0]);
        let mut begins = self.drawing(false);
        begins.inputs.push(self.levels.param("marker", id::CEILING));
        let control = begins.curve("curve", PlotStyle::Line, [(SlotRole::Marker, mark)]);
        b.controls.insert(holder, control);

        let drawing = self.drawing(false);
        drawing.line(b, plot, "unity", (hair(0.16), 1.0), Some([2.0, 5.0]));
        drawing.line(b, plot, "curve", (draw::solid(&at(eclipse::RIM, 0.5)), 2.0), None);
    }

    /// The curve lit up to the peak that goes in now, and a light there.
    fn now(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let mut window = draw::frame("pane", 0.0, g.head, g.pane - 1.0, g.bottom - g.head);
        window.clips_content = true;
        let window = b.add(parent, window);
        let plot = self.plot(b, window);
        let drawing = self.drawing(true);
        let holder = b.add(plot, draw::frame("lit", 0.0, 0.0, self.size.0, self.size.1));
        let lit = self.levels.lit(b, holder, self.size, (5.0, 3.0, 1.0), 1.4);
        drawing.traced(b, holder, "lit", lit);
        let holder = b.add(plot, draw::frame("now", 0.0, 0.0, self.size.0, self.size.1));
        let dot = bead(b, holder, LOOK, (self.size.0 / 2.0, self.size.1 / 2.0));
        let control = slotted(drawing.curve("now", PlotStyle::Line, []), SlotRole::Marker, [dot]);
        b.controls.insert(holder, control);
    }
}
