//! The sound over the frequencies: what went in, grey, and in red what the
//! curve put on top of it. Over it is the emphasis of one circuit, or the
//! bands: each one's ground as warm as it runs, the picked one clear and
//! its neighbours in the shade.

use frame::surface::proto::{Axis, Chord, DragMode, DragRule, HandleAxis, Share, WheelRule};

use super::*;

const LOW: f64 = 20.0;
const HIGH: f64 = 20_000.0;
/// What is shown of the sound, dB.
const LOUDEST: f64 = -4.0;
const QUIETEST: f64 = -90.0;
/// How far the sound's loudest is under the header: with the bands' names
/// over it there is less room.
const UNDER: [f64; 2] = [18.0, 66.0];
/// What the emphasis' scale spans, and how far a point can go.
const MOST: f64 = 12.0;

fn across() -> Axis {
    Axis::Log { f_min: LOW, f_max: HIGH }
}

/// The window of the graph: its size, and where the sound's loudest is.
#[derive(Clone, Copy)]
struct Field {
    w: f64,
    h: f64,
    under: f64,
}

impl Field {
    fn new(g: Room, from: f64, under: f64) -> Self {
        Self {
            w: g.right - from,
            h: g.bottom - g.head,
            under,
        }
    }

    fn per(&self) -> f64 {
        (self.h - self.under - 22.0) / (LOUDEST - QUIETEST)
    }

    /// Where a level is, dB.
    fn down(&self, db: f64) -> f64 {
        self.under + (LOUDEST - db) * self.per()
    }
}

fn window(b: &mut Builder<'_>, g: Room, parent: NodeId, from: f64, f: Field) -> NodeId {
    let mut window = draw::frame("frequencies", from, g.head, f.w, f.h);
    window.clips_content = true;
    b.add(parent, window)
}

/// The frequencies' lines.
fn grid(b: &mut Builder<'_>, f: Field, window: NodeId) {
    for decade in [10.0, 100.0, 1000.0, 10_000.0] {
        for step in 1..10 {
            let hz = decade * f64::from(step);
            if (30.0..HIGH).contains(&hz) {
                let strong = step == 1;
                let x = across().to_unit(hz) * f.w;
                b.add(
                    window,
                    draw::rect("line", x - 0.5, 0.0, 1.0, f.h, hair(if strong { 0.085 } else { 0.034 })),
                );
            }
        }
    }
}

/// The sound, before and after.
fn sound(b: &mut Builder<'_>, f: Field, window: NodeId, heat: &Heat) {
    let size = (f.w, f.down(QUIETEST) - f.down(0.0));
    let frame = |b: &mut Builder<'_>, name: &str| b.add(window, draw::frame(name, 0.0, f.down(0.0), size.0, size.1));
    let heard = |series: &str| {
        let inputs = vec![
            CurveInput::feed("in", format!("{NS}/heard")),
            CurveInput::feed("out", format!("{NS}/spectrum")),
        ];
        let style = PlotStyle::Area { baseline: -1000.0 };
        pictured("sat.heard", inputs, series, style, (across(), PlotRange::linear(QUIETEST, 0.0)))
    };
    let holder = frame(b, "going in");
    let grey = [(0.0, "#d4d4d46b"), (0.5, "#b1b1b133"), (1.0, "#8888880d")];
    let body = eclipse::trace(b, holder, size, Some(draw::linear(180.0, &grey)), None);
    b.controls.insert(holder, slotted(heard("in"), SlotRole::Area, [body]));

    let holder = frame(b, "put on top");
    // Its outline is the edge of what went in, too.
    let hot = [(0.0, &*at(WHITE_HOT, 0.95)), (0.35, &*at(HOTTEST, 0.95)), (1.0, &*at(HOT, 0.6))];
    let edge = (draw::solid(&at("#e7e7e7", 0.34)), 1.0);
    let body = eclipse::trace(b, holder, size, Some(draw::linear(180.0, &hot)), Some(edge));
    heat.lights(b, body, 0.4, 0.68);
    let control = slotted(heard("over"), SlotRole::Area, [body]);
    b.controls.insert(holder, between(control, "in"));

    // Its light is wide and soft: it follows the line's tops, not every
    // point of it.
    let holder = frame(b, "light");
    let faint = eclipse::lit_traces(b, holder, size, (2.5, 2.0, 0.6), 2.4, |alpha| draw::solid(&at(WARM, alpha)));
    let wide = eclipse::lit_traces(b, holder, size, (5.0, 4.0, 0.9), 2.9, |alpha| draw::solid(&at(HOT, alpha)));
    for trace in &wide {
        heat.lights(b, *trace, 1.1, -0.05);
    }
    b.controls
        .insert(holder, slotted(heard("tops"), SlotRole::Trace, faint.into_iter().chain(wide)));

    let holder = frame(b, "its line");
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(GLOWING), 1.3)));
    heat.colours(b, line, &[GLOWING, PALEST], 1.0);
    b.controls.insert(holder, slotted(heard("over"), SlotRole::Trace, [line]));
}

