//! What the effects that hold a level (gate, limiter, de-esser) are built
//! of in Eclipse, over `eclipse_deck`: what was just played with what the
//! effect took from it in light, the level it is held against to pull, and
//! a pane with the effect's own shape at the left.
//!
//! Painted in this order, so that only the middle is drawn anew while it
//! plays: the ground, the lines and the pane's shape; then what moves (the
//! levels, the meters, a level round a knob); then handles, knobs and words.

use frame::document::proto::{Node, NodeId, Paint, Stroke, StrokeAlign, StrokeCap, TextAlign};
use frame::motion::proto::{Motion, Target};
use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Chord, Condition, Control, ControlKind, CurveInput, CurveRef, DragMode, DragRule, EntryId, HandleAxis, InputSource,
    Interact, ParamAddr, PlotRange, PlotStyle, SlotRole, WheelRule, Zoom,
};
use frame::surface::widgets::Builder;

use crate::eclipse::{self, Screen, Span, Theme, at, set};
use crate::eclipse_deck::{Room, dashed, hair, only_while, sets, shown_while};
use crate::eclipse_menu::{self as menus, Icon};

/// The levels of one effect: its colour, its addresses, and the scale they
/// are drawn on.
#[derive(Clone)]
pub struct Levels {
    pub look: Theme,
    pub ns: &'static str,
    pub room: Room,
    /// Where 0 dB is, and how far under it `span` dB are.
    pub zero: f64,
    pub tall: f64,
    pub span: f64,
    /// The parameter that picks another span, and the spans.
    pub zoom: Option<Zoom>,
}

/// The feeds of `panel::Reader`, by the addresses the faces bind.
pub const TRACES: [(&str, &str); 5] = [
    ("in_trace", "input_trace"),
    ("out_trace", "output_trace"),
    ("gr_trace", "gain_reduction_trace"),
    ("gr", "gain_reduction"),
    // What the effect hears, which it holds against its level.
    ("held", "sidechain"),
];

/// The room of an effect with one row of knobs: they stand lower.
pub fn one_row(room: Room) -> Room {
    let on = room.on;
    let row = room.bottom - on.pick(108.0, 140.0);
    Room {
        row,
        deck: row - room.big - on.pick(27.0, 34.0),
        ..room
    }
}

impl Levels {
    pub fn address(&self, id: &str) -> String {
        format!("{}/{id}", self.ns)
    }

    pub fn feed(&self, name: &str, id: &str) -> CurveInput {
        CurveInput {
            name: name.into(),
            source: InputSource::Feed {
                id: EntryId::new(self.address(id)),
            },
        }
    }

    pub fn param(&self, name: &str, id: &str) -> CurveInput {
        CurveInput::param(name, self.address(id))
    }

    /// How far down the window `db` is.
    pub fn y(&self, db: f64) -> f64 {
        self.zero - db * self.tall / self.span
    }

    /// How far the picture goes on under the scale's end: on a phone, where
    /// the sound runs out at its foot.
    fn beneath(&self) -> f64 {
        let g = self.room;
        if g.on == Screen::PHONE {
            (g.bottom - self.zero - self.tall).max(0.0)
        } else {
            0.0
        }
    }

    fn levels(&self) -> (Axis, PlotRange) {
        (
            Axis::Linear {
                min: -self.span,
                max: self.span,
            },
            PlotRange::linear(-self.span, self.span),
        )
    }

    /// The plot in `window` (its top at the header's foot), as wide as the
    /// picture and with 0 dB in its middle, `down` px under the header.
    fn plot(&self, b: &mut Builder<'_>, window: NodeId, name: &str, from: f64, down: f64) -> (NodeId, (f64, f64)) {
        let size = (self.room.right + 2.0, self.tall * 2.0);
        let plot = b.add(window, draw::frame(name, -from, down - self.tall, size.0, size.1));
        (plot, size)
    }

    /// The part of the window from `from` to the scale, under the header.
    pub fn window(&self, b: &mut Builder<'_>, parent: NodeId, from: f64, foot: f64) -> NodeId {
        let g = self.room;
        let mut window = draw::frame("levels", from, g.head, g.right + 2.0 - from, foot - g.head);
        window.clips_content = true;
        b.add(parent, window)
    }

    /// The scale's lines at `marks` (dB, or their share of the span while it
    /// can be picked).
    pub fn lines(&self, b: &mut Builder<'_>, parent: NodeId, marks: &[f64]) {
        for db in marks {
            let line = draw::rect("line", 0.0, self.y(*db) - 0.5, self.room.right, 1.0, hair(0.05));
            b.add(parent, line);
        }
    }

