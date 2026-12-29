//! The modulation's drawer: the eight sources with the picked one's picture
//! and controls, the fifty routes, and the six pads.

use frame::surface::proto::{Axis, HandleAxis, InputSource, MenuItem, Orientation};
use saturation::multiband::{BandModParam, ModTarget};

use super::*;

const PAGE: &str = "sat/mod_page";
const SOURCE: &str = "sat/source";
/// What the row under the steps sets of each.
const STEP_ROW: &str = "sat/step_row";
const ROUTES: &str = "sat/routes";
const SHOWN: usize = 10;
const PAGES: usize = mb::MAX_MOD_SLOTS / SHOWN;
const STEPS: usize = 16;

const KINDS: [&str; 4] = ["Step LFO", "Envelope", "Follower", "MIDI"];
const RESPONSES: [&str; 6] = ["Linear", "Square", "Square root", "S curve", "Inverse", "Switch"];

/// Where a source's picture is in the drawer.
const PICTURE: (f64, f64, f64) = (24.0, 124.0, TRAY - 48.0);
const TALL: f64 = 196.0;
const STEPS_TALL: f64 = 142.0;
/// The number of samples a scrolling picture remembers.
const REMEMBERED: u32 = 240;

/// Records what is drawn by a source's or a route's number.
pub(super) fn take(sheet: &mut Sheet) {
    let each = [
        mb::id::MOD_KIND,
        mb::id::MOD_SYNC,
        mb::id::MOD_NOTE,
        mb::id::MOD_RATE,
        mb::id::MOD_MODE,
        mb::id::MOD_ATTACK,
        mb::id::MOD_RELEASE,
        "mod_length",
        "mod_cc",
        "mod_delay",
        "mod_hold",
        "mod_decay",
        "mod_sustain",
        "mod_threshold",
        "mod_transients",
        "mod_trigger",
        "mod_curve",
        "mod_neutral",
        "mod_random",
        "mod_offset",
        "mod_balance",
        "mod_attack_shape",
        "mod_decay_shape",
        "mod_release_shape",
        "mod_period",
        "mod_snap",
    ];
    for source in 0..mb::MAX_MOD_SOURCES {
        for base in each {
            sheet.take(&indexed_id(base, source));
        }
        for step in 1..=STEPS {
            for of in ["step", "glide", "shape", "variation"] {
                sheet.take(&indexed_id(&format!("mod_{of}_{step}"), source));
            }
        }
    }
    for route in 0..mb::MAX_MOD_SLOTS {
        for base in [mb::id::MOD_SRC, mb::id::MOD_TARGET, mb::id::MOD_DEPTH, "mod_bypass", "mod_invert"] {
            sheet.take(&indexed_id(base, route));
        }
    }
    for pad in 0..mb::PADS {
        for base in ["pad_X", "pad_Y", "pad_bipolar"] {
            sheet.take(&indexed_id(base, pad));
        }
    }
}

pub(super) fn drawer(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, above: Above) {
    const PAGE_NAMES: [&str; 3] = ["Sources", "Routes", "Pads"];
    sheet.local("mod_page", "Modulation", &PAGE_NAMES);
    let numbers: Vec<String> = (1..=mb::MAX_MOD_SOURCES).map(|n| n.to_string()).collect();
    sheet.local("source", "Source", &numbers.iter().map(String::as_str).collect::<Vec<_>>());
    sheet.local("step_row", "Each step", &STEP_ROWS);
    let pages: Vec<String> = (0..PAGES).map(|p| format!("{}–{}", p * SHOWN + 1, (p + 1) * SHOWN)).collect();
    let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
    sheet.local("routes", "Routes", &pages);

    let page = tray(b, g, above, "modulation", 1.0, 500.0);
    tabs(b, page, PAGE, &PAGE_NAMES, (24.0, 16.0, 28.0), 8.0);
    let [of_sources, of_routes, of_pads] = [0.0, 1.0, 2.0].map(|n| within(b, page, "page", Condition::any_of(PAGE, &[n])));
    sources(b, of_sources, above);
    tabs(b, of_routes, ROUTES, &pages, (594.0, 16.0, 28.0), 6.0);
    routes(b, of_routes, above);
    pads(b, sheet, of_pads);
}

/// A part of the drawer that is there while `when` holds.
fn within(b: &mut Builder<'_>, page: NodeId, name: &str, when: Condition) -> NodeId {
    let holder = b.add(page, draw::frame(name, 0.0, 0.0, TRAY, 500.0));
    only(b, holder, when);
    holder
}

/// The options of local control `address`, in a row.
fn tabs(b: &mut Builder<'_>, page: NodeId, address: &str, names: &[&str], (mut x, y, h): (f64, f64, f64), gap: f64) {
    for (i, name) in names.iter().enumerate() {
        let w = 18.0 + eclipse::width(name, 12.0);
        let here = Condition::any_of(address, &[i as f64]);
        tab(b, page, name, (x, y, w, h), 12.0, &here, (vec![to(address, i as f64)], Vec::new()));
        x += w + gap;
    }
}

/// The address of `base` of the source, route or pad that is repeated.
fn own(base: &str) -> String {
    format!("{NS}/{base}_{{n}}")
}

fn param(name: &str, address: String) -> CurveInput {
    CurveInput::param(name, address)
}

fn stream(name: &str, address: String) -> CurveInput {
    CurveInput {
        name: name.into(),
        source: InputSource::Stream {
            id: frame::surface::proto::EntryId::new(address),
            channel: Some(0),
        },
    }
}

/// A value of -1 to 1 that a feed tells, as 0 to 1; its middle while there
/// is none.
fn both_ways(feed: &str) -> String {
    format!("0.5+0.5*clamp(or(feed({feed},0),0),-1,1)")
}

// ── the sources ─────────────────────────────────────────────────────────