/// Where the graph ends it melts into the dark.
fn melt(b: &mut Builder<'_>, f: Field, window: NodeId) {
    let night = draw::linear(90.0, &[(0.0, &at("#080808", 0.0)), (1.0, &at("#080808", 0.96))]);
    b.add(window, draw::rect("melt", f.w - 60.0, 6.0, 60.0, f.h - 6.0, night));
}

// ── one circuit ─────────────────────────────────────────────────────────

/// Where the emphasis' 0 dB is under the header, and how much one dB is.
fn emphasised(g: Room) -> (f64, f64) {
    let zero = (g.clear() - g.head) * 0.42;
    (zero, (zero - 26.0) / MOST)
}

pub(super) fn behind_circuit(b: &mut Builder<'_>, g: Room, parent: NodeId, from: f64) {
    let f = Field::new(g, from, UNDER[0]);
    let window = window(b, g, parent, from, f);
    grid(b, f, window);
}

pub(super) fn circuit_playing(b: &mut Builder<'_>, g: Room, parent: NodeId, from: f64, heat: &Heat) {
    let f = Field::new(g, from, UNDER[0]);
    let window = window(b, g, parent, from, f);
    sound(b, f, window, heat);
}

pub(super) fn over_circuit(b: &mut Builder<'_>, g: Room, sheet: &Sheet, parent: NodeId, from: f64) {
    let f = Field::new(g, from, UNDER[0]);
    let window = window(b, g, parent, from, f);

    melt(b, f, window);
    // Past the scale on both sides: two points together go further than one.
    const REACH: f64 = 2.0 * MOST;
    let (zero, per) = emphasised(g);
    b.add(
        window,
        draw::rect("zero", 0.0, zero - 0.5, f.w, 1.0, draw::solid(&at("#e6e6e6", 0.16))),
    );
    let size = (f.w, 2.0 * REACH * per);
    let inputs = || {
        let mut inputs = Vec::new();
        for point in 0..saturation::EMPHASIS_BANDS {
            for (name, base) in [
                ("shape", id::EMPHASIS_SHAPE),
                ("freq", id::EMPHASIS_FREQ),
                ("gain", id::EMPHASIS_GAIN),
                ("q", id::EMPHASIS_Q),
            ] {
                let address = sheet.address(&saturation::band_id(base, point));
                inputs.push(CurveInput::param(format!("b{}_{name}", point + 1), address));
            }
        }
        inputs
    };
    let of = |series: &str| {
        let style = PlotStyle::Area { baseline: 0.0 };
        pictured(
            "sat.emphasis",
            inputs(),
            series,
            style,
            (across(), PlotRange::linear(-REACH, REACH)),
        )
    };
    // What is lifted before the circuit is driven harder: that is lit.
    let mut upper = draw::frame("driven harder", 0.0, 0.0, f.w, zero);
    upper.clips_content = true;
    let upper = b.add(window, upper);
    let top = zero - REACH * per;
    let holder = b.add(upper, draw::frame("lifted", 0.0, top, size.0, size.1));
    let fall = draw::linear(180.0, &[(0.5 - 8.0 / (2.0 * REACH), &at(HOT, 0.38)), (0.5, &at(WARM, 0.06))]);
    let body = eclipse::trace(b, holder, size, Some(fall), None);
    b.controls.insert(holder, slotted(of("sum"), SlotRole::Area, [body]));
    let holder = b.add(window, draw::frame("emphasis", 0.0, top, size.0, size.1));
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#eaeaea", 0.82)), 1.8)));
    b.controls.insert(holder, slotted(of("sum"), SlotRole::Trace, [line]));
    // A point is at its own gain: a line joins it to what all make together.
    for point in 0..saturation::EMPHASIS_BANDS {
        let holder = b.add(window, draw::frame("joined", 0.0, top, size.0, size.1));
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(WHITE_HOT, 0.75)), 1.0)));
        b.controls
            .insert(holder, slotted(of(&format!("join_{}", point + 1)), SlotRole::Trace, [line]));
    }
    let points = b.add(window, draw::frame("points", 0.0, top, size.0, size.1));
    for point in 0..saturation::EMPHASIS_BANDS {
        handle(b, g, sheet, points, size, point, REACH);
    }
}

