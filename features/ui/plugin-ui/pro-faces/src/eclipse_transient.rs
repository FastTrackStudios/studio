//! The transient designer in Eclipse: the sound with what was added to its
//! hits and taken from what is left of them in light, how much that was in a
//! lane over it, and at the left what it does to one hit, to pull.

use frame::document::proto::NodeId;
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, DragMode, HandleAxis, PlotRange};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId};

use transient::id;

use crate::eclipse::{self, Screen, Theme, at, number};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, shown_while, whole};
use crate::eclipse_levels::{Drawing, Levels, TRACES, handle, one_row};
use crate::eclipse_menu::Above;
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

pub(crate) const LOOK: Theme = Theme::YELLOW;

const NS: &str = "transient";
const POWER: &str = "transient/on";
const PANE: &str = "transient/pane";

/// The pane's time, ms, even in octaves: the hit is at [`BEGINS`].
const TIMES: Axis = Axis::Log { f_min: 1.6, f_max: 1600.0 };
const BEGINS: f64 = 2.0;
/// What the pane shows either side of its line, dB.
const MOST: f64 = 26.0;
/// How far down it shows the hit itself, dB.
const QUIET: f64 = -54.0;
/// The lane's middle under the header, and half its height, for 12 dB.
const LANE: (f64, f64) = (54.0, 37.0);

/// The transient designer's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn transient() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, transient::parameters());
        let mut scene = plugin_faces::face::canvas("Transient", |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.transient.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "transient",
        name: "Transient",
        description: "Every part of the transient designer: what it adds to a hit and takes from what is left of it, for how long, and what that did to the sound as it was just played.",
        schema: effect_schemas::TRANSIENT_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::transient()],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: TRACES
            .into_iter()
            .filter(|(address, _)| *address != "held")
            .chain([("in", "input"), ("out", "output")])
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Shape", true));
    let zero = g.head + 108.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: 54.0,
        zoom: None,
    };
    ground(b, LOOK, g, root);
    let marks: Vec<f64> = (0..5).map(|i| -10.0 * f64::from(i)).collect();
    levels.lines(b, root, &marks);
    let shape = Shape::new(&levels);
    let pane = shown_while(b, g, root, "pane", Condition::on(PANE));
    let window = levels.pane(b, pane, &shape.marks());
    shape.still(b, window);
    levels.scale(b, root, &marks);

    // What moves.
    levels.beside_the_pane(b, root, PANE, |b, holder, from| {
        let window = levels.window(b, holder, from, g.bottom);
        levels.played(b, window, from);
        levels.lane(b, window, from, LANE, 12.0);
    });
    levels.meters(b, root, zero, ("out", "out"));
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

    // And what stands still over it.
    let held = shown_while(b, g, root, "amounts", Condition::on(PANE));
    shape.handles(b, held);
    levels.pane_switch(b, root, "Shape", PANE);
    let columns = [0.142, 0.3, 0.515, 0.673, 0.86].map(|at| at * g.right);
    let big = |column: usize| ((columns[column], g.row), g.big);
    deck.knob(b, root, (id::ATTACK, "Attack", "dB"), big(0), number(1, true));
    deck.knob(b, root, (id::ATTACK_TIME, "Attack time", "ms"), big(1), whole());
    deck.knob(b, root, (id::SUSTAIN, "Sustain", "dB"), big(2), number(1, true));
    deck.knob(b, root, (id::SUSTAIN_TIME, "Sustain time", "ms"), big(3), whole());
    let place = ((columns[4] + 8.0, g.row - 14.0 * g.k), 26.0 * g.k);
    deck.knob(b, root, (id::OUTPUT, "Output", "dB"), place, number(1, true));
    LOOK.header(b, root, g.on, "Transient", POWER);
    let heading = LOOK.window(b, root, g.on, "Transient");
    LOOK.rest(b, heading, g.on);
    let bar = LOOK.footer(b, root, g.on);
    deck.foot_value(
        b,
        bar,
        (id::KEY_WINDOW, "Key window"),
        (14.0, 160.0 * g.on.pick(1.0, 1.15)),
        ValueFormat::decimals(0),
    );
    finish(b, g, root, above);
}

