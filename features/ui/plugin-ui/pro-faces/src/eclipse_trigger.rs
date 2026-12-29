//! The drum trigger in Eclipse: what it hears in grey and every hit it
//! found in it in light, the level it finds them at to pull, and at the
//! left how hard a note a hit plays, with the last one on it.

use frame::document::proto::NodeId;
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, PlotRange, PlotStyle, SlotRole};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use drum_trigger::id;

use crate::eclipse::{self, Screen, Theme, at, number, set};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, measured, shown_while, whole};
use crate::eclipse_levels::{Drawing, Levels};
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_sound::Sound;
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

const LOOK: Theme = Theme::YELLOW;
const NS: &str = "trigger";
const POWER: &str = "trigger/on";
const PANE: &str = "trigger/pane";

/// What is under the window's foot, dB.
const SPAN: f64 = 60.0;
/// The hardest note, and a little over it.
const HARDEST: f64 = 134.0;

/// What each way to find a hit is called, in the contract's order.
const FINDS: [&str; 7] = [
    "By level",
    "By spectrum",
    "By spectrum, steady",
    "By highs",
    "By tone",
    "By tone, onsets",
    "Quiet hits",
];
const CURVES: [&str; 4] = ["Even", "Soft hits up", "Hard hits up", "All the same"];
const KEYS: [&str; 12] = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];

/// The feeds of the trigger's `Reader`, by the addresses the face binds.
const FEEDS: [(&str, &str); 5] = [
    ("heard", "input_trace"),
    ("levels", "hit_levels"),
    ("velocities", "hit_velocities"),
    ("held", "sidechain"),
    ("out", "output"),
];

/// The drum trigger's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn drum_trigger() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, drum_trigger::parameters());
        let mut scene = plugin_faces::face::canvas("Trigger", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.drum-trigger.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "drum-trigger",
        name: "Drum trigger",
        description: "Every part of the drum trigger: what it hears and the hits it found in it, the level it finds them at, the note they play and how hard.",
        schema: effect_schemas::DRUM_TRIGGER_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), strip()],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: FEEDS.map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string())).into(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn feed(name: &str, address: &str) -> CurveInput {
    CurveInput {
        name: name.into(),
        source: frame::surface::proto::InputSource::Feed {
            id: frame::surface::proto::EntryId::new(format!("{NS}/{address}")),
        },
    }
}

/// The last seconds across, on a scale of dB.
fn over_time(provider: &'static str, inputs: Vec<CurveInput>, (low, high): (f64, f64), size: (f64, f64)) -> Drawing {
    Drawing {
        provider,
        inputs,
        x: Axis::Linear { min: 0.0, max: 1.0 },
        y: PlotRange::linear(low, high),
        size,
    }
}

fn found(range: (f64, f64), size: (f64, f64)) -> Drawing {
    let inputs = vec![feed("levels", "levels"), feed("velocities", "velocities")];
    over_time("trigger.hits", inputs, range, size)
}

fn heard(range: (f64, f64), size: (f64, f64)) -> Drawing {
    over_time("dynamics.history", vec![feed("input", "heard")], range, size)
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    let share = |id: &str, name: &str, default: f64| Parameter::new(ParameterId::name(id), name, Unit::Percent, 0.0, 100.0, default);
    for (id, name, default) in [
        (id::VELOCITY_MIN, "Softest", 0.0),
        (id::VELOCITY_MAX, "Hardest", 100.0),
        (id::DYNAMICS, "Dynamics", 50.0),
    ] {
        sheet.map(id, id, share(id, name, default), "@linear{slope 0.01, at 0}");
    }
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Notes", true));
    let zero = g.head + 30.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: SPAN,
        zoom: None,
    };
    ground(b, LOOK, g, root);
    let marks: Vec<f64> = (0..6).map(|i| -10.0 * f64::from(i)).collect();
    levels.lines(b, root, &marks);
    let notes = Notes::new(&levels);
    let pane = shown_while(b, g, root, "pane", Condition::on(PANE));
    notes.still(b, pane);
    levels.scale(b, root, &marks);

    // What moves.
    levels.beside_the_pane(b, root, PANE, |b, holder, from| {
        let window = levels.window(b, holder, from, g.bottom);
        hits(b, &levels, window, from);
    });
    let now = shown_while(b, g, root, "last", Condition::on(PANE));
    notes.last(b, now);
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: 30.0,
        high: 16_000.0,
    };
    sound.output(b, root, "out");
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
    levels.around(b, root, g.columns[0], (-60.0, 0.0));

    // And what stands still over it.
    levels.beside_the_pane(b, root, PANE, |b, holder, from| {
        levels.threshold(b, holder, (id::THRESHOLD, "Threshold"), from);
    });
    levels.pane_switch(b, root, "Notes", PANE);
    controls(b, &mut deck, root);
    LOOK.header(b, root, g.on, "Drum trigger", POWER);
    let heading = LOOK.window(b, root, g.on, "Drum trigger");
    LOOK.rest(b, heading, g.on);
    let bar = LOOK.footer(b, root, g.on);
    deck.foot_word(b, bar, (id::LISTEN, "Listen to the hits"), 14.0);
    finish(b, g, root, above);
}

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    deck.knob(b, root, (id::THRESHOLD, "Threshold", "dB"), big(first), number(1, true));
    deck.knob(b, root, (id::SENSITIVITY, "Held for", "ms"), big(second), number(1, false));
    deck.knob(b, root, (id::RETRIGGER, "Again after", "ms"), big(fourth), whole());
    deck.knob(b, root, (id::DYNAMICS, "Dynamics", "%"), big(fifth), whole());
    let kind = (middle - 66.0 * k, g.row - 24.0 * k, 132.0 * k, 34.0 * k);
    deck.choice(b, root, (id::ALGORITHM, "Finds hits"), kind, Face::Main, &FINDS, &[], false);
    let curve = (middle - 60.0 * k, g.row + 16.0 * k, 120.0 * k, 28.0 * k);
    deck.choice(b, root, (id::VELOCITY_CURVE, "Curve"), curve, Face::Soft, &CURVES, &[], false);
    let named: Vec<String> = (0..128)
        .map(|note| format!("{}{}", KEYS[note % 12], note as i32 / 12 - 2))
        .collect();
    let named: Vec<&str> = named.iter().map(String::as_str).collect();
    let place = ((side + 8.0, g.row - 14.0 * k), 26.0 * k);
    deck.knob(b, root, (id::NOTE, "Note", ""), place, ValueFormat::labels(&named));
    let cut = || measured(0, false).mark(0.0, "Off");
    deck.beside(b, root, (id::SIDECHAIN_HIGH_PASS, "Low cut"), 0, cut());
    deck.beside(b, root, (id::SIDECHAIN_LOW_PASS, "High cut"), 1, cut());
    deck.beside(b, root, (id::VELOCITY_MIN, "Softest"), 3, measured(0, false));
    deck.beside(b, root, (id::VELOCITY_MAX, "Hardest"), 4, measured(0, false));
}