/// A point of the emphasis: across is its frequency, up its gain, the wheel
/// its Q. A shelf stands where half of its gain is.
fn handle(b: &mut Builder<'_>, g: Room, sheet: &Sheet, points: NodeId, size: (f64, f64), point: usize, reach: f64) {
    let own = |base: &str| sheet.address(&saturation::band_id(base, point));
    let side = g.on.pick(40.0, 56.0);
    let place = ((size.0 - side) / 2.0, (size.1 - side) / 2.0);
    let grip = b.add(
        points,
        draw::frame(&format!("Emphasis {}", point + 1), place.0, place.1, side, side),
    );
    let here = Condition::any_of(POINT, &[point as f64]);
    // One that does nothing yet is faint: less than half a dB.
    let idle = Condition::any_of(own(id::EMPHASIS_GAIN), &[0.0]);
    for (faint, when) in [(true, idle.clone()), (false, idle.negated())] {
        let holder = b.add(grip, draw::frame("drawn", 0.0, 0.0, side, side));
        only(b, holder, when);
        let drawn = LOOK.handle(b, holder, g.on, side, &(point + 1).to_string(), LOOK.light);
        only(b, drawn.picked, here.clone());
        only(b, drawn.rest, here.clone().negated());
        if faint {
            fade(b, drawn.rest, 0.45);
        }
    }
    let mut up = HandleAxis::new(Axis::Linear { min: -reach, max: reach });
    up.scale = vec![Share {
        when: Some(Condition::any_of(own(id::EMPHASIS_SHAPE), &[1.0, 2.0])),
        by: 0.5,
    }];
    let control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(own(id::EMPHASIS_FREQ))),
        y: Some(Binding::param(own(id::EMPHASIS_GAIN))),
        wheel: Some(Binding::param(own(id::EMPHASIS_Q))),
        x_map: HandleAxis::new(across()),
        y_map: up,
    })
    .interacting(Interact {
        press: vec![to(POINT, point as f64)],
        ..Interact::default()
    });
    b.controls.insert(grip, control);
}

// ── the bands ───────────────────────────────────────────────────────────

/// What `comp.bands` reads: how many there are, where they meet, and a line
/// across each at 1.
fn parted(sheet: &Sheet) -> Vec<CurveInput> {
    let splits = (0..mb::MAX_CROSSOVERS)
        .map(|i| CurveInput::param(format!("split_{}", i + 1), sheet.address(&indexed_id(mb::id::MB_XOVER_FREQ, i))));
    let lines = (1..=BANDS).map(|n| CurveInput::constant(format!("threshold_{n}"), 1.0));
    let count = CurveInput::param("bands", sheet.address(mb::id::MB_BAND_COUNT));
    [count].into_iter().chain(splits).chain(lines).collect()
}

