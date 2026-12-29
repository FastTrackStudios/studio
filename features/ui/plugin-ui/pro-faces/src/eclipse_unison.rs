//! The unison in Eclipse: where each voice sits, from left to right and how
//! far out of tune, the outermost to pull; and beside it the sound before
//! and after its voices.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, DragMode, HandleAxis, PlotRange};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use unison::id;

use crate::eclipse::{self, Screen, at, number, set};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, measured, whole};
use crate::eclipse_levels::{Drawing, Levels, handle};
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_pitch::LOOK;
use crate::eclipse_sound::{DEEP, MARKS, Sound};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

const NS: &str = "unison";
const POWER: &str = "unison/on";

/// What each engine is for, in `unison::ENGINES`' order.
const ENGINES: [&str; 3] = ["One voice", "Any sound", "Grain"];

/// The field's edges, a little past the widest: % of the way to a side, and
/// cents.
const WIDE: f64 = 116.0;
const OUT_OF_TUNE: f64 = 58.0;

/// The unison's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn unison() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, unison::parameters());
        let mut scene = plugin_faces::face::canvas("Unison", |b, root| build(b, screen, root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.unison.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "unison",
        name: "Unison",
        description: "Every part of the unison: how many voices, how far each is from the middle and out of tune, how much later they come, and the sound before and after them.",
        schema: effect_schemas::UNISON_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::sound("fts.unison.pro strip", NS, LOOK, 12_000.0),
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

fn build(b: &mut Builder<'_>, on: Screen, root: NodeId, sheet: &mut Sheet) {
    // The contract counts the cents as a plain number.
    let cents = Parameter::new(
        ParameterId::name(id::DETUNE),
        "Detune",
        Unit::Other("cents".into()),
        0.0,
        50.0,
        12.0,
    );
    sheet.map(id::DETUNE, id::DETUNE, cents, "");
    let mut g = Room::new(on);
    g.pane = (g.right * 0.5).round();
    let zero = g.head + 26.0;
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
        from: g.pane,
        low: 40.0,
        high: 12_000.0,
    };
    let field = Field {
        levels: &levels,
        size: (g.pane - 1.0, g.deck - g.head + on.pick(6.0, 10.0)),
    };
    ground(b, LOOK, g, root);
    levels.lines(b, root, &MARKS);
    sound.lines(
        b,
        root,
        &[
            (100.0, "100"),
            (200.0, ""),
            (500.0, ""),
            (1000.0, "1k"),
            (2000.0, ""),
            (5000.0, ""),
            (10_000.0, "10k"),
        ],
    );
    let lines = [50.0, 25.0, -25.0, -50.0].map(|cents| Field::y(field.size.1, cents));
    let window = levels.pane(b, root, &lines);
    field.still(b, window);
    levels.scale(b, root, &MARKS);

    // What moves.
    sound.both(b, root, "before", "after");
    sound.output(b, root, "out");
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on,
    };
    let mut deck = Deck {
        look: LOOK,
        room: g,
        sheet,
        above,
    };
    deck.dark(b, root);

    // And what stands still over it.
    field.handle(b, root);
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    deck.knob(b, root, (id::VOICES, "Voices", ""), big(first), whole());
    deck.knob(b, root, (id::DETUNE, "Detune", "cents"), big(second), whole());
    deck.knob(b, root, (id::SPREAD, "Spread", "%"), big(fourth), whole());
    deck.knob(b, root, (id::DELAY, "Delay", "ms"), big(fifth), whole());
    let kind = (middle - 64.0 * k, g.row - 18.0 * k, 128.0 * k, 36.0 * k);
    deck.choice(b, root, (id::ENGINE, "Made for"), kind, Face::Main, &ENGINES, &[], false);
    deck.beside(b, root, (id::DRY, "Dry"), 3, measured(0, false));
    deck.beside(b, root, (id::WET, "Voice level"), 4, measured(0, false));
    let place = ((side + 8.0, g.row - 14.0 * k), 26.0 * k);
    deck.knob(b, root, (id::OUTPUT, "Output", "dB"), place, number(1, true));
    LOOK.header(b, root, on, "Unison", POWER);
    let heading = LOOK.window(b, root, on, "Unison");
    LOOK.rest(b, heading, on);
    LOOK.footer(b, root, on);
    finish(b, g, root, above);
}