fn sources(b: &mut Builder<'_>, page: NodeId, above: Above) {
    for source in 0..mb::MAX_MOD_SOURCES {
        card(b, page, source);
    }
    let each = b.add(page, draw::frame("source {n}", 0.0, 0.0, TRAY, 500.0));
    picked_of(b, each, mb::MAX_MOD_SOURCES, SOURCE);
    rule(b, each, 338.0);
    let kind = own(mb::id::MOD_KIND);
    let list = LOOK.menu(b, above, "kinds of source", 140.0, options(&kind, &KINDS), Some(each));
    caption(b, each, "Source", (28.0, 360.0));
    LOOK.choice(
        b,
        each,
        "Source",
        &kind,
        (24.0, 372.0, 128.0, 30.0),
        Face::Raised,
        &[],
        (list, &KINDS),
    );

    let trigger = own("mod_trigger");
    const TRIGGERS: [&str; 3] = ["Off", "Retrigger", "Legato"];
    let restarts = LOOK.menu(b, above, "restarts on", 130.0, options(&trigger, &TRIGGERS), Some(each));
    let curve = own("mod_curve");
    let responses = LOOK.menu(b, above, "responses", 140.0, options(&curve, &RESPONSES), Some(each));
    let menus = Menus {
        above,
        each,
        restarts: (restarts, &TRIGGERS),
        responses: (responses, &RESPONSES),
    };
    let parts: [fn(&mut Builder<'_>, NodeId, &Menus); 4] = [lfo, envelope, follower, midi];
    for (value, part) in parts.into_iter().enumerate() {
        let here = within(b, each, KINDS[value], Condition::any_of(kind.as_str(), &[value as f64]));
        part(b, here, &menus);
    }
}

/// One of the eight: its number, what it is, and where it is now.
fn card(b: &mut Builder<'_>, page: NodeId, source: usize) {
    let (w, h) = (108.0, 46.0);
    let root = b.add(
        page,
        draw::frame(&format!("Source {}", source + 1), 24.0 + 114.0 * source as f64, 60.0, w, h),
    );
    let ground = |colour: String| eclipse::round(draw::rect("ground", 0.0, 0.0, w, h, draw::solid(&colour)), 14.0);
    b.add(root, ground(at(eclipse::HAIR, 0.045)));
    let hover = b.add(root, ground(at(eclipse::HAIR, 0.07)));
    let kind = format!("{NS}/{}", indexed_id(mb::id::MOD_KIND, source));
    let here = Condition::any_of(SOURCE, &[source as f64]);
    for lit in [false, true] {
        let face = b.add(root, draw::frame(if lit { "picked" } else { "at rest" }, 0.0, 0.0, w, h));
        only(b, face, if lit { here.clone() } else { here.clone().negated() });
        if lit {
            b.add(face, ground(at(LOOK.light, 0.17)));
        }
        let number = set(13.0, 600.0, if lit { eclipse::WHITE } else { eclipse::TEXT }, TextAlign::Center);
        eclipse::text(b, face, "number", &(source + 1).to_string(), (18.0, 15.0), 16.0, number);
        let holder = b.add(face, draw::frame("kind", 30.0, 5.0, w - 34.0, 20.0));
        let name = set(12.0, 450.0, if lit { eclipse::WHITE } else { eclipse::SCALE }, TextAlign::Left);
        let value = eclipse::text(b, holder, "value", "", (0.0, 10.0), w - 34.0, name);
        let says = Control::new(ControlKind::Readout)
            .bound(Binding::param(kind.as_str()))
            .formatted(ValueFormat::labels(&KINDS))
            .slot(SlotRole::Value, value.0);
        b.controls.insert(holder, says);
    }
    let now = both_ways(&format!("{NS}/{}", indexed_id("source", source)));
    let (middle, half, y) = (w / 2.0, 40.0, 35.0);
    b.add(root, draw::rect("track", middle - half, y - 1.0, 2.0 * half, 2.0, hair(0.12)));
    let bar = b.add(root, draw::rect("bar", middle, y - 1.0, half, 2.0, draw::solid(LOOK.light)));
    push(
        b,
        bar,
        Motion::new(Target::StretchX).input(now.as_str()).range(-1.0, 1.0).pivot(0.0, 0.5),
    );
    let dot = b.add(root, draw::circle("now", middle, y, 3.0, draw::solid(eclipse::WHITE)));
    push(b, dot, Motion::new(Target::X).input(now).range(-half, half));
    let picks = Control::new(ControlKind::Button { mode: ButtonMode::Trigger })
        .interacting(Interact {
            press: vec![to(SOURCE, source as f64)],
            ..Interact::default()
        })
        .slot(SlotRole::Hovered, hover.0);
    b.controls.insert(root, picks);
}

/// The menus every kind of source has, and where more are put.
struct Menus {
    above: Above,
    each: NodeId,
    restarts: (NodeId, &'static [&'static str]),
    responses: (NodeId, &'static [&'static str]),
}

/// A choice with its name over it, in the row under the picture.
fn choice(b: &mut Builder<'_>, part: NodeId, name: &str, base: &str, (x, w): (f64, f64), (list, says): (NodeId, &[&str])) {
    caption(b, part, name, (x + 4.0, 360.0));
    LOOK.choice(b, part, name, &own(base), (x, 372.0, w, 30.0), Face::Raised, &[], (list, says));
}

fn switch(b: &mut Builder<'_>, part: NodeId, name: &str, base: &str, x: f64) {
    let w = 18.0 + eclipse::width(name, 12.0);
    LOOK.word(b, part, name, &own(base), (x, 372.0, w, 30.0));
}

type Turned<'a> = (&'a str, &'a str, ValueFormat);

/// The knobs of the last row.
fn knobs(b: &mut Builder<'_>, part: NodeId, all: Vec<Turned<'_>>) -> Vec<NodeId> {
    let apart = if all.len() > 8 { 92.0 } else { 104.0 };
    let each = all.into_iter().enumerate();
    each.map(|(i, (base, name, format))| small(b, part, (&own(base), name), (62.0 + apart * i as f64, 444.0), format))
        .collect()
}

fn whole() -> ValueFormat {
    number(0, false)
}

/// The dark ground of a picture.
fn picture(b: &mut Builder<'_>, part: NodeId, tall: f64) -> NodeId {
    let (x, y, w) = PICTURE;
    let mut box_ = eclipse::round(draw::frame("picture", x, y, w, tall), 14.0);
    box_.fills = vec![draw::solid(&at("#070707", 0.6))];
    box_.clips_content = true;
    b.add(part, box_)
}

/// A lit line over its own light, in `holder` as large as `size`.
fn seen(b: &mut Builder<'_>, holder: NodeId, size: (f64, f64), control: Control) {
    let fall = draw::linear(180.0, &[(0.0, &at(HOT, 0.42)), (1.0, &at(WARM, 0.05))]);
    let area = eclipse::trace(b, holder, size, Some(fall), None);
    let mut lines = eclipse::lit_traces(b, holder, size, (4.0, 5.0, 0.8), 1.4, |alpha| draw::solid(&at(HOT, alpha)));
    lines.push(eclipse::trace(b, holder, size, None, Some((draw::solid(WHITE_HOT), 2.0))));
    let control = slotted(slotted(control, SlotRole::Area, [area]), SlotRole::Trace, lines);
    b.controls.insert(holder, control);
}