/// Band `n`'s whole ground in `parent`, painted `paints` one over the other.
fn ground(
    b: &mut Builder<'_>,
    sheet: &Sheet,
    parent: NodeId,
    name: &str,
    (y, w, h): (f64, f64, f64),
    n: usize,
    paints: Vec<Paint>,
) -> (NodeId, Vec<NodeId>) {
    let holder = b.add(parent, draw::frame(name, 0.0, y, w, h));
    let areas: Vec<NodeId> = (paints.into_iter())
        .map(|paint| eclipse::trace(b, holder, (w, h), Some(paint), None))
        .collect();
    let style = PlotStyle::Area { baseline: 0.0 };
    let space = (across(), PlotRange::linear(0.0, 1.0));
    let control = pictured("comp.bands", parted(sheet), &format!("threshold_{}", n + 1), style, space);
    b.controls.insert(holder, slotted(control, SlotRole::Area, areas.iter().copied()));
    (holder, areas)
}

/// A band's ground in `colour`: strong round the controls, faint at the top.
fn warmth(g: Room, f: Field, colour: &str, [low, middle, top]: [f64; 3]) -> Paint {
    let end = (g.disc.1 + 30.0 - g.head) / f.h;
    let stops = [(0.0, at(colour, top)), (0.45 * end, at(colour, middle)), (end, at(colour, low))];
    draw::linear(180.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())))
}

pub(super) fn behind_bands(b: &mut Builder<'_>, g: Room, sheet: &Sheet, parent: NodeId, from: f64) {
    let f = Field::new(g, from, UNDER[1]);
    let window = window(b, g, parent, from, f);
    grid(b, f, window);
    let own = |n: usize| Condition::any_of(BAND, &[n as f64]);
    for n in 0..BANDS {
        let ember = warmth(g, f, EMBER, [0.12, 0.05, 0.02]);
        ground(b, sheet, window, "ground", (0.0, f.w, f.h), n, vec![ember]);
        let clear = draw::linear(
            180.0,
            &[
                (0.0, &at("#ffd9d2", 0.12)),
                (0.5, &at("#ffd9d2", 0.05)),
                (1.0, &at("#ffd9d2", 0.03)),
            ],
        );
        let (picked, _) = ground(b, sheet, window, "picked", (0.0, f.w, f.h), n, vec![clear]);
        b.controls.get_mut(&picked).expect("a curve").show_if = Some(own(n));
    }
}

pub(super) fn bands_playing(b: &mut Builder<'_>, g: Room, sheet: &Sheet, parent: NodeId, from: f64, heats: &[Heat], all: &Heat) {
    let f = Field::new(g, from, UNDER[1]);
    let window = window(b, g, parent, from, f);
    // Each one's ground is as warm as it runs.
    for (n, heat) in heats.iter().enumerate() {
        let hot = warmth(g, f, HOTTEST, [0.52, 0.23, 0.04]);
        let (_, areas) = ground(b, sheet, window, "ground", (0.0, f.w, f.h), n, vec![hot]);
        heat.lights(b, areas[0], 1.0, 0.0);
    }
    sound(b, f, window, all);
}