/// What it hears, and the hits in it.
fn hits(b: &mut Builder<'_>, levels: &Levels, window: NodeId, from: f64) {
    let g = levels.room;
    let size = (g.right + 2.0, levels.tall * 2.0);
    let plot = b.add(
        window,
        draw::frame("plot", -from, levels.zero - g.head - levels.tall, size.0, size.1),
    );
    let range = (-SPAN, SPAN);
    let body = draw::linear(
        180.0,
        &[(0.5, &at("#b0b0b0", 0.42)), (0.8, &at("#888888", 0.2)), (1.0, &at("#606060", 0.06))],
    );
    let holder = b.add(plot, draw::frame("heard", 0.0, 0.0, size.0, size.1));
    let area = eclipse::trace(b, holder, size, Some(body), None);
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#e0e0e0", 0.6)), 1.1)));
    let slots = [(SlotRole::Area, area), (SlotRole::Trace, line)];
    let control = heard(range, size).curve("input", PlotStyle::Area { baseline: -1000.0 }, slots);
    b.controls.insert(holder, control);

    let found = found(range, size);
    let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
    let holder = b.add(plot, draw::frame("hits", 0.0, 0.0, size.0, size.1));
    let mut stems = eclipse::lit_traces(b, holder, size, (4.0, 3.0, 0.8), 1.5, light);
    stems.push(eclipse::trace(b, holder, size, None, Some((draw::solid(LOOK.pale), 1.6))));
    found.traced(b, holder, "stems", stems);
    let holder = b.add(plot, draw::frame("each", 0.0, 0.0, size.0, size.1));
    let mut beads = eclipse::lit_traces(b, holder, size, (9.0, 5.0, 1.0), 1.25, light);
    beads.push(eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::WHITE), 6.0))));
    found.traced(b, holder, "beads", beads);
}