// ── a step LFO ──

const STEP_ROWS: [&str; 3] = ["Glide", "Glide shape", "Variation"];
/// `XlfoWave`'s place of the sixteen steps.
const DRAWN: f64 = 6.0;

fn lfo(b: &mut Builder<'_>, part: NodeId, menus: &Menus) {
    const WAVES: [&str; 9] = [
        "Sine", "Triangle", "Saw up", "Saw down", "Square", "Random", "16 steps", "16 steps", "16 steps",
    ];
    let mode = own(mb::id::MOD_MODE);
    let drawn = Condition {
        at_least: DRAWN - 0.5,
        ..Condition::on(mode.as_str())
    };
    let here = within(b, part, "steps", drawn.clone());
    steps(b, here);
    let here = within(b, part, "a wave", drawn.negated());
    wave(b, here);

    let waves = LOOK.menu(b, menus.above, "waves", 130.0, options(&mode, &WAVES[..7]), Some(menus.each));
    choice(b, part, "Shape", mb::id::MOD_MODE, (162.0, 112.0), (waves, &WAVES));
    choice(b, part, "Restarts on", "mod_trigger", (284.0, 108.0), menus.restarts);
    choice(b, part, "Response", "mod_curve", (402.0, 112.0), menus.responses);
    switch(b, part, "Snap", "mod_snap", 526.0);
    switch(b, part, "In time", mb::id::MOD_SYNC, 584.0);
    let timed = within(b, part, "in time", Condition::on(own(mb::id::MOD_SYNC)));
    let (notes, says) = note_values(b, menus);
    let says: Vec<&str> = says.iter().map(String::as_str).collect();
    choice(b, timed, "Every", mb::id::MOD_NOTE, (654.0, 92.0), (notes, &says));
    const PERIODS: [&str; 5] = ["×1", "×2", "×4", "×8", "×16"];
    let periods = LOOK.menu(
        b,
        menus.above,
        "times",
        100.0,
        options(&own("mod_period"), &PERIODS),
        Some(menus.each),
    );
    choice(b, timed, "Times", "mod_period", (756.0, 74.0), (periods, &PERIODS));

    let all = vec![
        ("mod_length", "Steps", whole()),
        (mb::id::MOD_ATTACK, "Phase", whole()),
        (mb::id::MOD_RELEASE, "Glide", whole()),
        ("mod_offset", "Rate offset", number(0, true)),
        ("mod_balance", "Balance", whole()),
        ("mod_random", "Random", whole()),
        (mb::id::MOD_RATE, "Rate, Hz", plain()),
    ];
    let knobs = knobs(b, part, all);
    // In time it has a note's length, not a rate.
    if let Some(rate) = knobs.last().and_then(|id| b.controls.get_mut(id)) {
        rate.show_if = Some(Condition::on(own(mb::id::MOD_SYNC)).negated());
    }
}

/// The lengths of a note in a menu, the dotted ones and the triplets behind
/// it; and what each is called.
fn note_values(b: &mut Builder<'_>, menus: &Menus) -> (NodeId, Vec<String>) {
    let says: Vec<String> = (mb::NOTE_VALUE_LABELS.iter())
        .map(|label| label.replace('D', " dot").replace('T', " trip"))
        .collect();
    let note = own(mb::id::MOD_NOTE);
    // Straight, dotted and triplet stand in turn.
    let rows = |of: usize| -> Vec<Row> {
        let every = says.iter().enumerate().skip(of).step_by(3);
        every.map(|(i, label)| Row::option(label, &note, i as f64)).collect()
    };
    let (dotted, triplets) = (rows(1), rows(2));
    let mut all = rows(0);
    let first = all.len();
    all.extend([leading("Dotted"), leading("Triplets")]);
    let menu = LOOK.menu(b, menus.above, "note values", 120.0, all, Some(menus.each));
    for (i, (name, rows)) in [("dotted", dotted), ("triplets", triplets)].into_iter().enumerate() {
        let sub = LOOK.menu(b, menus.above, name, 120.0, rows, Some(menus.each));
        leads(b, menu, first + i, sub);
    }
    (menu, says)
}