    /// One series of what was played.
    fn series(&self, series: &str, baseline: f64, slots: &[(SlotRole, NodeId)]) -> Control {
        let mut control = Control::new(ControlKind::Curve {
            provider: "dynamics.history".into(),
            inputs: vec![
                self.feed("input", "in_trace"),
                self.feed("output", "out_trace"),
                self.feed("reduction", "gr_trace"),
            ],
            series: Some(series.into()),
            style: PlotStyle::Area { baseline },
            x: Axis::Linear { min: 0.0, max: 1.0 },
            y: self.levels().1,
        });
        control.zoom.clone_from(&self.zoom);
        slots.iter().fold(control, |c, (role, id)| c.slot(*role, id.0))
    }

    /// What came out in grey, and over it in light what was taken from what
    /// went in.
    pub fn played(&self, b: &mut Builder<'_>, window: NodeId, from: f64) {
        let g = self.room;
        let beneath = self.beneath();
        let size = (g.right + 2.0, self.tall * 2.0 + beneath);
        let plot = b.add(window, draw::frame("plot", -from, self.zero - g.head - self.tall, size.0, size.1));
        let series = |name: &str, slots: &[(SlotRole, NodeId)]| {
            let mut control = self.series(name, -1000.0, slots);
            if let ControlKind::Curve { y, .. } = &mut control.kind {
                *y = PlotRange::linear(-self.span * (1.0 + beneath / self.tall), self.span);
            }
            control
        };
        let holder = b.add(plot, draw::frame("going in", 0.0, 0.0, size.0, size.1));
        let taken = draw::solid(&at(self.look.light, if beneath > 0.0 { 0.54 } else { 0.4 }));
        let taken = eclipse::trace(b, holder, size, Some(taken), None);
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(self.look.pale, 0.45)), 1.0)));
        let mut control = series("input", &[(SlotRole::Area, taken), (SlotRole::Trace, line)]);
        control.between = Some(CurveRef::series("output"));
        b.controls.insert(holder, control);

        let holder = b.add(plot, draw::frame("coming out", 0.0, 0.0, size.0, size.1));
        let from = ((g.head + 60.0 - self.zero + self.tall) / size.1).max(0.0);
        let body = draw::linear(
            180.0,
            &[
                (from, &at("#b0b0b0", 0.46)),
                (from + 0.6 * (1.0 - from), &at("#888888", 0.2)),
                (1.0, &at("#606060", 0.06)),
            ],
        );
        let area = eclipse::trace(b, holder, size, Some(body), None);
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#e0e0e0", 0.75)), 1.2)));
        let control = series("output", &[(SlotRole::Area, area), (SlotRole::Trace, line)]);
        b.controls.insert(holder, control);
    }

    /// What was taken away: a curtain of light that hangs from `top`.
    pub fn curtain(&self, b: &mut Builder<'_>, window: NodeId, from: f64, top: f64) {
        let (plot, size) = self.plot(b, window, "curtain", from, top - self.room.head);
        let down = |y: f64| 0.5 + y / size.1;
        let light = |alpha: f64| at(self.look.light, alpha);
        let body = draw::linear(180.0, &[(down(0.0), &light(0.02)), (down(120.0), &light(0.34))]);
        let body = eclipse::trace(b, plot, size, Some(body), None);
        let glow = eclipse::lit_traces(b, plot, size, (4.0, 2.5, 0.8), 1.5, |alpha| draw::solid(&light(alpha)));
        let core = eclipse::trace(b, plot, size, None, Some((draw::solid(self.look.pale), 1.8)));
        let control = self.series("reduction", 1000.0, &[(SlotRole::Area, body)]);
        let control = glow.into_iter().chain([core]).fold(control, |c, id| c.slot(SlotRole::Trace, id.0));
        b.controls.insert(plot, control);
    }

    /// The gain as it was, added above a line and taken away under it: a
    /// lane with its `middle` that far under the header, `half` high either
    /// side for `most` dB.
    pub fn lane(&self, b: &mut Builder<'_>, window: NodeId, from: f64, (middle, half): (f64, f64), most: f64) {
        let size = (self.room.right + 2.0, half * 2.0);
        let mut plot = draw::frame("gain", -from, middle - half, size.0, size.1);
        plot.clips_content = false;
        let plot = b.add(window, plot);
        b.add(plot, draw::rect("line", 0.0, half - 0.5, size.0, 1.0, hair(0.14)));
        let body = eclipse::trace(b, plot, size, Some(draw::solid(&at(self.look.light, 0.3))), None);
        let glow = eclipse::lit_traces(b, plot, size, (4.2, 2.5, 0.8), 1.5, |alpha| {
            draw::solid(&at(self.look.light, alpha))
        });
        let core = eclipse::trace(b, plot, size, None, Some((draw::solid(self.look.pale), 1.7)));
        let mut control = self.series("reduction", 0.0, &[(SlotRole::Area, body)]);
        if let ControlKind::Curve { y, .. } = &mut control.kind {
            *y = PlotRange::linear(-most, most);
        }
        let control = glow.into_iter().chain([core]).fold(control, |c, id| c.slot(SlotRole::Trace, id.0));
        b.controls.insert(plot, control);
    }

    /// The scale's words at `marks` dB, or for each span its own.
    pub fn scale(&self, b: &mut Builder<'_>, root: NodeId, marks: &[f64]) {
        let on = self.room.on;
        for db in marks {
            let holder = b.add(root, draw::frame("level", on.side(84.0) - 40.0, self.y(*db) - 8.0, 40.0, 16.0));
            let colour = if *db == 0.0 { eclipse::TEXT } else { eclipse::SCALE };
            let says = |span: f64| match db * span / self.span {
                0.0 => "0".to_string(),
                over if over > 0.0 => format!("+{over:.0}"),
                under => format!("−{:.0}", -under),
            };
            let kind = eclipse::Type {
                track: eclipse::FIGURES,
                ..set(11.5, 450.0, colour, TextAlign::Right)
            };
            let Some(zoom) = &self.zoom else {
                eclipse::text(b, holder, "value", &says(self.span), (40.0, 8.0), 40.0, kind);
                continue;
            };
            let value = eclipse::text(b, holder, "value", "", (40.0, 8.0), 40.0, kind);
            let names: Vec<String> = zoom.spans.iter().map(|span| says(*span)).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let control = Control::new(ControlKind::Readout)
                .bound(Binding::param(zoom.param.0.clone()))
                .formatted(frame::feed::proto::ValueFormat::labels(&names))
                .slot(SlotRole::Value, value.0);
            b.controls.insert(holder, control);
        }
    }

    /// What is taken away, hanging from `top`, and what comes out: `out` is
    /// its bars' stream, `peak` the one its highest is read from.
    pub fn meters(&self, b: &mut Builder<'_>, root: NodeId, top: f64, (out, peak): (&str, &str)) {
        let on = self.room.on;
        let foot = self.zero + self.tall;
        let span = Span {
            floor: -self.span,
            zoom: self.zoom.clone(),
            cut: 12.0,
        };
        let (x, gr) = (on.side(71.0) + 10.0, self.address("gr"));
        // On the same scale: what is under the window's foot is cut off.
        let below = Span {
            floor: span.floor * (foot - top) / self.tall,
            zoom: span.zoom.clone(),
            cut: 12.0,
        };
        self.look.reduction(b, root, &gr, (x, top, foot - top), &below);
        eclipse::peak(b, root, &gr, (x, self.room.head + 4.0), self.look.light, true);
        for (channel, x) in [(0, on.side(32.0) + 5.0), (1, on.side(32.0) + 14.0)] {
            self.look
                .level(b, root, &self.address(out), channel, (x, self.zero, self.tall), &span);
        }
        let place = (on.side(32.0) + 9.0, self.room.head + 4.0);
        eclipse::peak(b, root, &self.address(peak), place, eclipse::TEXT, false);
    }

    /// The level now, a thin arc round the big knob it is held against.
    pub fn around(&self, b: &mut Builder<'_>, parent: NodeId, x: f64, (floor_db, ceiling_db): (f64, f64)) {
        let g = self.room;
        let reach = g.big + 10.0;
        let ring = b.add(parent, draw::frame("level", x - reach, g.row - reach, reach * 2.0, reach * 2.0));
        let mut arc = draw::frame("arc", 0.0, 0.0, reach * 2.0, reach * 2.0);
        arc.fills = vec![draw::solid(&at(self.look.light, 0.5))];
        arc.stroke = Stroke {
            paints: vec![draw::solid("#00000000")],
            weight: 2.0,
            ..Stroke::default()
        };
        let arc = b.add(ring, arc);
        let kind = ControlKind::Gauge {
            sweep_degrees: 270.0,
            floor_db,
            ceiling_db,
        };
        let control = Control::new(kind).bound(Binding::stream(self.address("held")));
        b.controls.insert(ring, control.slot(SlotRole::ValueArc, arc.0));
    }

    /// Level `id`, a dashed line from `from` with a ring at its end; the
    /// wheel over it moves it too.
    pub fn threshold(&self, b: &mut Builder<'_>, parent: NodeId, (id, name): (&str, &str), from: f64) {
        let g = self.room;
        let mut window = draw::frame("levels", 0.0, g.head, g.right + 12.0, g.bottom - g.head);
        window.clips_content = true;
        let window = b.add(parent, window);
        let (plot, _) = self.plot(b, window, "plot", 0.0, self.zero - g.head);
        let side = g.on.pick(26.0, 40.0);
        let w = g.right + 12.0 - from;
        let grip = b.add(plot, draw::frame(name, from, self.tall - side / 2.0, w, side));
        let line = format!("M 0 {0} H {1}", side / 2.0, w - 26.0);
        let mut line = draw::path("line", 0.0, 0.0, w, side, line, draw::solid(self.look.pale));
        line.fills.clear();
        line.stroke = Stroke {
            paints: vec![draw::solid(&at(self.look.pale, 0.75))],
            weight: 1.2,
            align: StrokeAlign::Center,
            cap: StrokeCap::None,
            dash_pattern: vec![5.0, 5.0],
            ..Stroke::default()
        };
        b.add(grip, line);
        let ring = b.add(grip, draw::frame("handle", w - 22.0 - side / 2.0, 0.0, side, side));
        self.ring(b, ring, side);
        let control = self.pulled(id, &self.levels().0, DragMode::YOnly);
        b.controls.insert(grip, control);
    }

    /// The handle's drawing in `parent`, `side` wide.
    pub fn ring(&self, b: &mut Builder<'_>, parent: NodeId, side: f64) {
        let drawn = self.look.handle(b, parent, self.room.on, side, "", self.look.light);
        if let Some(n) = b.scene.node_mut(drawn.picked) {
            n.visible = false;
        }
    }

    /// Handle `id` up and down the levels' own scale.
    fn pulled(&self, id: &str, axis: &Axis, mode: DragMode) -> Control {
        let mut control = handle(None, Some((self.address(id), HandleAxis::new(axis.clone()))), mode, 0.5 / self.span);
        control.zoom.clone_from(&self.zoom);
        control
    }

    /// The pane's ground and its lines at `marks`, px under the header.
    pub fn pane(&self, b: &mut Builder<'_>, parent: NodeId, marks: &[f64]) -> NodeId {
        let g = self.room;
        let tall = g.bottom - g.head;
        let mut window = draw::frame("pane", 0.0, g.head, g.pane, tall);
        window.clips_content = true;
        let window = b.add(parent, window);
        let ground = draw::solid(&at(self.look.ground.floor, 0.62));
        b.add(window, draw::rect("ground", 0.0, 0.0, g.pane, tall, ground));
        for y in marks {
            b.add(window, draw::rect("line", 0.0, y - 0.5, g.pane, 1.0, hair(0.05)));
        }
        b.add(window, draw::rect("edge", g.pane - 1.0, 0.0, 1.0, tall, hair(0.16)));
        window
    }

    /// Opens and shuts the pane, which is there while `shown` is on.
    pub fn pane_switch(&self, b: &mut Builder<'_>, parent: NodeId, name: &str, shown: &str) {
        let g = self.room;
        for open in [false, true] {
            let sign = if open { Icon::Left } else { Icon::Right };
            let place = (14.0, g.head + 14.0, g.on.pick(82.0, 100.0), g.on.pick(28.0, 34.0));
            let switch = menus::labelled(b, parent, name, sign, place, sets(shown, f64::from(u8::from(!open))));
            let here = Condition::on(shown);
            only_while(b, switch, if open { here } else { here.negated() });
        }
    }

    /// Draws `part` twice: beside the pane while it is there (`shown`), and
    /// from the window's edge while it isn't.
    pub fn beside_the_pane(&self, b: &mut Builder<'_>, parent: NodeId, shown: &str, mut part: impl FnMut(&mut Builder<'_>, NodeId, f64)) {
        for open in [true, false] {
            let here = Condition::on(shown);
            let when = if open { here } else { here.negated() };
            let holder = shown_while(b, self.room, parent, if open { "beside the pane" } else { "alone" }, when);
            part(b, holder, if open { self.room.pane } else { 0.0 });
        }
    }

    /// A line in its light, its core nearly white.
    pub fn lit(&self, b: &mut Builder<'_>, holder: NodeId, size: (f64, f64), glow: (f64, f64, f64), step: f64) -> Vec<NodeId> {
        let light = |alpha: f64| draw::solid(&at(self.look.light, alpha));
        let mut traces = eclipse::lit_traces(b, holder, size, glow, step, light);
        traces.push(eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::BRIGHT), 2.0))));
        traces
    }
}

