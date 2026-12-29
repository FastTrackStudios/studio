//! The compressor with several bands. It works as the EQ does: every band
//! has its colour, and the picked one's controls take it. Beside the curves,
//! where one band has what was just played, are the frequencies: each band's
//! range, its threshold and what it takes away there (`comp.bands`, which
//! `effect-panel` draws the lines for).

use super::*;

/// The bands' colours: the first is the compressor's own, and the ones next
/// to each other are far apart.
pub(super) const COLOURS: [&str; 6] = ["#ffc928", "#38d2e8", "#ff7d5c", "#b48cff", "#7fdc6a", "#5aa8ff"];
/// Everything that is the whole compressor's: yellow while there is one
/// band, and no band's colour while there are more.
const WHOLE: [&str; 6] = {
    let grey = Theme::NEUTRAL.light;
    [LOOK.light, grey, grey, grey, grey, grey]
};
/// The lowest threshold there is room for, dB.
const FLOOR: f64 = -60.0;

/// The address of how many bands there are, less one.
fn count(sheet: &Sheet) -> String {
    sheet.address("bands")
}

/// There are at least `n` bands.
fn at_least(sheet: &Sheet, n: usize) -> Condition {
    Condition {
        at_least: n as f64 - 1.5,
        ..Condition::on(count(sheet))
    }
}

/// There are several.
pub(super) fn several(sheet: &Sheet) -> Condition {
    at_least(sheet, 2)
}

/// Colours what is the whole compressor's, all but what is under `but`.
pub(super) fn colour(b: &mut Builder<'_>, sheet: &Sheet, root: NodeId, but: &[NodeId]) {
    LOOK.follow(b, root, &count(sheet), &WHOLE, but);
}

/// Colours what is the picked band's.
pub(super) fn colour_as_picked(b: &mut Builder<'_>, root: NodeId) {
    LOOK.follow(b, root, BAND, &COLOURS, &[]);
}

/// Picks band `n`, from 0.
fn picks(n: usize) -> Vec<Command> {
    vec![Command::Set {
        addr: ParamAddr::new(BAND),
        value: n as f64,
    }]
}

/// How many there are, in the bottom bar. A new number starts at the first.
pub(super) fn number_of(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, bar: NodeId, above: Above) {
    let address = count(sheet);
    let rows = ["One band", "2 bands", "3 bands", "4 bands", "5 bands", "6 bands"]
        .iter()
        .enumerate();
    let rows = rows
        .map(|(i, label)| Row::option(label, &address, i as f64).also(picks(0)))
        .collect();
    sheet.take("bands");
    let list = LOOK.menu(b, above, "Bands", 140.0, rows, None);
    let says = ValueFormat::labels(&["1", "2", "3", "4", "5", "6"]);
    eclipse::footer_item(b, bar, g.on, "Bands", &address, (14.0, 84.0), Some(list), Some(says));
}

/// The colour of a band's things, from its middle down.
fn fall(colour: &str, from: f64, to: f64) -> Paint {
    eclipse::vertical(&at(colour, from), &at(colour, to))
}

/// The graph of the bands: where it is in the window, and its dB.
#[derive(Clone, Copy)]
pub(super) struct Field {
    /// Its left edge; the dB beside it stand in a column of `beside`, if they
    /// have one.
    x: f64,
    beside: f64,
    w: f64,
    h: f64,
    /// 0 dB, and how far under it the floor is.
    zero: f64,
    tall: f64,
}

impl Field {
    /// It ends where the controls' dark begins.
    pub(super) fn new(g: Room) -> Self {
        let h = g.row - g.big - g.on.pick(20.0, 26.0) - g.head;
        let zero = g.zero - g.head;
        let beside = g.on.pick(38.0, 44.0);
        Self {
            x: g.pane + beside,
            beside,
            w: g.right - g.pane - beside,
            h,
            zero,
            tall: h - zero - 26.0,
        }
    }

    /// All of a phone's picture.
    pub(super) fn phone(g: Room) -> Self {
        Self {
            x: 0.0,
            beside: 0.0,
            w: g.right,
            h: g.bottom,
            zero: g.zero,
            tall: g.bottom - g.zero - 26.0,
        }
    }