/// The steps are the picture and the control: each is drawn up or down.
fn steps(b: &mut Builder<'_>, part: NodeId) {
    let (x0, y0, w) = PICTURE;
    let (tall, each) = (STEPS_TALL, w / STEPS as f64);
    // Room over the highest for the value under the pointer.
    let most = tall / (tall - 36.0);
    let box_ = picture(b, part, tall);
    b.add(box_, draw::rect("zero", 0.0, tall / 2.0 - 0.5, w, 1.0, hair(0.16)));
    for beat in 1..4 {
        let x = w * f64::from(beat) / 4.0;
        b.add(box_, draw::rect("beat", x - 0.5, 8.0, 1.0, tall - 16.0, hair(0.1)));
    }
    let inputs = || {
        let mut inputs = vec![param("length", own("mod_length")), stream("phase", own("source_phase"))];
        for step in 1..=STEPS {
            for of in ["step", "glide", "shape"] {
                inputs.push(param(&format!("{of}_{step}"), own(&format!("mod_{of}_{step}"))));
            }
        }
        inputs
    };
    let drawn = |series: &str| {
        let space = (
            Axis::Linear {
                min: 0.0,
                max: STEPS as f64,
            },
            PlotRange::linear(-most, most),
        );
        pictured("sat.steps", inputs(), series, PlotStyle::Area { baseline: 0.0 }, space)
    };
    let holder = b.add(box_, draw::frame("steps", 0.0, 0.0, w, tall));
    let edge = 18.0 / tall;
    let fall = draw::linear(
        180.0,
        &[(edge, HOTTEST), (0.42, WARM), (0.5, WARM), (0.58, WARM), (1.0 - edge, HOTTEST)],
    );
    let body = eclipse::trace(b, holder, (w, tall), Some(fall), None);
    b.controls.insert(holder, slotted(drawn("steps"), SlotRole::Area, [body]));
    let holder = b.add(box_, draw::frame("the step now", 0.0, 0.0, w, tall));
    let light = eclipse::lit_traces(b, holder, (w, tall), (3.0, 6.0, 0.9), 1.4, |alpha| draw::solid(&at(HOT, alpha)));
    let body = eclipse::trace(b, holder, (w, tall), Some(draw::solid(WHITE_HOT)), None);
    let control = slotted(drawn("now"), SlotRole::Trace, light);
    b.controls.insert(holder, slotted(control, SlotRole::Area, [body]));

    let past = |step: usize| {
        let played = Condition {
            at_least: step as f64 + 0.5,
            ..Condition::on(own("mod_length"))
        };
        played.negated()
    };
    for step in 0..STEPS {
        let x = each * step as f64;
        let lane = b.add(box_, draw::frame(&format!("Step {}", step + 1), x, 0.0, each, tall));
        let over = b.add(lane, draw::frame("under the pointer", 0.0, 0.0, each, tall));
        b.add(over, draw::rect("ground", 0.0, 0.0, each, tall, hair(0.07)));
        let figures = set(11.0, 600.0, eclipse::WHITE, TextAlign::Center);
        let value = eclipse::text(b, over, "value", "", (each / 2.0, 9.0), each, figures);
        let mut shade = draw::rect("not played", 0.0, 0.0, each, tall, draw::solid(&at("#0c0c0c", 0.74)));
        if step + 1 == STEPS {
            // The picture's own corners.
            shade.corner_radii.top_right = 14.0;
            shade.corner_radii.bottom_right = 14.0;
        }
        let shade = b.add(lane, shade);
        only(b, shade, past(step));
        let kind = ControlKind::Fader {
            orientation: Orientation::Vertical,
        };
        let control = Control::new(kind)
            .bound(Binding::param(own(&format!("mod_step_{}", step + 1))))
            .formatted(number(0, true))
            .slot(SlotRole::Hovered, over.0)
            .slot(SlotRole::Value, value.0);
        b.controls.insert(lane, control);
    }

    let y = y0 + tall + 25.0;
    for (row, of) in ["glide", "shape", "variation"].into_iter().enumerate() {
        let here = within(b, part, STEP_ROWS[row], Condition::any_of(STEP_ROW, &[row as f64]));
        for step in 0..STEPS {
            let (address, x) = (own(&format!("mod_{of}_{}", step + 1)), x0 + each * (step as f64 + 0.5));
            let name = format!("{} {}", STEP_ROWS[row], step + 1);
            let node = if of == "shape" {
                glide_shape(b, here, (&name, &address), (x, y), each - 6.0)
            } else {
                let knob = Knob {
                    form: Form::Small,
                    address: &address,
                    name: &name,
                    unit: "",
                    at: (x, y),
                    radius: 9.0,
                    format: whole(),
                };
                let knob = LOOK.knob(b, here, &knob).0;
                // The row says what it is.
                if let Some(name) = child(b, knob, "name").and_then(|id| b.scene.node_mut(id)) {
                    name.visible = false;
                }
                knob
            };
            push(
                b,
                node,
                Motion::new(Target::Opacity)
                    .input(format!("step({:.1},param({}))", step as f64 + 0.5, own("mod_length")))
                    .range(0.3, 1.0),
            );
        }
    }
    caption(b, part, "Each step", (28.0, y0 + tall + 56.0));
    tabs(b, part, STEP_ROW, &STEP_ROWS, (92.0, y0 + tall + 44.0, 24.0), 4.0);
}

/// How a step glides, a press goes on to the next way.
fn glide_shape(b: &mut Builder<'_>, parent: NodeId, (name, address): (&str, &str), (x, y): (f64, f64), w: f64) -> NodeId {
    let root = b.add(parent, draw::frame(name, x - w / 2.0, y - 12.0, w, 24.0));
    let hover = b.add(root, eclipse::round(draw::rect("hover", 0.0, 0.0, w, 24.0, hair(0.12)), 12.0));
    let t = set(11.5, 500.0, eclipse::NAME, TextAlign::Center);
    let value = eclipse::text(b, root, "value", "", (w / 2.0, 12.0), w, t);
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
        .bound(Binding::param(address))
        .formatted(ValueFormat::labels(&["Line", "Square", "Root", "Sine"]))
        .slot(SlotRole::Hovered, hover.0)
        .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
    root
}

fn wave(b: &mut Builder<'_>, part: NodeId) {
    let box_ = picture(b, part, TALL);
    let size = (PICTURE.2 - 48.0, TALL);
    b.add(box_, draw::rect("zero", 0.0, TALL / 2.0 - 0.5, PICTURE.2, 1.0, hair(0.16)));
    let inputs = || vec![param("wave", own(mb::id::MOD_MODE)), param("balance", own("mod_balance"))];
    let space = || (Axis::Linear { min: 0.0, max: 1.0 }, PlotRange::linear(-1.25, 1.25));
    let holder = b.add(box_, draw::frame("wave", 24.0, 0.0, size.0, size.1));
    let control = pictured("sat.wave", inputs(), "wave", PlotStyle::Area { baseline: 0.0 }, space());
    let light = draw::linear(180.0, &[(0.1, &at(HOT, 0.4)), (0.5, &at(WARM, 0.08)), (0.9, &at(HOT, 0.4))]);
    let area = eclipse::trace(b, holder, size, Some(light), None);
    let mut lines = eclipse::lit_traces(b, holder, size, (4.0, 5.0, 0.8), 1.4, |alpha| draw::solid(&at(HOT, alpha)));
    lines.push(eclipse::trace(b, holder, size, None, Some((draw::solid(WHITE_HOT), 2.0))));
    b.controls
        .insert(holder, slotted(slotted(control, SlotRole::Area, [area]), SlotRole::Trace, lines));
    let holder = b.add(box_, draw::frame("now", 24.0, 0.0, size.0, size.1));
    let dot = b.add(holder, draw::frame("dot", size.0 / 2.0 - 16.0, size.1 / 2.0 - 16.0, 32.0, 32.0));
    b.add(dot, eclipse::soft_dot("light", (16.0, 16.0), 7.0, 3.0, HOT, 1.0));
    b.add(dot, draw::circle("bead", 16.0, 16.0, 3.4, draw::solid(eclipse::WHITE)));
    let mut inputs = inputs();
    inputs.push(stream("marker", own("source_phase")));
    let control = pictured("sat.wave", inputs, "wave", PlotStyle::Line, space());
    b.controls.insert(holder, slotted(control, SlotRole::Marker, [dot]));
}

// ── the others ──

/// What can start an envelope or be followed, by the contract's number.
const HEARD: [&str; 9] = [
    "MIDI notes",
    "Band 1",
    "Band 2",
    "Band 3",
    "Band 4",
    "Band 5",
    "Band 6",
    "Input",
    "Side chain",
];