/// One curve of `provider`, its line drawn by `traces`.
pub struct Drawing {
    pub provider: &'static str,
    pub inputs: Vec<CurveInput>,
    pub x: Axis,
    pub y: PlotRange,
    pub size: (f64, f64),
}

impl Drawing {
    pub fn curve(&self, series: &str, style: PlotStyle, slots: impl IntoIterator<Item = (SlotRole, NodeId)>) -> Control {
        let control = Control::new(ControlKind::Curve {
            provider: self.provider.into(),
            inputs: self.inputs.clone(),
            series: Some(series.into()),
            style,
            x: self.x.clone(),
            y: self.y.clone(),
        });
        slots.into_iter().fold(control, |c, (role, id)| c.slot(role, id.0))
    }

    /// `series` in a holder of its own: a line of `paint`, `pen` wide.
    pub fn line(&self, b: &mut Builder<'_>, plot: NodeId, series: &str, (paint, pen): (Paint, f64), dash: Option<[f64; 2]>) -> NodeId {
        let holder = b.add(plot, draw::frame(series, 0.0, 0.0, self.size.0, self.size.1));
        let line = eclipse::trace(b, holder, self.size, None, Some((paint, pen)));
        if let Some(dash) = dash {
            dashed(b, line, dash);
        }
        let control = self.curve(series, PlotStyle::Line, [(SlotRole::Trace, line)]);
        b.controls.insert(holder, control);
        holder
    }