/// What it does to one hit.
struct Shape<'a> {
    levels: &'a Levels,
    /// Its plot in the pane: from the top, and its size.
    top: f64,
    size: (f64, f64),
}

impl<'a> Shape<'a> {
    fn new(levels: &'a Levels) -> Self {
        let g = levels.room;
        let top = g.on.pick(58.0, 68.0);
        Self {
            levels,
            top,
            size: (g.pane - 1.0, g.deck - g.head + g.on.pick(2.0, 6.0) - top),
        }
    }

    fn drawing(&self, y: PlotRange) -> Drawing {
        let param = |name: &str, id: &str| self.levels.param(name, id);
        Drawing {
            provider: "transient.hit",
            inputs: vec![
                param("attack", id::ATTACK),
                param("sustain", id::SUSTAIN),
                param("attack_time", id::ATTACK_TIME),
                param("sustain_time", id::SUSTAIN_TIME),
                CurveInput::constant("shift", BEGINS),
                CurveInput::constant("floor", QUIET),
            ],
            x: TIMES,
            y,
            size: self.size,
        }
    }

    /// How high a dB is, and where its line is.
    fn decibels(&self) -> (f64, f64) {
        let per = self.size.1 / (2.0 * MOST);
        (per, self.top + MOST * per)
    }

    /// The lines beside its own.
    fn marks(&self) -> [f64; 4] {
        let (per, middle) = self.decibels();
        [-24.0, -12.0, 12.0, 24.0].map(|db| middle - db * per)
    }

    /// What it does, in the `window` it has.
    fn still(&self, b: &mut Builder<'_>, window: NodeId) {
        let g = self.levels.room;
        let (per, middle) = self.decibels();
        let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.12)), (1.0, &at(LOOK.light, 0.0))]);
        b.add(window, draw::circle("light", g.pane * 0.28, middle, 190.0, glow));
        let plot = b.add(window, draw::frame("hit", 0.0, self.top, self.size.0, self.size.1));
        // The hit, faint behind: as it was, and as it comes out.
        let hit = self.drawing(PlotRange::linear(QUIET, 26.0));
        let body = eclipse::vertical(&at("#b0b0b0", 0.3), &at("#6e6e6e", 0.04));
        hit.body(b, plot, "before", -1000.0, body);
        hit.line(b, plot, "after", (draw::solid(&at("#d2d2d2", 0.4)), 1.0), None);
        b.add(plot, draw::rect("line", 0.0, MOST * per - 0.5, self.size.0, 1.0, hair(0.16)));
        // What is added over the line, what is taken under it.
        let gain = self.drawing(PlotRange::linear(-MOST, MOST));
        gain.body(b, plot, "gain", 0.0, draw::solid(&at(LOOK.light, 0.24)));
        let holder = b.add(plot, draw::frame("gain", 0.0, 0.0, self.size.0, self.size.1));
        let lit = self.levels.lit(b, holder, self.size, (4.8, 3.0, 1.0), 1.4);
        gain.traced(b, holder, "gain", lit);
    }

    /// How much across from how long, each on its own point.
    fn handles(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let side = g.on.pick(28.0, 44.0);
        let plot = b.add(parent, draw::frame("shape", 0.0, g.head + self.top, self.size.0, self.size.1));
        for (amount, time, name) in [(id::SUSTAIN, id::SUSTAIN_TIME, "Sustain"), (id::ATTACK, id::ATTACK_TIME, "Attack")] {
            let grip = b.add(plot, draw::frame(name, 0.0, 0.0, side, side));
            self.levels.ring(b, grip, side);
            let across = HandleAxis::new(TIMES).after(&[], BEGINS);
            let up = HandleAxis::new(Axis::Linear { min: -MOST, max: MOST });
            let of = |id: &str| self.levels.address(id);
            let control = handle(Some((of(time), across)), Some((of(amount), up)), DragMode::Free, 0.01);
            b.controls.insert(grip, control);
        }
    }
}