fn envelope(b: &mut Builder<'_>, part: NodeId, menus: &Menus) {
    let box_ = picture(b, part, TALL);
    let size = (PICTURE.2 - 48.0, TALL - 20.0);
    let neutral = own("mod_neutral");
    for (from_zero, when) in [
        (true, Condition::on(neutral.as_str()).negated()),
        (false, Condition::on(neutral.as_str())),
    ] {
        let here = b.add(box_, draw::frame("envelope", 24.0, 10.0, size.0, size.1));
        only(b, here, when);
        let range = if from_zero { (-0.04, 1.08) } else { (-1.08, 1.08) };
        let zero = size.1 * range.1 / (range.1 - range.0);
        b.add(here, draw::rect("zero", -24.0, zero - 0.5, PICTURE.2, 1.0, hair(0.13)));
        let holder = b.add(here, draw::frame("shape", 0.0, 0.0, size.0, size.1));
        let inputs = [
            ("delay", "mod_delay"),
            ("attack", mb::id::MOD_ATTACK),
            ("hold", "mod_hold"),
            ("decay", "mod_decay"),
            ("sustain", "mod_sustain"),
            ("release", mb::id::MOD_RELEASE),
            ("bend_1", "mod_attack_shape"),
            ("bend_2", "mod_decay_shape"),
            ("bend_3", "mod_release_shape"),
            ("neutral", "mod_neutral"),
        ];
        let inputs = inputs.map(|(name, base)| param(name, own(base))).into();
        let space = (Axis::Linear { min: 0.0, max: 1.0 }, PlotRange::linear(range.0, range.1));
        let control = pictured("sat.envelope", inputs, "envelope", PlotStyle::Area { baseline: 0.0 }, space);
        seen(b, holder, size, control);
        // How far it is, from the engine: at the picture's edge.
        let now = b.add(here, draw::frame("now", -24.0, 0.0, 24.0, 1.0));
        b.add(now, eclipse::soft_dot("light", (12.0, 0.0), 6.0, 3.0, HOT, 1.0));
        b.add(now, draw::circle("bead", 12.0, 0.0, 3.2, draw::solid(eclipse::WHITE)));
        let per = size.1 / (range.1 - range.0);
        let level = both_ways(&own("source"));
        let level = if from_zero { format!("max({level},0.5)") } else { level };
        push(b, now, Motion::new(Target::Y).input(level).range(zero + per, zero - per));
    }
    let mode = own(mb::id::MOD_MODE);
    let starts = LOOK.menu(b, menus.above, "started by", 140.0, options(&mode, &HEARD), Some(menus.each));
    choice(b, part, "Started by", mb::id::MOD_MODE, (162.0, 124.0), (starts, &HEARD));
    choice(b, part, "Restarts on", "mod_trigger", (296.0, 108.0), menus.restarts);
    choice(b, part, "Response", "mod_curve", (414.0, 112.0), menus.responses);
    switch(b, part, "Sustain at zero", "mod_neutral", 538.0);
    let all = vec![
        ("mod_delay", "Delay", whole()),
        (mb::id::MOD_ATTACK, "Attack", whole()),
        ("mod_hold", "Hold", whole()),
        ("mod_decay", "Decay", whole()),
        ("mod_sustain", "Sustain", whole()),
        (mb::id::MOD_RELEASE, "Release", whole()),
        ("mod_attack_shape", "Attack bend", whole()),
        ("mod_decay_shape", "Decay bend", whole()),
        ("mod_release_shape", "Release bend", whole()),
        ("mod_threshold", "Threshold", number(0, true)),
    ];
    knobs(b, part, all);
}

/// What it was over the last seconds. Now is a little inside the right
/// edge, so its light ends in the picture.
fn history(b: &mut Builder<'_>, box_: NodeId) {
    let size = (PICTURE.2 - 16.0, TALL - 24.0);
    let holder = b.add(box_, draw::frame("value", 0.0, 14.0, size.0, size.1));
    let kind = ControlKind::Plot {
        style: PlotStyle::Area { baseline: 0.0 },
        x: Axis::Time { len: REMEMBERED },
        y: PlotRange::linear(0.0, 1.0),
    };
    seen(b, holder, size, Control::new(kind).bound(Binding::stream(own("source"))));
}

/// The quietest a source is started by, dB.
const QUIET: f64 = -72.0;

fn follower(b: &mut Builder<'_>, part: NodeId, menus: &Menus) {
    let box_ = picture(b, part, TALL);
    let size = (PICTURE.2 - 16.0, TALL - 24.0);
    let holder = b.add(box_, draw::frame("heard", 0.0, 14.0, size.0, size.1));
    let area = eclipse::trace(b, holder, size, Some(draw::solid("#d4d4d433")), None);
    let kind = ControlKind::Plot {
        style: PlotStyle::Area { baseline: -1000.0 },
        x: Axis::Time { len: REMEMBERED },
        y: PlotRange::linear(QUIET, 0.0),
    };
    let heard = Control::new(kind).bound(Binding::stream(own("source_input")));
    b.controls.insert(holder, slotted(heard, SlotRole::Area, [area]));
    history(b, box_);
    // What is under the line is not followed.
    let field = b.add(box_, draw::frame("threshold", 0.0, 14.0, size.0, size.1));
    let grip = b.add(field, draw::frame("Threshold", 0.0, (size.1 - 18.0) / 2.0, size.0, 18.0));
    let line = |b: &mut Builder<'_>, parent: NodeId, alpha: f64| {
        let path = format!("M 10 9 L {:.1} 9", size.0 - 10.0);
        let paint = || draw::solid(&at("#e2e2e2", alpha));
        let mut line = eclipse::outline(draw::path("line", 0.0, 0.0, size.0, 18.0, path, paint()), paint(), 1.0);
        line.stroke.dash_pattern = vec![3.0, 4.0];
        b.add(parent, line);
    };
    line(b, grip, 0.4);
    let over = b.add(grip, draw::frame("under the pointer", 0.0, 0.0, size.0, 18.0));
    line(b, over, 0.8);
    let control = Control::new(ControlKind::Handle {
        x: None,
        y: Some(Binding::param(own("mod_threshold"))),
        wheel: None,
        x_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
        y_map: HandleAxis::new(Axis::Linear { min: QUIET, max: 0.0 }),
    });
    b.controls.insert(grip, control.slot(SlotRole::Hovered, over.0));

    let mode = own(mb::id::MOD_MODE);
    let mut says = HEARD;
    says[0] = HEARD[7];
    let list = LOOK.menu(
        b,
        menus.above,
        "follows",
        140.0,
        options(&mode, &says).split_off(1),
        Some(menus.each),
    );
    choice(b, part, "Follows", mb::id::MOD_MODE, (162.0, 124.0), (list, &says));
    choice(b, part, "Response", "mod_curve", (296.0, 112.0), menus.responses);
    switch(b, part, "Only the hits", "mod_transients", 420.0);
    let all = vec![
        (mb::id::MOD_ATTACK, "Attack", whole()),
        (mb::id::MOD_RELEASE, "Release", whole()),
        ("mod_threshold", "Threshold", number(0, true)),
    ];
    knobs(b, part, all);
}