    fn down(&self, db: f64) -> f64 {
        self.zero + self.tall * db / FLOOR
    }
}

/// What `comp.bands` reads of every band.
fn inputs(sheet: &Sheet, more: impl Fn(usize) -> Option<CurveInput>) -> Vec<CurveInput> {
    let splits =
        (0..comp::CROSSOVERS.len()).map(|i| CurveInput::param(format!("split_{}", i + 1), sheet.address(&comp::band_id("split", i))));
    let count = CurveInput::param("bands", count(sheet));
    [count].into_iter().chain(splits).chain((1..=6).filter_map(more)).collect()
}

/// The frequencies, with the bands over them.
pub(super) fn graph(b: &mut Builder<'_>, g: Room, f: Field, sheet: &mut Sheet, parent: NodeId) {
    for split in 0..comp::CROSSOVERS.len() {
        sheet.take(&comp::band_id("split", split));
    }
    let mut window = draw::frame("bands", f.x, g.head, f.w, f.h);
    window.clips_content = true;
    let window = b.add(parent, window);
    // The spectrum over all that stands still under it: only it is drawn again.
    ranges(b, f, sheet, window);
    scale(b, f, window);
    spectrum(b, f, window);
    if f.beside > 0.0 {
        beside(b, g, f, parent);
    }
    reductions(b, f, sheet, window);
    thresholds(b, f, sheet, window);
    // What is pressed: a band's own ground picks it, each from its left edge
    // on, under the next one's.
    for n in 0..6 {
        let edge = if n == 0 {
            window
        } else {
            carried(b, sheet, window, (f.w, f.h), n - 1)
        };
        let ground = b.add(edge, draw::frame(&format!("Band {}", n + 1), 0.0, 0.0, f.w, f.h));
        let mut control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
            press: picks(n),
            ..Interact::default()
        });
        control.show_if = Some(at_least(sheet, n + 1));
        b.controls.insert(ground, control);
    }
    for split in 0..comp::CROSSOVERS.len() {
        crossover(b, g, f, sheet, window, split);
    }
    for n in 0..6 {
        handle(b, g, f, sheet, window, n);
    }
}

/// A place in `parent` that stands where bands `split` and the next meet, of
/// a width `w`: nothing itself, it carries what is put in it.
fn carried(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, (w, h): (f64, f64), split: usize) -> NodeId {
    let across_it = b.add(parent, draw::frame("across", 0.0, 0.0, w, h));
    let edge = b.add(across_it, draw::frame("edge", 0.0, 0.0, 0.0, h));
    let control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(sheet.address(&comp::band_id("split", split)))),
        y: None,
        wheel: None,
        x_map: HandleAxis::new(across()),
        y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
    });
    b.controls.insert(edge, control);
    edge
}

fn curve(inputs: Vec<CurveInput>, series: String, style: PlotStyle, y: PlotRange) -> Control {
    Control::new(ControlKind::Curve {
        provider: "comp.bands".into(),
        inputs,
        series: Some(series),
        style,
        x: across(),
        y,
    })
}

/// How far each band reaches, in its colour, the picked one's brighter.
fn ranges(b: &mut Builder<'_>, f: Field, sheet: &Sheet, window: NodeId) {
    let size = (f.w, f.h - f.zero);
    for (n, colour) in COLOURS.iter().enumerate() {
        for (name, from, to) in [("range", 0.13, 0.03), ("picked", 0.2, 0.06)] {
            let holder = b.add(window, draw::frame(name, 0.0, f.zero, size.0, size.1));
            let body = eclipse::trace(b, holder, size, Some(fall(colour, from, to)), None);
            let mut control = curve(
                inputs(sheet, |_| None),
                format!("range_{}", n + 1),
                PlotStyle::Area { baseline: 0.0 },
                PlotRange::linear(0.0, 1.0),
            )
            .slot(SlotRole::Area, body.0);
            if name == "picked" {
                control.show_if = Some(Condition::any_of(BAND, &[n as f64]));
            }
            b.controls.insert(holder, control);
        }
    }
}

