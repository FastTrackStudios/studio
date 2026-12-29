//! The microphones in Eclipse: from where each hears, in light, turned by
//! its angle to the sound (which is at the top), and how much it takes of
//! it there; the second beside the first, to mix with it or for the other
//! side.

use effect_face::host;
use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, PlotRange};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use mic_modeling::{MICS, PATTERNS, SOURCES, id};

use crate::eclipse::{self, Form, Screen, at, number, set};
use crate::eclipse_cab::LOOK;
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, shown_while, whole};
use crate::eclipse_levels::{Drawing, Levels, button, one_row};
use crate::eclipse_menu::{Above, Face, Family, Row};
use crate::eclipse_sound::{DEEP, MARKS, Sound};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

const NS: &str = "mic";
const POWER: &str = "mic/on";
/// The picture's edge, where a microphone's most is 1.
const EDGE: f64 = 1.12;

/// The menu: what each kind is called, and which of [`MICS`] they are.
type Kind = (&'static str, std::ops::Range<usize>);
const MENU: [&[Kind]; 4] = [
    &[("Large diaphragm", 0..10)],
    &[("Large diaphragm", 10..20)],
    &[("Small diaphragm", 20..22), ("Ribbon", 22..27), ("Straight", 37..40)],
    &[("Dynamic", 27..37)],
];
const LOW_CUT: [&str; 4] = ["No low cut", "Low cut, low", "Low cut, mid", "Low cut, high"];

/// One of the two: its parameters, and its series of `mic.pattern`.
struct One {
    name: &'static str,
    kind: &'static str,
    pattern: &'static str,
    low_cut: &'static str,
    axis: &'static str,
    series: [&'static str; 3],
}

const BOTH: [One; 2] = [
    One {
        name: "First microphone",
        kind: id::TYPE_1,
        pattern: id::PATTERN_1,
        low_cut: id::FILTER_1,
        axis: id::AXIS_1,
        series: ["first", "first_quiet", "first_hears"],
    },
    One {
        name: "Second microphone",
        kind: id::TYPE_2,
        pattern: id::PATTERN_2,
        low_cut: id::FILTER_2,
        axis: id::AXIS_2,
        series: ["second", "second_quiet", "second_hears"],
    },
];

/// A microphone's name on the screen.
fn called(mic: usize) -> &'static str {
    MICS[mic].strip_prefix("Sphere ").unwrap_or(MICS[mic])
}

/// The microphones' own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn mic_modeling() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, mic_modeling::parameters());
        let mut scene = plugin_faces::face::canvas("Microphone", |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.mic-modeling.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "mic-modeling",
        name: "Microphone",
        description: "Every part of the microphones: which each is, from where it hears and how it is turned, one, two mixed or two back to back, how near they are and how loud they come out.",
        schema: effect_schemas::MIC_MODELING_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), strip()],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![(format!("{NS}/out"), "output".to_string())],
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// Where they hear, `side` large.
fn drawing(side: f64) -> Drawing {
    let param = |name: &str, id: &str| CurveInput::param(name, format!("{NS}/{id}"));
    Drawing {
        provider: "mic.pattern",
        inputs: vec![
            param("pattern_1", id::PATTERN_1),
            param("axis_1", id::AXIS_1),
            param("pattern_2", id::PATTERN_2),
            param("axis_2", id::AXIS_2),
            param("dual", id::DUAL),
            param("stereo", id::STEREO_180),
            param("link", id::LINK),
            param("solo", id::SOLO),
        ],
        x: Axis::Linear { min: -EDGE, max: EDGE },
        y: PlotRange::linear(-EDGE, EDGE),
        size: (side, side),
    }
}