fn midi(b: &mut Builder<'_>, part: NodeId, menus: &Menus) {
    const FROM: [&str; 9] = [
        "Velocity",
        "Pitch",
        "Mod wheel",
        "Pressure",
        "Pitch bend",
        "Controller",
        "Controller",
        "Controller",
        "Controller",
    ];
    /// The first that is a controller.
    const CONTROLLER: usize = 5;
    let box_ = picture(b, part, TALL);
    history(b, box_);
    let mode = own(mb::id::MOD_MODE);
    let list = LOOK.menu(
        b,
        menus.above,
        "from",
        140.0,
        options(&mode, &FROM[..=CONTROLLER]),
        Some(menus.each),
    );
    choice(b, part, "From", mb::id::MOD_MODE, (162.0, 124.0), (list, &FROM));
    choice(b, part, "Response", "mod_curve", (296.0, 112.0), menus.responses);
    let all = vec![
        (mb::id::MOD_ATTACK, "Attack", whole()),
        (mb::id::MOD_RELEASE, "Release", whole()),
        ("mod_cc", "Controller", whole()),
    ];
    let knobs = knobs(b, part, all);
    if let Some(controller) = knobs.last().and_then(|id| b.controls.get_mut(id)) {
        controller.show_if = Some(Condition {
            at_least: CONTROLLER as f64 - 0.5,
            ..Condition::on(mode)
        });
    }
}

// ── the routes ──────────────────────────────────────────────────────────

/// A row that opens another menu.
fn leading(label: &str) -> Row {
    Row {
        label: label.into(),
        said: None,
        there: None,
        icon: None,
        commands: Vec::new(),
        checked: None,
    }
}

/// Row `row` of `menu` opens `sub` beside it.
fn leads(b: &mut Builder<'_>, menu: NodeId, row: usize, sub: NodeId) {
    let Some(ControlKind::Menu { items, .. }) = b.controls.get_mut(&menu).map(|c| &mut c.kind) else {
        return;
    };
    let item: &mut MenuItem = &mut items[row];
    item.submenu = Some(sub.0);
    let line = NodeId(item.row);
    if let Some(size) = b.scene.node(line).map(|n| n.size) {
        menus::icon(b, line, Icon::Right, (size.width - 18.0, size.height / 2.0), eclipse::DIM);
    }
}

/// Everything a route can go to: each band's and each source's behind its
/// name.
fn targets(b: &mut Builder<'_>, above: Above, item: NodeId) -> NodeId {
    let address = own(mb::id::MOD_TARGET);
    let row = |label: &str, target: ModTarget| Row::option(label, &address, target.to_index() as f64);
    let mut rows = vec![Row::option("Nothing", &address, 0.0)];
    let mut behind: Vec<(String, Vec<Row>)> = Vec::new();
    for band in 0..BANDS {
        let sound = BandModParam::ALL
            .iter()
            .map(|param| row(param.label(), ModTarget::Band { band, param: *param }));
        let colour = mb::COLOR_LABELS.iter().enumerate();
        let colour = colour.map(|(control, label)| row(label, ModTarget::Color { band, control }));
        behind.push((format!("Band {}", band + 1), sound.chain(colour).collect()));
    }
    let splits = (0..mb::MAX_CROSSOVERS).map(|i| row(&format!("Split {}", i + 1), ModTarget::CrossoverFreq(i)));
    behind.push(("Splits".into(), splits.collect()));
    let all = [
        ("Mix", ModTarget::GlobalMix),
        ("Input", ModTarget::GlobalInput),
        ("Output", ModTarget::GlobalOutput),
        ("Input balance", ModTarget::InputPan),
        ("Output balance", ModTarget::OutputPan),
    ];
    behind.push(("All bands".into(), all.map(|(label, target)| row(label, target)).into()));
    let mut sources = Vec::new();
    for source in 0..mb::MAX_MOD_SOURCES {
        let first = [
            ("Rate", ModTarget::SourceRate(source)),
            ("Attack, phase", ModTarget::SourceAttack(source)),
            ("Release, glide", ModTarget::SourceRelease(source)),
        ];
        let more = ModTarget::SOURCE_CONTROLS.iter().enumerate();
        let more = more.map(|(control, label)| row(label, ModTarget::SourceControl { source, control }));
        sources.push((
            format!("Source {}", source + 1),
            first.map(|(label, t)| row(label, t)).into_iter().chain(more).collect(),
        ));
    }
    let pads = (0..mb::PADS * 2).map(|i| row(&ModTarget::PadAxis(i).label(), ModTarget::PadAxis(i)));
    let mut depths = Vec::new();
    for page in 0..PAGES {
        let routes = page * SHOWN..(page + 1) * SHOWN;
        let name = format!("Routes {}–{}", routes.start + 1, routes.end);
        let rows = routes.map(|i| row(&format!("Route {}", i + 1), ModTarget::RouteDepth(i))).collect();
        depths.push((name, rows));
    }
    let of = Some(item);
    let first = rows.len();
    rows.extend(behind.iter().map(|(name, _)| leading(name)));
    rows.extend(["A source", "A pad", "A route's amount"].map(leading));
    let menu = LOOK.menu(b, above, "targets", 168.0, rows, of);
    let mut subs: Vec<NodeId> = Vec::new();
    for (name, rows) in behind {
        subs.push(LOOK.menu(b, above, &name, 150.0, rows, of));
    }
    let two = |b: &mut Builder<'_>, name: &str, groups: Vec<(String, Vec<Row>)>| {
        let menu = LOOK.menu(b, above, name, 150.0, groups.iter().map(|(name, _)| leading(name)).collect(), of);
        for (i, (name, rows)) in groups.into_iter().enumerate() {
            let sub = LOOK.menu(b, above, &name, 150.0, rows, of);
            leads(b, menu, i, sub);
        }
        menu
    };
    subs.push(two(b, "a source", sources));
    subs.push(LOOK.menu(b, above, "a pad", 130.0, pads.collect(), of));
    subs.push(two(b, "a route's amount", depths));
    for (i, sub) in subs.into_iter().enumerate() {
        leads(b, menu, first + i, sub);
    }
    menu
}