/// What comes out.
fn spectrum(b: &mut Builder<'_>, f: Field, window: NodeId) {
    let size = (f.w, f.h - f.zero);
    let holder = b.add(window, draw::frame("spectrum", 0.0, f.zero, size.0, size.1));
    let (body, line) = eclipse::heard();
    let body = eclipse::trace(b, holder, size, Some(body), None);
    let line = eclipse::trace(b, holder, size, None, Some((line, 1.0)));
    let mut control = Control::new(ControlKind::Plot {
        style: PlotStyle::Line,
        x: across(),
        y: PlotRange::linear(-90.0, 0.0),
    })
    .bound(Binding::stream(format!("{NS}/spectrum")))
    .slot(SlotRole::Area, body.0)
    .slot(SlotRole::Trace, line.0);
    control.to_edges = true;
    b.controls.insert(holder, control);
}

/// Lines for the dB and the frequencies, faint, with their names.
fn scale(b: &mut Builder<'_>, f: Field, window: NodeId) {
    for i in 0..=6 {
        let db = FLOOR * f64::from(i) / 6.0;
        let y = f.down(db);
        b.add(
            window,
            draw::rect("line", 0.0, y - 0.5, f.w, 1.0, hair(if i == 0 { 0.14 } else { 0.05 })),
        );
    }
    for (hz, name) in [
        (50.0, "50"),
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1000.0, "1k"),
        (2000.0, "2k"),
        (5000.0, "5k"),
        (10_000.0, "10k"),
    ] {
        let x = across().to_unit(hz) * f.w;
        b.add(window, draw::rect("line", x - 0.5, f.zero, 1.0, f.h - f.zero, hair(0.05)));
        eclipse::text(b, window, "frequency", name, (x, f.h - 11.0), 40.0, small(TextAlign::Center));
    }
}

fn small(align: TextAlign) -> eclipse::Type<'static> {
    set(10.5, 450.0, eclipse::DIM, align)
}

/// The picture's dB in a column of their own, and what each of the two
/// scales is of: this one the thresholds', the one at the right the meters'.
fn beside(b: &mut Builder<'_>, g: Room, f: Field, parent: NodeId) {
    let column = b.add(parent, draw::frame("threshold scale", g.pane, g.head, f.beside, f.h));
    let ground = draw::solid(LOOK.ground.floor);
    b.add(column, draw::rect("ground", 0.0, f.zero, f.beside, f.h - f.zero, ground));
    b.add(column, draw::rect("edge", f.beside - 1.0, f.zero, 1.0, f.h - f.zero, hair(0.2)));
    for i in 0..=6 {
        let db = FLOOR * f64::from(i) / 6.0;
        let (y, says) = (f.down(db), if i == 0 { "0".into() } else { format!("−{:.0}", -db) });
        b.add(column, draw::rect("tick", f.beside - 5.0, y - 0.5, 4.0, 1.0, hair(0.2)));
        // 0 dB is at the column's upper edge.
        let y = if i == 0 { y + 7.0 } else { y };
        eclipse::text(b, column, "dB", &says, (f.beside - 9.0, y), 30.0, small(TextAlign::Right));
    }
    let y = g.zero - g.on.pick(9.0, 11.0);
    let name = |align| set(10.5, 500.0, eclipse::TEXT, align);
    eclipse::text(b, parent, "scale", "Threshold", (g.pane + 8.0, y), 70.0, name(TextAlign::Left));
    eclipse::text(
        b,
        parent,
        "scale",
        "Level",
        (g.on.side(84.0), g.head + 4.0),
        40.0,
        name(TextAlign::Right),
    );
}

/// What each band takes away, hanging from 0 dB: one line across all of
/// them, each part in its band's colour.
fn reductions(b: &mut Builder<'_>, f: Field, sheet: &Sheet, window: NodeId) {
    let size = (f.w, f.tall);
    for (n, colour) in COLOURS.iter().enumerate() {
        let holder = b.add(window, draw::frame("reduction", 0.0, f.zero, size.0, size.1));
        let body = eclipse::trace(b, holder, size, Some(fall(colour, 0.5, 0.34)), None);
        let mut slots: Vec<_> = eclipse::lit_traces(b, holder, size, (4.0, 2.5, 0.8), 1.25, |alpha| draw::solid(&at(colour, alpha)))
            .into_iter()
            .map(|id| (SlotRole::Trace, id))
            .collect();
        let core = eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::WHITE), 1.6)));
        slots.extend([(SlotRole::Trace, core), (SlotRole::Area, body)]);
        let taken = |n: usize| Some(CurveInput::stream(format!("reduction_{n}"), format!("{NS}/band_{n}")));
        let control = curve(
            inputs(sheet, taken),
            format!("reduction_{}", n + 1),
            PlotStyle::Area { baseline: 0.0 },
            PlotRange::linear(FLOOR, 0.0),
        );
        b.controls
            .insert(holder, slots.into_iter().fold(control, |c, (role, id)| c.slot(role, id.0)));
    }
}