/// How hard a note a hit plays: its level across, 1 to 127 up.
struct Notes<'a> {
    levels: &'a Levels,
    /// Its plot in the pane: from the top, and its size.
    top: f64,
    size: (f64, f64),
}

impl<'a> Notes<'a> {
    fn new(levels: &'a Levels) -> Self {
        let g = levels.room;
        let top = g.on.pick(52.0, 60.0);
        Self {
            levels,
            top,
            size: (g.pane - 1.0, g.deck - g.head + g.on.pick(2.0, 6.0) - top),
        }
    }

    fn drawing(&self) -> Drawing {
        let param = |name: &str, id: &str| self.levels.param(name, id);
        Drawing {
            provider: "trigger.loudness",
            inputs: vec![
                param("threshold", id::THRESHOLD),
                param("dynamics", id::DYNAMICS),
                param("curve", id::VELOCITY_CURVE),
                param("least", id::VELOCITY_MIN),
                param("most", id::VELOCITY_MAX),
                feed("levels", "levels"),
                feed("velocities", "velocities"),
            ],
            x: Axis::Linear { min: -SPAN, max: 2.0 },
            y: PlotRange::linear(0.0, HARDEST),
            size: self.size,
        }
    }

    fn still(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let y = |velocity: f64| self.top + self.size.1 * (1.0 - velocity / HARDEST);
        let window = self.levels.pane(b, parent, &[y(127.0), y(64.0), y(0.0)]);
        let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.12)), (1.0, &at(LOOK.light, 0.0))]);
        b.add(window, draw::circle("light", g.pane * 0.7, y(90.0), 170.0, glow));
        for db in [-48.0, -36.0, -24.0, -12.0, 0.0] {
            let x = self.size.0 * (db + SPAN) / (SPAN + 2.0);
            b.add(window, draw::rect("line", x - 0.5, self.top, 1.0, self.size.1, hair(0.05)));
        }
        let quiet = set(11.0, 450.0, eclipse::DIM, frame::document::proto::TextAlign::Left);
        for velocity in [127.0, 64.0] {
            let place = (10.0, y(velocity) + 10.0);
            eclipse::text(b, window, "velocity", &format!("{velocity:.0}"), place, 40.0, quiet);
        }
    }

    /// The curve, and on it the last hit.
    fn last(&self, b: &mut Builder<'_>, parent: NodeId) {
        let g = self.levels.room;
        let mut window = draw::frame("notes", 0.0, g.head + self.top, self.size.0, self.size.1);
        window.clips_content = true;
        let plot = b.add(parent, window);
        let drawing = self.drawing();
        let body = eclipse::vertical(&at(LOOK.light, 0.34), &at(LOOK.light, 0.05));
        drawing.body(b, plot, "loudness", 0.0, body);
        let holder = b.add(plot, draw::frame("loudness", 0.0, 0.0, self.size.0, self.size.1));
        let lit = self.levels.lit(b, holder, self.size, (4.8, 3.0, 1.0), 1.5);
        drawing.traced(b, holder, "loudness", lit);
        let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
        let holder = b.add(plot, draw::frame("last", 0.0, 0.0, self.size.0, self.size.1));
        let mut dot = eclipse::lit_traces(b, holder, self.size, (12.0, 7.0, 1.0), 1.25, light);
        dot.push(eclipse::trace(b, holder, self.size, None, Some((draw::solid(eclipse::WHITE), 8.0))));
        drawing.traced(b, holder, "last", dot);
    }
}

/// The last hits in the mixer's strip.
fn strip() -> Drawn {
    crate::eclipse_strip::small(
        "Hits in a strip",
        "fts.drum-trigger.pro strip",
        84.0,
        |b, window, size| {
            // The last of it, as wide as the window.
            let whole = (size.0 * 3.0, size.1);
            let plot = b.add(window, draw::frame("hits", size.0 - whole.0, 0.0, whole.0, whole.1));
            let range = (-44.0, 2.0);
            let sound = heard(range, whole);
            sound.body(b, plot, "input", -1000.0, draw::solid(&at("#b0b0b0", 0.4)));
            found(range, whole).line(b, plot, "stems", (draw::solid(LOOK.light), 1.8), None);
        },
        |_, _| {},
    )
}