    /// What is between `series` and `baseline`, filled with `paint`.
    pub fn body(&self, b: &mut Builder<'_>, plot: NodeId, series: &str, baseline: f64, paint: Paint) -> NodeId {
        let holder = b.add(plot, draw::frame(series, 0.0, 0.0, self.size.0, self.size.1));
        let body = eclipse::trace(b, holder, self.size, Some(paint), None);
        let control = self.curve(series, PlotStyle::Area { baseline }, [(SlotRole::Area, body)]);
        b.controls.insert(holder, control);
        holder
    }

    /// `series` as `traces` draw it, which are in `holder`.
    pub fn traced(&self, b: &mut Builder<'_>, holder: NodeId, series: &str, traces: Vec<NodeId>) {
        let control = self.curve(series, PlotStyle::Line, traces.into_iter().map(|id| (SlotRole::Trace, id)));
        b.controls.insert(holder, control);
    }
}

/// An axis of a handle: the address it writes, and where that is.
pub type Along = (String, HandleAxis);

/// A handle that writes `x` across and `y` up; the wheel over it moves `y`,
/// or `x` without one, by `step` of its travel.
pub fn handle(x: Option<Along>, y: Option<Along>, mode: DragMode, step: f64) -> Control {
    let flat = || HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 });
    let wheeled = y.as_ref().or(x.as_ref()).map(|(address, _)| address.clone());
    let split = |along: Option<Along>| along.map_or((None, flat()), |(address, map)| (Some(Binding::param(address)), map));
    let ((x, x_map), (y, y_map)) = (split(x), split(y));
    let wheel = wheeled.clone().map(Binding::param);
    Control::new(ControlKind::Handle { x, y, wheel, x_map, y_map }).interacting(Interact {
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode,
            when: None,
        }],
        wheel: wheeled
            .map(|target| WheelRule {
                chord: Chord::NONE,
                target: ParamAddr::new(target),
                step,
                when: None,
            })
            .into_iter()
            .collect(),
        ..Interact::default()
    })
}

/// `node` moves with `input`, a motion's words: by `from` at 0 and `to` at 1.
pub fn moves(node: &mut Node, target: Target, input: impl Into<String>, (from, to): (f64, f64)) {
    node.motion.push(Motion {
        from,
        to,
        ..Motion::new(target).input(input)
    });
}

/// A bright point in its light, its middle at `(x, y)` of `parent`.
pub fn bead(b: &mut Builder<'_>, parent: NodeId, look: Theme, (x, y): (f64, f64)) -> NodeId {
    let dot = b.add(parent, draw::frame("now", x - 20.0, y - 20.0, 40.0, 40.0));
    b.add(dot, eclipse::soft_dot("light", (20.0, 20.0), 8.0, 2.5, look.light, 1.0));
    b.add(dot, draw::circle("bead", 20.0, 20.0, 3.5, draw::solid(eclipse::WHITE)));
    dot
}

/// A switch that looks like a button: raised, and lit while `address` is on.
pub fn button(b: &mut Builder<'_>, look: Theme, parent: NodeId, name: &str, address: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    let body = b.add(parent, draw::frame("body", x, y, w, h));
    look.raised(b, body, (w, h));
    look.word(b, parent, name, address, (x, y, w, h))
}