/// Each band's threshold, from edge to edge.
fn thresholds(b: &mut Builder<'_>, f: Field, sheet: &Sheet, window: NodeId) {
    let size = (f.w, f.tall);
    for (n, colour) in COLOURS.iter().enumerate() {
        let holder = b.add(window, draw::frame("threshold", 0.0, f.zero, size.0, size.1));
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(colour, 0.9)), 1.4)));
        if let Some(n) = b.scene.node_mut(line) {
            n.stroke.dash_pattern = vec![5.0, 5.0];
        }
        let at = |n: usize| {
            Some(CurveInput::param(
                format!("threshold_{n}"),
                sheet.address(&comp::band_id("mb_threshold", n - 1)),
            ))
        };
        let control = curve(
            inputs(sheet, at),
            format!("threshold_{}", n + 1),
            PlotStyle::Line,
            PlotRange::linear(FLOOR, 0.0),
        );
        b.controls.insert(holder, control.slot(SlotRole::Trace, line.0));
    }
}

/// Where two bands meet: a line, and a ring in both their colours that is
/// dragged across.
fn crossover(b: &mut Builder<'_>, g: Room, f: Field, sheet: &Sheet, window: NodeId, split: usize) {
    let side = g.on.pick(26.0, 40.0);
    let (c, r) = (side / 2.0, g.on.pick(6.5, 9.5));
    let grip = b.add(
        window,
        draw::frame(&format!("Crossover {}", split + 1), (f.w - side) / 2.0, 0.0, side, f.h),
    );
    let y = f.h - 26.0 - side / 2.0;
    b.add(
        grip,
        draw::rect("line", c - 0.5, f.zero, 1.0, f.h - f.zero, draw::solid(&at(eclipse::WHITE, 0.34))),
    );
    let ring = b.add(grip, draw::frame("handle", 0.0, y - c, side, side));
    b.add(ring, eclipse::soft_dot("halo", (c, c), r + 2.0, 2.0, eclipse::WHITE, 0.3));
    let both = draw::linear(90.0, &[(0.35, COLOURS[split]), (0.65, COLOURS[split + 1])]);
    b.add(ring, draw::circle("ring", c, c, r + 1.0, both));
    b.add(ring, draw::circle("hole", c, c, r - 1.2, draw::solid(LOOK.ground.hole)));
    let mut control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(sheet.address(&comp::band_id("split", split)))),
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
    control.show_if = Some(at_least(sheet, split + 2));
    b.controls.insert(grip, control);
}