/// The voices between left and right, over and under the note.
struct Field<'a> {
    levels: &'a Levels,
    size: (f64, f64),
}

impl Field<'_> {
    fn across() -> Axis {
        Axis::Linear { min: -WIDE, max: WIDE }
    }

    /// Where so far out of tune is, of a field `h` high.
    fn y(h: f64, cents: f64) -> f64 {
        h * 0.5 - cents / OUT_OF_TUNE * h * 0.5
    }

    /// The field and its voices, in the `window` it has.
    fn still(&self, b: &mut Builder<'_>, window: NodeId) {
        let (w, h) = self.size;
        let y = |cents: f64| Self::y(h, cents);
        let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.13)), (1.0, &at(LOOK.light, 0.0))]);
        b.add(window, draw::circle("light", w / 2.0, h / 2.0, h * 0.62, glow));
        b.add(window, draw::rect("in tune", 0.0, h / 2.0 - 0.5, w, 1.0, hair(0.18)));
        b.add(window, draw::rect("middle", w / 2.0 - 0.5, 0.0, 1.0, h, hair(0.12)));
        let quiet = |align| set(11.0, 450.0, eclipse::DIM, align);
        for (says, x, align) in [("Left", 12.0, TextAlign::Left), ("Right", w - 12.0, TextAlign::Right)] {
            eclipse::text(b, window, "side", says, (x, h / 2.0 + 14.0), 60.0, quiet(align));
        }
        for cents in [25.0, 50.0] {
            eclipse::text(
                b,
                window,
                "cents",
                &format!("+{cents:.0}"),
                (w / 2.0 + 8.0, y(cents) + 9.0),
                40.0,
                quiet(TextAlign::Left),
            );
            eclipse::text(
                b,
                window,
                "cents",
                &format!("−{cents:.0}"),
                (w / 2.0 + 8.0, y(-cents) - 8.0),
                40.0,
                quiet(TextAlign::Left),
            );
        }
        let plot = b.add(window, draw::frame("voices", 0.0, 0.0, w, h));
        let param = |name: &str, id: &str| self.levels.param(name, id);
        let drawing = Drawing {
            provider: "unison.voices",
            inputs: vec![
                param("voices", id::VOICES),
                param("detune", id::DETUNE),
                param("spread", id::SPREAD),
            ],
            x: Self::across(),
            y: PlotRange::linear(-OUT_OF_TUNE, OUT_OF_TUNE),
            size: self.size,
        };
        drawing.line(b, plot, "stems", (draw::solid(&at(LOOK.light, 0.35)), 1.5), None);
        let holder = b.add(plot, draw::frame("each", 0.0, 0.0, w, h));
        let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
        let mut dots = eclipse::lit_traces(b, holder, self.size, (14.0, 8.0, 1.0), 1.25, light);
        dots.push(eclipse::trace(b, holder, self.size, None, Some((draw::solid(eclipse::WHITE), 8.0))));
        drawing.traced(b, holder, "each", dots);
        // The sound itself, in the middle.
        b.add(window, draw::circle("dry", w / 2.0, h / 2.0, 6.0, draw::solid("#c8c8c8")));
    }

    /// The last voice: how far to the side, and how far out of tune.
    fn handle(&self, b: &mut Builder<'_>, root: NodeId) {
        let g = self.levels.room;
        let side = g.on.pick(28.0, 44.0);
        let plot = b.add(root, draw::frame("field", 0.0, g.head, self.size.0, self.size.1));
        let grip = b.add(plot, draw::frame("Detune and spread", 0.0, 0.0, side, side));
        self.levels.ring(b, grip, side);
        let across = HandleAxis::new(Self::across());
        let up = HandleAxis::new(Axis::Linear {
            min: -OUT_OF_TUNE,
            max: OUT_OF_TUNE,
        });
        let of = |id: &str| self.levels.address(id);
        let control = handle(Some((of(id::SPREAD), across)), Some((of(id::DETUNE), up)), DragMode::Free, 0.02);
        b.controls.insert(grip, control);
    }
}
