//! The pitch shifter in Eclipse: the sound as it went in and, in light, as
//! it comes out, and over it the interval between the two, to pull.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, CurveInput, DragMode, HandleAxis, PlotRange};
use frame::surface::widgets::Builder;

use pitch::id;

use crate::eclipse::{self, Screen, Theme, at, number, set};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, whole};
use crate::eclipse_levels::{Drawing, Levels, handle, one_row};
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_sound::{DEEP, MARKS, Sound};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

/// Pitch, tuning and voices: green.
pub(crate) const LOOK: Theme = Theme {
    light: "#46e07c",
    pale: "#b8f7cd",
    ..Theme::NEUTRAL
};

const NS: &str = "pitch";
const POWER: &str = "pitch/on";

/// What each engine is for, in `pitch::ENGINES`' order.
const ENGINES: [&str; 7] = [
    "One voice",
    "Any sound",
    "Grain",
    "Chords",
    "Octaves",
    "Octaves down, divider",
    "Octaves down, sub",
];

/// The ruler either side of no shift, semitones: two octaves and its ends.
const REACH: f64 = 26.0;

/// The pitch shifter's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn pitch() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, pitch::parameters());
        let mut scene = plugin_faces::face::canvas("Pitch", |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.pitch.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "pitch",
        name: "Pitch",
        description: "Every part of the pitch shifter: the interval it shifts by over the sound before and after it, what kind of sound it is made for, the mix and the output.",
        schema: effect_schemas::PITCH_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::sound("fts.pitch.pro strip", NS, LOOK, 12_000.0),
        ],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: [("before", "spectrum_input"), ("after", "spectrum"), ("out", "output")]
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .into(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    let zero = g.head + g.on.pick(104.0, 124.0);
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: DEEP,
        zoom: None,
    };
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: 30.0,
        high: 12_000.0,
    };
    let ruler = Ruler::new(&levels);
    ground(b, LOOK, g, root);
    levels.lines(b, root, &MARKS);
    sound.lines(
        b,
        root,
        &[
            (50.0, ""),
            (100.0, "100"),
            (200.0, ""),
            (500.0, ""),
            (1000.0, "1k"),
            (2000.0, ""),
            (5000.0, ""),
            (10_000.0, "10k"),
        ],
    );
    ruler.still(b, root);
    levels.scale(b, root, &MARKS);

    // What moves.
    sound.both(b, root, "before", "after");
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

    // And what stands still over it.
    ruler.handles(b, root);
    let columns = [0.17, 0.35, 0.565, 0.75, 0.9].map(|at| at * g.right);
    let big = |x: f64| ((x, g.row), g.big);
    deck.knob(b, root, (id::SEMITONES, "Semitones", ""), big(columns[0]), number(0, true));
    deck.knob(b, root, (id::CENTS, "Fine", "cents"), big(columns[1]), number(0, true));
    let k = g.k;
    let kind = (columns[2] - 84.0 * k, g.row - 18.0 * k, 168.0 * k, 36.0 * k);
    deck.choice(b, root, (id::ENGINE, "Made for"), kind, Face::Main, &ENGINES, &[], false);
    deck.knob(b, root, (id::MIX, "Mix", "%"), big(columns[3]), whole());
    let place = ((columns[4] + 8.0, g.row - 14.0 * k), 26.0 * k);
    deck.knob(b, root, (id::OUTPUT, "Output", "dB"), place, number(1, true));
    LOOK.header(b, root, g.on, "Pitch", POWER);
    let heading = LOOK.window(b, root, g.on, "Pitch");
    LOOK.rest(b, heading, g.on);
    LOOK.footer(b, root, g.on);
    finish(b, g, root, above);
}

/// The interval between what went in and what comes out.
struct Ruler<'a> {
    levels: &'a Levels,
    /// Its line under the header, and its sides.
    line: f64,
    from: f64,
    size: (f64, f64),
}

impl<'a> Ruler<'a> {
    fn new(levels: &'a Levels) -> Self {
        let g = levels.room;
        let from = 40.0;
        Self {
            levels,
            line: g.head + g.on.pick(62.0, 74.0),
            from,
            size: (g.right - 2.0 * from, 40.0),
        }
    }

    const AXIS: Axis = Axis::Linear { min: -REACH, max: REACH };

    fn x(&self, semitones: f64) -> f64 {
        self.from + (semitones + REACH) / (2.0 * REACH) * self.size.0
    }

    fn still(&self, b: &mut Builder<'_>, root: NodeId) {
        for semitones in -24..=24_i32 {
            let by = f64::from(semitones);
            let (tall, alpha) = match semitones.rem_euclid(12) {
                0 => (15.0, 0.5),
                5 | 7 => (9.0, 0.3),
                _ => (5.0, 0.16),
            };
            let line = draw::rect("tick", self.x(by) - 0.5, self.line + 8.0, 1.0, tall, hair(alpha));
            b.add(root, line);
            let says = match semitones {
                0 => "0".to_string(),
                -24 | -12 | 12 | 24 => format!("{}{} oct", if semitones < 0 { "−" } else { "+" }, semitones.abs() / 12),
                -19 | -7 | 7 | 19 => "5th".to_string(),
                _ => continue,
            };
            let colour = if semitones % 12 == 0 { eclipse::NAME } else { eclipse::DIM };
            let kind = set(11.0, 450.0, colour, TextAlign::Center);
            eclipse::text(b, root, "interval", &says, (self.x(by), self.line + 34.0), 48.0, kind);
        }
        let line = draw::rect("line", self.from, self.line - 1.0, self.size.0, 2.0, hair(0.12));
        b.add(root, eclipse::round(line, 1.0));
        // From no shift to the one it plays, which some engines round.
        let drawing = Drawing {
            provider: "pitch.shift",
            inputs: vec![
                self.levels.param("semitones", id::SEMITONES),
                self.levels.param("cents", id::CENTS),
                CurveInput::param("engine", self.levels.address(id::ENGINE)),
            ],
            x: Self::AXIS,
            y: PlotRange::linear(0.0, 1.0),
            size: self.size,
        };
        let holder = b.add(
            root,
            draw::frame("shift", self.from, self.line - self.size.1 / 2.0, self.size.0, self.size.1),
        );
        let lit = self.levels.lit(b, holder, self.size, (6.0, 4.0, 1.0), 1.25);
        drawing.traced(b, holder, "shift", lit);
        b.add(
            root,
            draw::circle("none", self.x(0.0), self.line, 3.0, draw::solid(&at(LOOK.pale, 0.9))),
        );
    }

    fn handles(&self, b: &mut Builder<'_>, root: NodeId) {
        let side = self.levels.room.on.pick(28.0, 44.0);
        let track = b.add(root, draw::frame("interval", self.from, self.line - side / 2.0, self.size.0, side));
        let grip = b.add(track, draw::frame("Semitones", 0.0, 0.0, side, side));
        self.levels.ring(b, grip, side);
        let across = HandleAxis::new(Self::AXIS);
        let control = handle(
            Some((self.levels.address(id::SEMITONES), across)),
            None,
            DragMode::XOnly,
            1.0 / 48.0,
        );
        b.controls.insert(grip, control);
    }
}