/// A band's handle in the middle of its threshold: dragged up and down, and
/// pressed to pick the band. Half the way to one edge and half the way to
/// the other is the middle, so it hangs in two places, each in half the
/// width. The last band there is ends at the graph's right side.
fn handle(b: &mut Builder<'_>, g: Room, f: Field, sheet: &Sheet, window: NodeId, n: usize) {
    let half = (f.w / 2.0, f.tall);
    for last in [false, true] {
        // The first is never the last, and the sixth always is.
        if (n == 0 && last) || (n == 5 && !last) {
            continue;
        }
        let there = b.add(window, draw::frame("band", 0.0, f.zero, f.w, f.tall));
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(if last {
            Condition::any_of(count(sheet), &[n as f64])
        } else {
            at_least(sheet, n + 2)
        });
        b.controls.insert(there, shown);
        let left = if n == 0 { there } else { carried(b, sheet, there, half, n - 1) };
        let middle = if last {
            b.add(left, draw::frame("right side", half.0, 0.0, 0.0, half.1))
        } else {
            carried(b, sheet, left, half, n)
        };
        let side = g.on.pick(40.0, 56.0);
        let grip = b.add(middle, draw::frame(&format!("Threshold {}", n + 1), -side / 2.0, 0.0, side, side));
        let drawn = LOOK.handle(b, grip, g.on, side, &format!("{}", n + 1), COLOURS[n]);
        let here = Condition::any_of(BAND, &[n as f64]);
        for (part, when) in [(drawn.picked, here.clone()), (drawn.rest, here.negated())] {
            let mut shown = Control::new(ControlKind::Readout);
            shown.show_if = Some(when);
            b.controls.insert(part, shown);
        }
        let address = ParamAddr::new(sheet.address(&comp::band_id("mb_threshold", n)));
        let control = Control::new(ControlKind::Handle {
            x: None,
            y: Some(Binding::param(address.0.clone())),
            wheel: Some(Binding::param(address.0.clone())),
            x_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
            y_map: HandleAxis::new(Axis::Linear { min: FLOOR, max: 0.0 }),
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
            press: picks(n),
            ..Interact::default()
        });
        b.controls.insert(grip, control);
    }
}

/// Every band's curve, on the scale one band's has.
pub(super) fn pane(b: &mut Builder<'_>, g: Room, sheet: &Sheet, parent: NodeId) {
    let tall = g.bottom - g.head;
    let mut window = draw::frame("pane", 0.0, g.head, g.pane, tall);
    window.clips_content = true;
    let window = b.add(parent, window);
    b.add(
        window,
        draw::rect("ground", 0.0, 0.0, g.pane, tall, draw::solid(&at(LOOK.ground.floor, 0.6))),
    );
    let size = (g.pane * 2.0, g.tall * 2.0);
    let plot = b.add(window, draw::frame("plot", 0.0, g.zero - g.head - g.tall, size.0, size.1));
    let curve = |b: &mut Builder<'_>, series: &str, n: usize, slots: Vec<NodeId>, holder: NodeId, when: Condition| {
        let of = |name: &str| CurveInput::param(name, sheet.address(&comp::band_id(&format!("mb_{name}"), n)));
        let mut control = Control::new(ControlKind::Curve {
            provider: "comp.transfer".into(),
            inputs: ["threshold", "ratio", "knee", "range", "mode"].map(of).into(),
            series: Some(series.into()),
            style: PlotStyle::Line,
            x: Axis::Linear { min: -60.0, max: 60.0 },
            y: PlotRange::linear(-60.0, 60.0),
        });
        control.zoom = Some(Zoom { across: true, ..spans() });
        control.show_if = Some(when);
        b.controls
            .insert(holder, slots.into_iter().fold(control, |c, id| c.slot(SlotRole::Trace, id.0)));
    };
    let frame = |b: &mut Builder<'_>, name: &str| b.add(plot, draw::frame(name, 0.0, 0.0, size.0, size.1));
    let holder = frame(b, "unity");
    let line = eclipse::trace(b, holder, size, None, Some((hair(0.16), 1.0)));
    if let Some(n) = b.scene.node_mut(line) {
        n.stroke.dash_pattern = vec![2.0, 5.0];
    }
    curve(b, "unity", 0, vec![line], holder, several(sheet));
    for (n, colour) in COLOURS.iter().enumerate() {
        let holder = frame(b, "curve");
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(colour, 0.55)), 1.6)));
        curve(b, "transfer", n, vec![line], holder, at_least(sheet, n + 1));
    }
    for (n, colour) in COLOURS.iter().enumerate() {
        let holder = frame(b, "picked");
        let mut lit = eclipse::lit_traces(b, holder, size, (5.0, 3.0, 1.0), 1.4, |alpha| draw::solid(&at(colour, alpha)));
        lit.push(eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::WHITE), 2.2))));
        curve(b, "transfer", n, lit, holder, Condition::any_of(BAND, &[n as f64]));
    }
    b.add(window, draw::rect("edge", g.pane - 1.0, 0.0, 1.0, tall, hair(0.16)));
}