/// One's picture round `(x, y)`, its most `reach` from there.
fn heard(b: &mut Builder<'_>, parent: NodeId, one: &One, (x, y): (f64, f64), reach: f64) {
    let side = reach * EDGE * 2.0;
    let window = b.add(parent, draw::frame(one.name, x - side / 2.0, y - side / 2.0, side, side));
    let middle = side / 2.0;
    let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.12)), (1.0, &at(LOOK.light, 0.0))]);
    b.add(window, draw::circle("light", middle, middle, reach, glow));
    for share in [1.0, 0.5] {
        let mut ring = draw::circle("ring", middle, middle, reach * share, draw::solid("#00000000"));
        ring = eclipse::outline(ring, hair(if share == 1.0 { 0.14 } else { 0.07 }), 1.0);
        b.add(window, ring);
    }
    b.add(
        window,
        draw::rect("across", middle - reach, middle - 0.5, reach * 2.0, 1.0, hair(0.07)),
    );
    b.add(
        window,
        draw::rect("ahead", middle - 0.5, middle - reach, 1.0, reach * 2.0, hair(0.07)),
    );
    // Where the sound comes from.
    b.add(window, draw::circle("sound", middle, middle - reach, 4.0, draw::solid("#c8c8c8")));

    let drawing = drawing(side);
    let [lit, quiet, hears] = one.series;
    drawing.body(b, window, quiet, 0.0, draw::solid(&at("#9c9c9c", 0.1)));
    drawing.line(b, window, quiet, (draw::solid(&at("#c8c8c8", 0.35)), 1.4), None);
    drawing.body(b, window, lit, 0.0, draw::solid(&at(LOOK.light, 0.2)));
    let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
    let holder = b.add(window, draw::frame("from where", 0.0, 0.0, side, side));
    let mut traces = eclipse::lit_traces(b, holder, drawing.size, (4.8, 3.0, 1.0), 1.5, light);
    traces.push(eclipse::trace(
        b,
        holder,
        drawing.size,
        None,
        Some((draw::solid(eclipse::BRIGHT), 2.0)),
    ));
    drawing.traced(b, holder, lit, traces);
    let holder = b.add(window, draw::frame("how much", 0.0, 0.0, side, side));
    let mut dot = eclipse::lit_traces(b, holder, drawing.size, (11.0, 6.0, 1.0), 1.25, light);
    dot.push(eclipse::trace(
        b,
        holder,
        drawing.size,
        None,
        Some((draw::solid(eclipse::WHITE), 7.0)),
    ));
    drawing.traced(b, holder, hears, dot);
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    let wide = Parameter::new(ParameterId::name(id::WIDTH), "Width", Unit::Percent, 0.0, 200.0, 100.0);
    sheet.map(id::WIDTH, id::WIDTH, wide, "@linear{slope 0.01, at 0}");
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
    ground(b, LOOK, g, root);
    levels.scale(b, root, &MARKS);
    let half = g.right / 2.0;
    let middle = (g.head + g.deck) / 2.0 + g.on.pick(4.0, 6.0);
    let reach = g.on.pick(142.0, 176.0);
    b.add(
        root,
        draw::rect("between", half - 0.5, g.head + 24.0, 1.0, g.deck - g.head - 32.0, hair(0.1)),
    );
    for (i, one) in BOTH.iter().enumerate() {
        let x = half * (i as f64 + 1.0) - reach - g.on.pick(24.0, 26.0);
        heard(b, root, one, (x, middle), reach);
    }

    // What moves with the sound.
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
    for (i, one) in BOTH.iter().enumerate() {
        column(b, &mut deck, root, one, (half * i as f64 + g.on.pick(20.0, 22.0), middle));
    }
    missing(b, g, root);
    knobs(b, &mut deck, root);
    LOOK.header(b, root, g.on, "Microphone", POWER);
    let heading = LOOK.window(b, root, g.on, "Microphone");
    LOOK.rest(b, heading, g.on);
    let bar = LOOK.footer(b, root, g.on);
    foot(b, &mut deck, bar);
    finish(b, g, root, above);
}

/// Said where an amp asks for its file, between the two microphones: the
/// model they are heard through isn't on this computer, so what comes in
/// goes out as it was. It isn't a button, as there is nothing to pick.
fn missing(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let here = shown_while(b, g, root, "no model", Condition::on(host::MISSING));
    let (w, h) = (g.on.pick(168.0, 200.0), g.on.pick(56.0, 68.0));
    let place = ((g.right - w) / 2.0, g.head + g.on.pick(24.0, 28.0));
    let plate = b.add(here, draw::frame("Mic model", place.0, place.1, w, h));
    b.add(
        plate,
        eclipse::round(draw::rect("body", 0.0, 0.0, w, h, draw::solid("#101010")), 16.0),
    );
    let edge = eclipse::round(draw::frame("rim", 0.5, 0.5, w - 1.0, h - 1.0), 15.5);
    b.add(plate, eclipse::outline(edge, draw::solid(&at(eclipse::WARNING, 0.5)), 1.0));
    let quiet = set(11.0, 450.0, eclipse::DIM, TextAlign::Center);
    eclipse::text(b, plate, "what", "Mic model", (w / 2.0, h * 0.27), w - 20.0, quiet);
    let loud = set(16.0, 550.0, eclipse::WARNING, TextAlign::Center);
    eclipse::text(b, plate, "how", "Not installed", (w / 2.0, h * 0.64), w - 20.0, loud);
}