/// Where a route can come from.
fn origins(b: &mut Builder<'_>, above: Above, item: NodeId) -> NodeId {
    let address = own(mb::id::MOD_SRC);
    let row = |label: String, i: usize| Row::option(&label, &address, i as f64);
    let mut rows: Vec<Row> = (0..mb::MAX_MOD_SOURCES).map(|i| row(format!("Source {}", i + 1), i)).collect();
    let first = rows.len();
    rows.push(leading("A pad"));
    let menu = LOOK.menu(b, above, "from where", 140.0, rows, Some(item));
    let pads = (0..mb::PADS * 2).map(|i| row(ModTarget::PadAxis(i).label(), mb::MAX_MOD_SOURCES + i));
    let sub = LOOK.menu(b, above, "from a pad", 130.0, pads.collect(), Some(item));
    leads(b, menu, first, sub);
    menu
}

fn routes(b: &mut Builder<'_>, page: NodeId, above: Above) {
    for (name, x) in [("From", 56.0), ("To", 250.0), ("How much", 520.0)] {
        caption(b, page, name, (x, 64.0));
    }
    let mut lists = None;
    for part in 0..PAGES {
        let here = within(b, page, "routes", Condition::any_of(ROUTES, &[part as f64]));
        for row in 0..SHOWN {
            // Each a repeat of one: the menus are about the one they are opened on.
            let each = b.add(here, draw::frame("route {n}", 24.0, 76.0 + 41.0 * row as f64, TRAY - 48.0, 36.0));
            let one = ControlKind::Repeat {
                first: (part * SHOWN + row + 1) as u32,
                count: 1,
                used: None,
            };
            b.controls.insert(each, Control::new(one));
            let lists = *lists.get_or_insert_with(|| [origins(b, above, each), targets(b, above, each)]);
            route(b, each, lists);
        }
    }
}

/// Where the line of a route's amount starts in its row, and how long it is.
const AMOUNT: (f64, f64) = (496.0, 200.0);

fn route(b: &mut Builder<'_>, each: NodeId, [origins, targets]: [NodeId; 2]) {
    let (w, h) = (TRAY - 48.0, 36.0);
    let target = own(mb::id::MOD_TARGET);
    let there = Condition::on(target.as_str());
    let ground = |alpha: f64| eclipse::round(draw::rect("ground", 0.0, 0.0, w, h, hair(alpha)), 12.0);
    b.add(each, ground(0.02));

    let add = b.add(each, draw::frame("Add a route", 0.0, 0.0, w, h));
    let over = b.add(add, ground(0.06));
    eclipse::text(
        b,
        add,
        "label",
        "Add a route",
        (32.0, h / 2.0),
        160.0,
        set(12.5, 450.0, eclipse::DIM, TextAlign::Left),
    );
    let mut opens = Control::new(ControlKind::Button { mode: ButtonMode::Trigger })
        .interacting(Interact {
            opens: Some(targets.0),
            ..Interact::default()
        })
        .slot(SlotRole::Hovered, over.0);
    opens.show_if = Some(there.clone().negated());
    b.controls.insert(add, opens);

    let whole = b.add(each, draw::frame("route", 0.0, 0.0, w, h));
    only(b, whole, there);
    b.add(whole, ground(0.04));
    let bypass = own("mod_bypass");
    let row = b.add(whole, draw::frame("from here to there", 0.0, 0.0, w, h));
    push(
        b,
        row,
        Motion::new(Target::Opacity).input(format!("norm({bypass})")).range(1.0, 0.45),
    );
    LOOK.choice(
        b,
        row,
        "From",
        &own(mb::id::MOD_SRC),
        (28.0, 4.0, 150.0, 28.0),
        Face::Soft,
        &[],
        (origins, &[]),
    );
    LOOK.choice(b, row, "To", &target, (222.0, 4.0, 230.0, 28.0), Face::Soft, &[], (targets, &[]));
    amount(b, row, h / 2.0);

    let flag = |b: &mut Builder<'_>, name: &str, base: &str, (x, w): (f64, f64), [off, on]: [(&str, bool); 2]| {
        let root = b.add(whole, draw::frame(name, x, 4.0, w, 28.0));
        let faces = [off, on].map(|(says, lit)| {
            let face = b.add(root, draw::frame(says, 0.0, 0.0, w, 28.0));
            if lit {
                b.add(
                    face,
                    eclipse::round(draw::rect("ground", 0.0, 0.0, w, 28.0, draw::solid(&at(LOOK.light, 0.17))), 14.0),
                );
            }
            let t = set(12.0, 500.0, if lit { LOOK.pale } else { eclipse::DIM }, TextAlign::Center);
            eclipse::text(b, face, "label", says, (w / 2.0, 14.0), w, t);
            face
        });
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Toggle })
            .bound(Binding::param(own(base)))
            .slot(SlotRole::Off, faces[0].0)
            .slot(SlotRole::On, faces[1].0);
        b.controls.insert(root, control);
    };
    flag(b, "On", "mod_bypass", (782.0, 48.0), [("On", true), ("Off", false)]);
    flag(b, "Invert", "mod_invert", (838.0, 64.0), [("Invert", false), ("Inverted", true)]);

    let quiet = set(12.0, 450.0, eclipse::FAINT, TextAlign::Center);
    eclipse::text(b, each, "number", "{n}", (16.0, h / 2.0), 24.0, quiet);
}