pub(super) fn over_bands(b: &mut Builder<'_>, g: Room, sheet: &Sheet, parent: NodeId, from: f64) {
    let f = Field::new(g, from, UNDER[1]);
    let window = window(b, g, parent, from, f);
    let own = |n: usize| Condition::any_of(BAND, &[n as f64]);
    // The picked one stands clear: its neighbours, sound and all, are in the
    // shade, and light falls into it from above.
    let edge = 6.0;
    for n in 0..BANDS {
        // It ends where the dark the controls stand in takes over.
        let dark = |y: f64, alpha: f64| ((y - g.head) / f.h, at("#080808", alpha));
        let stops = [(0.0, at("#080808", 0.34)), dark(g.deck() - 30.0, 0.34), dark(g.clear(), 0.0)];
        let shade = draw::linear(180.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())));
        let (shaded, _) = ground(b, sheet, window, "in the shade", (0.0, f.w, f.h), n, vec![shade]);
        b.controls.get_mut(&shaded).expect("a curve").show_if = Some(own(n).negated());
        let glow = draw::linear(
            180.0,
            &[(0.0, &at(HOTTEST, 0.34)), (0.3, &at(HOTTEST, 0.12)), (1.0, &at(HOTTEST, 0.0))],
        );
        let (light, _) = ground(b, sheet, window, "light", (edge, f.w, 52.0), n, vec![glow]);
        let line = draw::solid(PALEST);
        let (line, _) = ground(b, sheet, window, "edge", (edge, f.w, 1.6), n, vec![line]);
        for id in [light, line] {
            b.controls.get_mut(&id).expect("a curve").show_if = Some(own(n));
        }
    }

    melt(b, f, window);

    // What is pressed: a band's ground picks it, each from its left edge on,
    // under the next one's.
    let deep = g.clear() - g.head - 10.0;
    for n in 0..BANDS {
        let edge = if n == 0 {
            window
        } else {
            carried(b, sheet, window, (f.w, f.h), n - 1)
        };
        let press = b.add(edge, draw::frame(&format!("Band {}", n + 1), 0.0, 0.0, f.w, deep));
        let mut control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
            press: vec![to(BAND, n as f64)],
            ..Interact::default()
        });
        control.show_if = Some(at_least(sheet, n + 1));
        b.controls.insert(press, control);
    }
    for n in 0..BANDS {
        named(b, sheet, window, f, n);
    }
    for split in 0..mb::MAX_CROSSOVERS {
        crossover(b, g, sheet, window, f, split);
    }
}

/// A place in `parent` that stands where bands `split` and the next meet, of
/// a width `w`: nothing itself, it carries what is put in it.
fn carried(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, (w, h): (f64, f64), split: usize) -> NodeId {
    let across_it = b.add(parent, draw::frame("across", 0.0, 0.0, w, h));
    let edge = b.add(across_it, draw::frame("edge", 0.0, 0.0, 0.0, h));
    let control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(sheet.address(&indexed_id(mb::id::MB_XOVER_FREQ, split)))),
        y: None,
        wheel: None,
        x_map: HandleAxis::new(across()),
        y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
    });
    b.controls.insert(edge, control);
    edge
}

/// Over a band its style and its drive, in the middle of it: half the way
/// to one edge and half the way to the other. The last band ends at the
/// graph's right side.
fn named(b: &mut Builder<'_>, sheet: &Sheet, window: NodeId, f: Field, n: usize) {
    let half = (f.w / 2.0, 66.0);
    for last in [false, true] {
        if n + 1 == BANDS && !last {
            continue;
        }
        let there = b.add(window, draw::frame("band", 0.0, 0.0, f.w, half.1));
        only(
            b,
            there,
            if last {
                Condition::any_of(sheet.address(mb::id::MB_BAND_COUNT), &[n as f64])
            } else {
                at_least(sheet, n + 2)
            },
        );
        let left = if n == 0 { there } else { carried(b, sheet, there, half, n - 1) };
        let middle = if last {
            b.add(left, draw::frame("right side", half.0, 0.0, 0.0, half.1))
        } else {
            carried(b, sheet, left, half, n)
        };
        let styles = names(&contract(sheet, &indexed_id(mb::id::BAND_STYLE, 0)));
        // With many bands there is room for the picked one's whole name.
        let short: Vec<String> = styles.iter().map(|s| s.rsplit(' ').next().unwrap_or(s).to_string()).collect();
        let here = Condition::any_of(BAND, &[n as f64]);
        for picked in [true, false] {
            let holder = b.add(middle, draw::frame("name", 0.0, 0.0, 1.0, half.1));
            only(b, holder, if picked { here.clone() } else { here.clone().negated() });
            if picked {
                say(b, sheet, holder, &styles, n, true);
                continue;
            }
            for (few, styles) in [(true, &styles), (false, &short)] {
                let holder = b.add(holder, draw::frame("name", 0.0, 0.0, 1.0, half.1));
                let many = at_least(sheet, 4);
                only(b, holder, if few { many.negated() } else { many });
                say(b, sheet, holder, styles, n, false);
            }
        }
    }
}