/// Which it is, how it hears and how it is turned, one under the other from
/// `x`, their middle at `y`.
fn column(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId, one: &One, (x, y): (f64, f64)) {
    let g = deck.room;
    let k = g.on.pick(1.0, 1.2);
    let wide = g.on.pick(140.0, 158.0);
    let address = deck.own(one.kind);
    let columns = MENU.map(|kinds| {
        let family = |(name, mics): &'static Kind| Family {
            name,
            rows: mics.clone().map(|mic| Row::option(called(mic), &address, mic as f64)).collect(),
        };
        kinds.iter().map(family).collect()
    });
    let list = LOOK.menu_in_columns(b, deck.above, one.name, 150.0, columns.into());
    let names: Vec<&str> = (0..MICS.len()).map(called).collect();
    let place = (x, y - 88.0 * k, wide, 36.0 * k);
    LOOK.choice(b, root, one.name, &address, place, Face::Main, &[], (list, &names));
    let place = (x, y - 36.0 * k, wide, 30.0 * k);
    deck.choice(b, root, (one.pattern, "Pattern"), place, Face::Raised, &PATTERNS, &[], false);
    let place = (x, y + 6.0 * k, wide, 28.0 * k);
    deck.choice(b, root, (one.low_cut, "Low cut"), place, Face::Soft, &LOW_CUT, &[], false);
    let place = ((x + 26.0 * k, y + 68.0 * k), 15.0 * k);
    let degrees = frame::feed::proto::ValueFormat {
        unit: Some("°".into()),
        ..number(0, false)
    };
    deck.turned(b, root, Form::Beside, (one.axis, "Turned", ""), place, degrees);
}

/// What both have, and beside it how the second is heard with the first.
fn knobs(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    let lit_from_0 = |b: &mut Builder<'_>, knob: NodeId| b.controls.get_mut(&knob).expect("a knob").arc_from = Some(0.0);
    let near = deck.knob(b, root, (id::PROXIMITY, "Proximity", "%"), big(first), number(0, true));
    lit_from_0(b, near);
    let rear = deck.knob(b, root, (id::REAR_TRIM, "Rear", "dB"), big(second), number(1, true));
    lit_from_0(b, rear);
    let (w, h) = (116.0 * k, 32.0 * k);
    for (id, name, y) in [(id::DUAL, "Two mixed", -37.0), (id::STEREO_180, "Back to back", 5.0)] {
        let address = deck.own(id);
        button(b, LOOK, root, name, &address, (middle - w / 2.0, g.row + y * k, w, h));
    }
    let (dual, stereo) = (deck.address(id::DUAL), Condition::on(deck.address(id::STEREO_180)));
    let mixed = shown_while(b, g, root, "not back to back", stereo.clone().negated());
    let mixed = shown_while(b, g, mixed, "two mixed", Condition::on(dual));
    deck.knob(b, mixed, (id::MIX, "Mix", "%"), big(fourth), whole());
    let align = deck.knob(b, mixed, (id::ALIGN, "Align", "cm"), big(fifth), number(2, true));
    lit_from_0(b, align);
    let turned = shown_while(b, g, root, "back to back", stereo);
    let pan = deck.knob(b, turned, (id::PAN, "Pan", ""), big(fourth), number(0, true).mark(0.0, "C"));
    lit_from_0(b, pan);
    deck.knob(b, turned, (id::WIDTH, "Width", "%"), big(fifth), whole());
    let place = ((side + 8.0, g.row - 14.0 * k), 26.0 * k);
    let out = deck.knob(b, root, (id::OUTPUT, "Output", "dB"), place, number(1, true));
    lit_from_0(b, out);
}

fn foot(b: &mut Builder<'_>, deck: &mut Deck<'_>, bar: NodeId) {
    let on = deck.room.on;
    let (words, wide) = (on.pick(12.0, 13.5), on.pick(1.0, 1.15));
    let mut x = 14.0;
    for (id, name, w, says) in [
        (id::SOURCE, "Recorded with", 168.0, &SOURCES[..]),
        (id::SOLO, "Hear", 100.0, &["Both", "First", "Second"]),
    ] {
        deck.foot_choice(b, bar, (id, name), (x, w * wide), says);
        x += w * wide + 10.0;
    }
    for (id, name) in [
        (id::LINK, "Second as the first"),
        (id::SWAP, "Swap front and rear"),
        (id::PHASE, "Invert"),
    ] {
        deck.foot_word(b, bar, (id, name), x);
        x += 18.0 + eclipse::width(name, words) + 8.0;
    }
}

/// The first's in the mixer's strip.
fn strip() -> Drawn {
    crate::eclipse_strip::small(
        "A microphone in a strip",
        "fts.mic-modeling.pro strip",
        84.0,
        |b, window, size| {
            let side = size.1 * 1.04;
            let plot = b.add(
                window,
                draw::frame("from where", (size.0 - side) / 2.0, (size.1 - side) / 2.0, side, side),
            );
            let line = |name, x, y, w, h| draw::rect(name, x, y, w, h, draw::solid(&at(eclipse::RIM, 0.16)));
            b.add(window, line("across", 0.0, size.1 / 2.0 - 0.3, size.0, 0.6));
            b.add(window, line("ahead", size.0 / 2.0 - 0.3, 0.0, 0.6, size.1));
            let drawing = drawing(side);
            drawing.line(b, plot, "second", (draw::solid(&at("#c8c8c8", 0.6)), 1.0), None);
            drawing.body(b, plot, "first", 0.0, draw::solid(&at(LOOK.light, 0.4)));
            drawing.line(b, plot, "first", (draw::solid(LOOK.pale), 1.4), None);
        },
        |_, _| {},
    )
}