/// How far a route goes, up or down from the middle, and how far it is now.
fn amount(b: &mut Builder<'_>, row: NodeId, y: f64) {
    let (x, long) = AMOUNT;
    let (side, half) = (20.0, long / 2.0);
    let root = b.add(row, draw::frame("How much", x - side / 2.0, y - 14.0, long + side, 28.0));
    let line = |x: f64, w: f64, paint: Paint| eclipse::round(draw::rect("line", x, 12.0, w, 4.0, paint), 2.0);
    b.add(root, line(side / 2.0, long, hair(0.14)));
    let far = b.add(root, draw::rect("far", side / 2.0 + half, 12.0, half, 4.0, draw::solid(LOOK.light)));
    let depth = format!("norm({})", own(mb::id::MOD_DEPTH));
    push(b, far, Motion::new(Target::StretchX).input(depth).range(-1.0, 1.0).pivot(0.0, 0.5));
    let thumb = b.add(root, draw::frame("thumb", 0.0, 0.0, side, 28.0));
    b.add(thumb, draw::circle("ring", side / 2.0, 14.0, 7.4, draw::solid(LOOK.pale)));
    b.add(thumb, draw::circle("hole", side / 2.0, 14.0, 5.7, draw::solid(LOOK.ground.hole)));
    let now = b.add(root, draw::circle("now", side / 2.0 + half, 14.0, 2.4, draw::solid(eclipse::WHITE)));
    push(b, now, Motion::new(Target::X).input(both_ways(&own("slot"))).range(-half, half));
    let there = format!("step(0.004,abs(or(feed({},0),0)))", own("slot"));
    push(b, now, Motion::new(Target::Opacity).input(there));
    let figures = eclipse::Type {
        track: eclipse::FIGURES,
        ..set(12.5, 550.0, eclipse::TEXT, TextAlign::Right)
    };
    let value = eclipse::text(b, root, "value", "", (long + side + 60.0, 14.0), 60.0, figures);
    let kind = ControlKind::Fader {
        orientation: Orientation::Horizontal,
    };
    let control = Control::new(kind)
        .bound(Binding::param(own(mb::id::MOD_DEPTH)))
        .formatted(ValueFormat {
            unit: None,
            ..number(0, true)
        })
        .slot(SlotRole::Thumb, thumb.0)
        .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
}

// ── the pads ────────────────────────────────────────────────────────────

fn pads(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    let (w, h) = ((TRAY - 48.0 - 32.0) / 3.0, 202.0);
    for pad in 0..mb::PADS {
        let place = (24.0 + (pad % 3) as f64 * (w + 16.0), 62.0 + (pad / 3) as f64 * (h + 14.0));
        let [x, y, both] = ["pad_X", "pad_Y", "pad_bipolar"].map(|base| indexed_id(base, pad));
        let mut root = eclipse::round(draw::frame(&format!("Pad {}", pad + 1), place.0, place.1, w, h), 16.0);
        root.fills = vec![draw::solid(&at("#070707", 0.6))];
        root.clips_content = true;
        let root = b.add(page, root);
        b.add(root, draw::rect("middle", w / 2.0 - 0.5, 0.0, 1.0, h, hair(0.09)));
        b.add(root, draw::rect("middle", 0.0, h / 2.0 - 0.5, w, 1.0, hair(0.09)));

        let [across, up] = [&x, &y].map(|id| format!("norm({})", sheet.address(id)));
        let moves = |b: &mut Builder<'_>, node: NodeId, sideways: bool, upwards: bool| {
            if sideways {
                push(b, node, Motion::new(Target::X).input(across.as_str()).range(0.0, w));
            }
            if upwards {
                push(b, node, Motion::new(Target::Y).input(up.as_str()).range(h, 0.0));
            }
        };
        // The further from the middle, the hotter.
        let far = w / 2.0;
        let light = draw::radial_at(
            0.5,
            0.5,
            0.5,
            &[(0.0, &at(HOT, 0.62)), (0.45, &at(WARM, 0.26)), (1.0, &at(WARM, 0.0))],
        );
        let glow = b.add(root, draw::circle("light", 0.0, 0.0, far, light));
        let away = format!("0.4+1.5*sqrt(pow({across}-0.5,2)+pow({up}-0.5,2))");
        push(b, glow, Motion::new(Target::Opacity).input(format!("min({away},1)")));
        moves(b, glow, true, true);
        let thin = || draw::solid(&at(WHITE_HOT, 0.24));
        let line = b.add(root, draw::rect("across", -0.5, 0.0, 1.0, h, thin()));
        moves(b, line, true, false);
        let line = b.add(root, draw::rect("up", 0.0, -0.5, w, 1.0, thin()));
        moves(b, line, false, true);
        let ring = b.add(root, draw::frame("handle", -20.0, -20.0, 40.0, 40.0));
        b.add(ring, eclipse::soft_dot("halo", (20.0, 20.0), 11.0, 2.6, LOOK.light, 0.7));
        b.add(ring, draw::circle("ring", 20.0, 20.0, 8.4, draw::solid(LOOK.light)));
        b.add(ring, draw::circle("disc", 20.0, 20.0, 6.6, draw::solid(LOOK.ground.hole)));
        let limb = draw::sector(20.0, 20.0, 6.6, 8.4, -45.0, 36.0);
        b.add(ring, draw::path("limb", 0.0, 0.0, 40.0, 40.0, limb, draw::solid(eclipse::WHITE)));
        moves(b, ring, true, true);
        let mut control = Control::new(ControlKind::XyPad).bound(Binding::param(sheet.address(&x)));
        control.y_binding = Some(Binding::param(sheet.address(&y)));
        b.controls.insert(root, control);

        let name = set(12.5, 550.0, eclipse::TEXT, TextAlign::Left);
        eclipse::text(b, root, "name", &format!("Pad {}", pad + 1), (14.0, 18.0), 80.0, name);
        let both = sheet.address(&both);
        LOOK.word(b, root, "Both ways", &both, (8.0, h - 34.0, 78.0, 26.0));
        for (id, axis, right) in [(&x, "X", w - 64.0), (&y, "Y", w - 14.0)] {
            let quiet = || set(12.0, 450.0, eclipse::DIM, TextAlign::Right);
            // From the middle, while it goes both ways.
            let view = sheet.view(&format!("{id}_both"), id, "@linear{slope 0.005, at 0.5}", (-100.0, 100.0));
            for (address, when, sign) in [
                (sheet.address(id), Condition::on(both.as_str()).negated(), false),
                (view, Condition::on(both.as_str()), true),
            ] {
                let holder = b.add(root, draw::frame(axis, right - 46.0, 8.0, 46.0, 20.0));
                only(b, holder, when);
                eclipse::text(b, holder, "axis", axis, (16.0, 10.0), 12.0, quiet());
                let said = b.add(holder, draw::frame("said", 0.0, 0.0, 46.0, 20.0));
                let value = eclipse::text(b, said, "value", "", (46.0, 10.0), 36.0, quiet());
                let says = Control::new(ControlKind::Readout)
                    .bound(Binding::param(address))
                    .formatted(ValueFormat {
                        unit: Some(String::new()),
                        ..number(0, sign)
                    })
                    .slot(SlotRole::Value, value.0);
                b.controls.insert(said, says);
            }
        }
    }
}