/// The picked band's controls, where one band has the compressor's, in its
/// colour. Gives back the menus, which are no part of `parent`.
pub(super) fn controls(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, parent: NodeId, above: Above) -> Vec<NodeId> {
    for n in 0..6 {
        for field in comp::BAND_PARAMS {
            sheet.take(&comp::band_id(&format!("mb_{field}"), n));
        }
    }
    let own = |field: &str| format!("{NS}/mb_{field}_{{n}}");
    let each = b.add(parent, draw::frame("band {n}", 0.0, 0.0, g.w, g.on.h));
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

    // Which one it is, and what is heard of it.
    let mid = g.head + g.on.pick(28.0, 34.0);
    let size = g.on.pick(14.0, 16.0);
    eclipse::text(
        b,
        each,
        "band",
        "Band {n}",
        (22.0, mid),
        80.0,
        set(size, 600.0, LOOK.light, TextAlign::Left),
    );
    let wide = g.on.pick(56.0, 68.0);
    for (i, (field, name)) in [("solo", "Solo"), ("mute", "Mute"), ("bypass", "Bypass")].into_iter().enumerate() {
        let x = g.pane - 14.0 - wide * (3 - i) as f64;
        LOOK.word(b, each, name, &own(field), (x, mid - 13.0, wide, 26.0));
    }

    let [a, ratio, middle, attack, release, _] = g.columns;
    for (field, name, unit, x, format) in [
        ("threshold", "Threshold", "dB", a, number(1, false)),
        (
            "ratio",
            "Ratio",
            ": 1",
            ratio,
            number(1, false).mark(comp::RATIO_INFINITY_SENTINEL, "∞"),
        ),
        ("attack", "Attack", "ms", attack, plain()),
        ("release", "Release", "ms", release, plain()),
    ] {
        let k = Knob {
            form: Form::Cap,
            address: &own(field),
            name,
            unit,
            at: (x, g.row),
            radius: g.big,
            format,
        };
        let (made, _) = LOOK.knob(b, each, &k);
        let bound = b.controls.get_mut(&made).and_then(|c| c.binding.as_mut());
        if let ("ratio", Some(bound)) = (field, bound) {
            bound.curve = ratio_curve();
        }
    }
    let styles = names(&contract(sheet, id::STYLE));
    let styles: Vec<&str> = styles.iter().map(String::as_str).collect();
    let (x, w) = (middle - 64.0 * g.k, 128.0 * g.k);
    let last = release - 40.0 * g.k;
    let mut lists = Vec::new();
    for (name, field, says, face, at) in [
        (
            "Style",
            "style",
            styles.as_slice(),
            Face::Main,
            (x, g.row - 24.0 * g.k, w, 36.0 * g.k),
        ),
        ("Mode", "mode", &MODES[..], Face::Soft, (x, g.row + 22.0 * g.k, w, 28.0 * g.k)),
        (
            "Key",
            "scsrc",
            &KEYS[..],
            Face::Soft,
            (last, g.under - 14.0 * g.k, 104.0 * g.k, 28.0 * g.k),
        ),
    ] {
        let address = own(field);
        let rows = says.iter().enumerate();
        let rows = rows.map(|(i, label)| Row::option(label, &address, i as f64)).collect();
        let list = LOOK.menu(b, above, name, 150.0, rows, Some(each));
        colour_as_picked(b, list);
        lists.push(list);
        LOOK.choice(b, each, name, &address, at, face, &[], (list, says));
    }
    let left = a - 32.0 * g.k;
    let apart = (last - left - 4.0) / 5.0;
    for (i, (field, name, format)) in [
        ("knee", "Knee", ValueFormat::decimals(0)),
        ("range", "Range", ValueFormat::decimals(0)),
        ("mix", "Band mix", ValueFormat::decimals(0)),
        ("schp", "Key from", ValueFormat::default().mark(20.0, "Off")),
        ("sclp", "Key to", ValueFormat::default().mark(20.0, "Off")),
    ]
    .into_iter()
    .enumerate()
    {
        let k = Knob {
            form: Form::Beside,
            address: &own(field),
            name,
            unit: "",
            at: (left + apart * i as f64, g.under),
            radius: 15.0 * g.k,
            format,
        };
        LOOK.knob(b, each, &k);
    }
    reduction_meter(b, g, each, "band_{n}");
    colour_as_picked(b, each);
    lists
}