fn say(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, styles: &[String], n: usize, picked: bool) {
    let own = |base: &str| sheet.address(&indexed_id(base, n));
    let readout = |b: &mut Builder<'_>, parent: NodeId, address: &str, y: f64, format: ValueFormat, t: eclipse::Type<'_>| {
        let holder = b.add(parent, draw::frame("said", -80.0, y - 10.0, 160.0, 20.0));
        let value = eclipse::text(b, holder, "value", "", (80.0, 10.0), 160.0, t);
        let control = Control::new(ControlKind::Readout)
            .bound(Binding::param(address))
            .formatted(format)
            .slot(SlotRole::Value, value.0);
        b.controls.insert(holder, control);
    };
    let styles: Vec<&str> = styles.iter().map(String::as_str).collect();
    let centred = |size, weight, colour| set(size, weight, colour, TextAlign::Center);
    let name = if picked {
        centred(14.0, 650.0, eclipse::WHITE)
    } else {
        centred(13.0, 500.0, eclipse::SCALE)
    };
    readout(b, parent, &own(mb::id::BAND_STYLE), 30.0, ValueFormat::labels(&styles), name);
    let under = centred(11.5, 500.0, if picked { eclipse::TEXT } else { eclipse::DIM });
    // Off, muted, alone, or how hard it is driven.
    let mut inside = parent;
    for (base, word) in [
        (mb::id::BAND_BYPASS, "Off"),
        (mb::id::BAND_MUTE, "Muted"),
        (mb::id::BAND_SOLO, "Solo"),
    ] {
        let is = Condition::on(own(base));
        let holder = b.add(inside, draw::frame("said", 0.0, 0.0, 1.0, 1.0));
        only(b, holder, is.clone());
        eclipse::text(
            b,
            holder,
            "word",
            word,
            (0.0, 47.0),
            80.0,
            eclipse::Type {
                colour: LOOK.pale,
                ..under
            },
        );
        inside = b.add(inside, draw::frame("else", 0.0, 0.0, 1.0, 1.0));
        only(b, inside, is.negated());
    }
    readout(b, inside, &own(mb::id::BAND_DRIVE), 47.0, ValueFormat::decimals(0), under);
}

/// Where two bands meet: a line, and its frequency on a tag. Dragged across.
fn crossover(b: &mut Builder<'_>, g: Room, sheet: &Sheet, window: NodeId, f: Field, split: usize) {
    let (w, side) = (66.0, g.on.pick(24.0, 34.0));
    let foot = g.clear() - g.head - 16.0;
    let address = sheet.address(&indexed_id(mb::id::MB_XOVER_FREQ, split));
    let grip = b.add(window, draw::frame(&format!("Split {}", split + 1), (f.w - w) / 2.0, 0.0, w, foot));
    // Under its tag it is lost in the dark the controls stand in.
    let end = (g.disc.1 - g.head) / f.h;
    let fall = |top: f64, middle: f64| {
        let stops = [
            (0.0, at("#e2e2e2", top)),
            (0.8 * end, at("#e2e2e2", middle)),
            (end, at("#e2e2e2", 0.0)),
        ];
        draw::linear(180.0, &stops.each_ref().map(|(u, c)| (*u, c.as_str())))
    };
    b.add(grip, draw::rect("line", w / 2.0 - 0.6, 4.0, 1.2, f.h - 4.0, fall(0.75, 0.28)));
    let top = foot - g.on.pick(30.0, 34.0) - side / 2.0;
    let tag = |b: &mut Builder<'_>, parent: NodeId, body: &str, rim: f64| {
        b.add(
            parent,
            eclipse::round(draw::rect("tag", 0.0, top, w, side, draw::solid(body)), side / 2.0),
        );
        let edge = eclipse::round(draw::frame("rim", 0.5, top + 0.5, w - 1.0, side - 1.0), side / 2.0 - 0.5);
        b.add(parent, eclipse::outline(edge, draw::solid(&at("#e6e6e6", rim)), 1.0));
    };
    tag(b, grip, "#161616", 0.26);
    let over = b.add(grip, draw::frame("under the pointer", 0.0, 0.0, w, foot));
    b.add(over, draw::rect("line", w / 2.0 - 0.6, 4.0, 1.2, f.h - 4.0, fall(1.0, 0.6)));
    tag(b, over, "#2d2d2d", 0.7);
    let holder = b.add(grip, draw::frame("frequency", 0.0, top, w, side));
    let value = eclipse::text(
        b,
        holder,
        "value",
        "",
        (w / 2.0, side / 2.0),
        w,
        set(g.on.pick(11.5, 13.0), 550.0, eclipse::TEXT, TextAlign::Center),
    );
    let format = ValueFormat {
        short: true,
        ..ValueFormat::default()
    };
    let says = Control::new(ControlKind::Readout)
        .bound(Binding::param(address.as_str()))
        .formatted(format)
        .slot(SlotRole::Value, value.0);
    b.controls.insert(holder, says);
    let mut control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(address.as_str())),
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
        wheel: vec![WheelRule {
            chord: Chord::NONE,
            target: ParamAddr::new(address.as_str()),
            step: 0.005,
            when: None,
        }],
        ..Interact::default()
    })
    .slot(SlotRole::Hovered, over.0);
    control.show_if = Some(at_least(sheet, split + 2));
    b.controls.insert(grip, control);
}

// ── the scales ──────────────────────────────────────────────────────────

/// The scales right of the graph, and the meters: what comes out, and beside
/// it what goes in while there are bands.
pub(super) fn scales_and_meters(b: &mut Builder<'_>, g: Room, sheet: &Sheet, root: NodeId) {
    let scale = |colour| eclipse::Type {
        track: eclipse::FIGURES,
        ..set(11.5, 450.0, colour, TextAlign::Right)
    };
    let one = shown_while(b, g, root, "the circuit's scale", several(sheet).negated());
    let (zero, per) = emphasised(g);
    for (db, says) in [(12.0, "+12"), (6.0, "+6"), (0.0, "0"), (-6.0, "−6"), (-12.0, "−12")] {
        let y = g.head + zero - db * per;
        eclipse::text(b, one, "dB", says, (g.on.side(88.0), y), 40.0, scale(eclipse::SCALE));
    }
    let many = shown_while(b, g, root, "the bands' scale", several(sheet));
    for (parent, x, under) in [(one, 60.0, UNDER[0]), (many, 84.0, UNDER[1])] {
        let f = Field::new(g, g.pane, under);
        for step in 1..=8 {
            let db = -10.0 * f64::from(step);
            let y = g.head + f.down(db);
            eclipse::text(
                b,
                parent,
                "level",
                &format!("−{:.0}", -db),
                (g.on.side(x), y),
                40.0,
                scale(eclipse::DIM),
            );
        }
    }
    let (zero, tall) = (g.head + 20.0, g.bottom - g.head - 20.0);
    // The figures stand a little further apart than the bars.
    for (parent, of, at_, said) in [(many, "in", 67.0, 4.0), (root, "out", 32.0, 9.0)] {
        let stream = format!("{NS}/{of}");
        let span = eclipse::Span {
            floor: -60.0,
            zoom: None,
            cut: 12.0,
        };
        for (channel, x) in [(0, g.on.side(at_) + 5.0), (1, g.on.side(at_) + 14.0)] {
            LOOK.level(b, parent, &stream, channel, (x, zero, tall), &span);
        }
        eclipse::peak(b, parent, &stream, (g.on.side(at_) + said, g.head + 4.0), eclipse::TEXT, false);
    }
}
