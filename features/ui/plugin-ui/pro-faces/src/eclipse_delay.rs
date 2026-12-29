//! The delay in Eclipse: every repeat a small spectrum standing on its beat,
//! the left's up and the right's down, lit as the sound it repeats was; the
//! filters of the loop at the left on the same light, and the knobs below.

use frame::document::proto::{NodeId, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{
    AddRule, Assign, Axis, Binding, Chord, Command, Condition, Control, ControlKind, CurveInput, DragMode, DragRule, HandleAxis, Interact,
    ParamAddr, Placement, PlotRange, PlotStyle, Share, Show, SlotRole, WheelRule,
};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use delay::{filters, id};

use crate::eclipse::{self, Form, Knob, Screen, Theme, at, number, set};
use crate::eclipse_deck::{
    Deck, Room, balance, caption, constants, dashed, finish, ground, hair, only_while, sets, shown_while, slotted, whole,
};
use crate::eclipse_menu::{self as menus, Above, Face, Icon, Row};
use crate::kit::{NOTES, Sheet, contract};
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::BLUE;

const NS: &str = "delay";
const POWER: &str = "delay/on";
/// Which drawer is open: none, the taps', the rest.
const DRAWER: &str = "delay/drawer";
const PANE_SHOWN: &str = "delay/pane";
/// How much of the song the repeats are drawn over.
const SHOWN: &str = "delay/show";
const TEMPO: &str = "delay/bpm_picture";

/// What can be shown, quarter notes.
pub(crate) const SPANS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
const SPAN_NAMES: [&str; 5] = ["1 beat", "2 beats", "1 bar", "2 bars", "4 bars"];
/// A bar.
const FIRST_SPAN: usize = 2;

/// How far under the sound the ground of the repeats is, dB, and how far
/// over it the picture goes.
const DEEP: f64 = 42.0;
const OVER: f64 = 1.06;

/// The delay's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn delay() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, delay::parameters());
        let mut scene = plugin_faces::face::canvas("Delay", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.delay.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    let feeds = [
        ("out", "output"),
        ("wet", "wet"),
        ("spectrum", "spectrum_wet"),
        ("repeats", "repeats"),
        ("loop_left", "loop_left"),
        ("loop_right", "loop_right"),
    ];
    Pro {
        effect: "delay",
        name: "Delay",
        description: "Every part of the delay: its repeats on the beat, as loud and as bright as they come back, both times free or a note, the filters in the loop, placed taps, and the machine's own.",
        schema: effect_schemas::DELAY_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::delay()],
        controls: sheet.controls,
        views: sheet.views,
        meters: feeds
            .into_iter()
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// What `delay.repeats` reads, drawn `width` px wide over what `show` (an
/// input of that name) picks.
pub(crate) fn repeats_inputs(width: f64, show: CurveInput) -> Vec<CurveInput> {
    let feeds = ["repeats", "loop_left", "loop_right"].map(|name| CurveInput::feed(name, format!("{NS}/{name}")));
    let spans: Vec<(String, f64)> = SPANS.iter().enumerate().map(|(i, s)| (format!("span_{i}"), *s)).collect();
    let mut inputs: Vec<CurveInput> = feeds.into();
    inputs.extend([show, CurveInput::param("bpm", TEMPO)]);
    inputs.extend(constants(
        spans.iter().map(|(name, s)| (name.as_str(), *s)).chain([("width", width)]),
    ));
    inputs
}

/// One line of `delay.repeats`, `inputs` from [`repeats_inputs`].
pub(crate) fn repeats_line(inputs: Vec<CurveInput>, series: String) -> Control {
    Control::new(ControlKind::Curve {
        provider: "delay.repeats".into(),
        inputs,
        series: Some(series),
        style: PlotStyle::Area { baseline: 0.0 },
        x: Axis::Linear { min: 0.0, max: 1.0 },
        y: PlotRange::linear(0.0, OVER),
    })
}

/// The controls that aren't the parameter as the contract has it.
fn mapped(sheet: &mut Sheet) {
    // 0 to 1.1 in the contract, 0 to 110 % here.
    for (id, most, default) in [(id::FEEDBACK, 110.0, 35.0), (id::WIDTH, 200.0, 100.0)] {
        let shown = Parameter::new(id, "", Unit::Other("%".into()), 0.0, most, default);
        sheet.map(id, id, shown, "@linear{slope 0.01, at 0}");
    }
    // Notes from the shortest to the longest: a knob turned up is later.
    let mut order: Vec<usize> = (0..NOTES.len()).collect();
    order.sort_by(|a, b| beats(*a).total_cmp(&beats(*b)));
    let names: Vec<&str> = order.iter().map(|i| NOTES[*i]).collect();
    let values: Vec<String> = order.iter().map(ToString::to_string).collect();
    for id in [id::NOTE_LEFT, id::NOTE_RIGHT] {
        let first = contract(sheet, id).default;
        let shown = Parameter {
            default: order.iter().position(|i| *i as f64 == first).unwrap_or(0) as f64,
            ..Parameter::choice(ParameterId::name(id), "", &names)
        };
        sheet.map(id, id, shown, &format!("@table{{values ({})}}", values.join(" ")));
    }
    sheet.tempo_view();
    for (side, time, note) in SIDES {
        let synced = (id::TIME_SYNC, 1.0, note);
        sheet.synced_view(&format!("ms_{side}"), time, (0.0, 24_000.0), synced);
        sheet.beats_view(&format!("beats_{side}"), time, (0.0, 32.0), synced);
    }
}

fn beats(note: usize) -> f64 {
    effect_face::note_beats(note as f64)
}

/// Either side's name in addresses, its time and its note.
const SIDES: [(&str, &str, &str); 2] = [("left", id::TIME_LEFT, id::NOTE_LEFT), ("right", id::TIME_RIGHT, id::NOTE_RIGHT)];

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    mapped(sheet);
    sheet.local("drawer", "Drawer", &["Closed", "Taps", "More"]);
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Filters", true));
    let show = Parameter {
        default: FIRST_SPAN as f64,
        ..Parameter::choice(ParameterId::name("show"), "Show", &SPAN_NAMES)
    };
    sheet.local_as("show", show);
    ground(b, LOOK, g, root);

    for open in [true, false] {
        let shown = Condition::on(PANE_SHOWN);
        let when = if open { shown } else { shown.negated() };
        let holder = shown_while(b, g, root, if open { "beside the filters" } else { "alone" }, when);
        let lane = Lane::new(g, if open { g.pane } else { 0.0 });
        lane.draw(b, holder);
    }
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
    let band = filter_pane(b, &mut deck, root);
    deck.dark(b, root);
    pane_switch(b, g, root);
    controls(b, &mut deck, root);
    scales_and_meters(b, g, root);

    LOOK.header(b, root, g.on, "Delay", POWER);
    LOOK.window(b, root, g.on, "Delay");
    footer(b, &mut deck, root);
    picked_filter(b, &mut deck, band);
    taps(b, &mut deck);
    rest(b, &mut deck, root);
    finish(b, g, root, above);
}

/// Where the repeats are drawn.
#[derive(Clone, Copy)]
struct Lane {
    g: Room,
    /// It starts here; the sound itself is at `start`.
    from: f64,
    start: f64,
    /// How wide the beats are together.
    wide: f64,
    top: f64,
    foot: f64,
    /// The ground, and how tall a repeat as loud as the sound is.
    mid: f64,
    half: f64,
}

impl Lane {
    fn new(g: Room, from: f64) -> Self {
        let start = from + g.on.pick(34.0, 42.0);
        let (top, foot) = (g.head + g.on.pick(32.0, 36.0), g.deck - g.on.pick(8.0, 14.0));
        Self {
            g,
            from,
            start,
            wide: g.right - start - 6.0,
            top,
            foot,
            mid: f64::midpoint(top, foot),
            half: (foot - top) / 2.0 - 2.0,
        }
    }

    /// How tall `db` stands.
    fn height(&self, db: f64) -> f64 {
        self.half * (1.0 + db / DEEP).clamp(0.0, OVER)
    }

    fn draw(self, b: &mut Builder<'_>, holder: NodeId) {
        let g = self.g;
        let mut window = draw::frame("repeats", self.from, g.head, g.right - self.from + 1.0, g.bottom - g.head);
        window.clips_content = true;
        let window = b.add(holder, window);
        // Light along the ground, where left and right part.
        let glow = draw::radial(&[
            (0.0, &at(LOOK.light, 0.1)),
            (0.5, &at(LOOK.light, 0.025)),
            (1.0, &at(LOOK.light, 0.0)),
        ]);
        let reach = ((g.right - self.from) * 0.8).max(300.0);
        let (x, mid) = (self.start - self.from, self.mid - g.head);
        b.add(window, draw::circle("light", x, mid, reach, glow));
        for (i, span) in SPANS.iter().enumerate() {
            self.beats(b, holder, i, *span);
        }
        for db in [-12.0, -24.0, -36.0] {
            for way in [-1.0, 1.0] {
                let y = mid + way * self.height(db) - 0.5;
                b.add(window, draw::rect("line", 0.0, y, g.right - self.from, 1.0, hair(0.035)));
            }
        }
        for (name, turned) in [("left", false), ("right", true)] {
            // Drawn up from the ground; the right's is upside down.
            let (w, h) = (self.wide, self.half * OVER);
            let mut half = draw::frame(name, x, mid - if turned { 0.0 } else { h }, w, h);
            if turned {
                (half.transform.d, half.transform.ty) = (-1.0, mid + h);
            }
            let half = b.add(window, half);
            self.side(b, half, (w, h), name);
        }
        b.add(
            window,
            draw::rect(
                "ground",
                0.0,
                mid - 0.5,
                g.right - self.from,
                1.0,
                draw::solid(&at(LOOK.pale, 0.34)),
            ),
        );
        for (name, y) in [("L", self.mid - 12.0), ("R", self.mid + 13.0)] {
            let small = set(12.0, 600.0, eclipse::DIM, TextAlign::Left);
            eclipse::text(b, holder, "side", name, (self.from + 14.0, y), 20.0, small);
        }
        self.handles(b, holder);
    }

    /// The beats while `span` of them are shown, and their names.
    fn beats(self, b: &mut Builder<'_>, holder: NodeId, i: usize, span: f64) {
        let g = self.g;
        let here = shown_while(b, g, holder, SPAN_NAMES[i], Condition::any_of(SHOWN, &[i as f64]));
        let step = if span > 8.0 {
            1.0
        } else if span > 2.0 {
            0.5
        } else {
            0.25
        };
        let size = g.on.pick(11.5, 12.5);
        let y = self.foot + g.on.pick(14.0, 18.0);
        for n in 0..=(span / step) as usize {
            let beat = n as f64 * step;
            let x = self.start + beat / span * self.wide;
            let (whole, bar) = (beat.fract() == 0.0, beat % 4.0 == 0.0);
            let alpha = if bar {
                0.15
            } else if whole {
                0.075
            } else {
                0.032
            };
            b.add(
                here,
                draw::rect("beat", x - 0.5, g.head, 1.0, self.foot + 6.0 - g.head, hair(alpha)),
            );
            let name = if span > 8.0 {
                let bars = beat / 4.0;
                bar.then(|| format!("{bars} {}", if bars == 1.0 { "bar" } else { "bars" }))
            } else if span > 2.0 {
                whole.then(|| beat.to_string())
            } else {
                let notes = ["1/16", "1/8", "1/8.", "1/4", "1/4+1/16", "1/4.", "1/4..", "1/2"];
                n.checked_sub(1).and_then(|n| notes.get(n)).map(|n| (*n).to_string())
            };
            let Some(name) = name.filter(|_| beat > 0.0 && x < g.right - 16.0) else {
                continue;
            };
            let colour = if bar { eclipse::TEXT } else { eclipse::DIM };
            eclipse::text(b, here, "beat", &name, (x, y), 60.0, set(size, 450.0, colour, TextAlign::Center));
        }
        if span > 2.0 && span <= 8.0 {
            let quiet = set(size, 450.0, eclipse::FAINT, TextAlign::Left);
            eclipse::text(b, here, "beats", "Beats", (self.start + 4.0, y), 40.0, quiet);
        }
    }

    /// One side's sound and its repeats, in a frame `size` large that stands
    /// on the ground.
    fn side(self, b: &mut Builder<'_>, half: NodeId, size: (f64, f64), name: &str) {
        let curve = |b: &mut Builder<'_>, series: &str, slots: Vec<(SlotRole, NodeId)>, holder: NodeId| {
            let inputs = repeats_inputs(size.0, CurveInput::param("show", SHOWN));
            let control = repeats_line(inputs, format!("{name}_{series}"));
            let control = slots.into_iter().fold(control, |c, (role, id)| c.slot(role, id.0));
            b.controls.insert(holder, control);
        };
        let layer = |b: &mut Builder<'_>, name: &str| b.add(half, draw::frame(name, 0.0, 0.0, size.0, size.1));
        let up = |stops: &[(f64, &str, f64)]| {
            let stops: Vec<(f64, String)> = stops.iter().map(|(u, colour, alpha)| (*u, at(colour, *alpha))).collect();
            draw::linear(0.0, &stops.iter().map(|(u, c)| (*u, c.as_str())).collect::<Vec<_>>())
        };

        // The sound itself is the music: grey.
        let holder = layer(b, "sound");
        let area = eclipse::trace(b, holder, size, Some(draw::solid("#c8c8c80d")), None);
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid("#d2d2d240"), 1.0)));
        curve(b, "sound", vec![(SlotRole::Area, area), (SlotRole::Trace, line)], holder);
        let holder = layer(b, "sound now");
        let area = eclipse::trace(b, holder, size, Some(draw::solid("#d7d7d74d")), None);
        curve(b, "sound_lit", vec![(SlotRole::Area, area)], holder);
        b.add(
            half,
            draw::rect("start", -0.6, size.1 - self.half, 1.2, self.half, draw::solid("#e6e6e699")),
        );

        // How loud each comes back, and how much of it is heard now.
        let holder = layer(b, "repeats");
        let body = up(&[(0.0, LOOK.light, 0.04), (1.0, LOOK.light, 0.22)]);
        let area = eclipse::trace(b, holder, size, Some(body), None);
        let edge = up(&[(0.0, LOOK.light, 0.2), (1.0, LOOK.light, 0.55)]);
        let line = eclipse::trace(b, holder, size, None, Some((edge, 1.1)));
        curve(b, "hills", vec![(SlotRole::Area, area), (SlotRole::Trace, line)], holder);

        let holder = layer(b, "heard now");
        let lit = up(&[(0.0, LOOK.light, 0.1), (0.5, LOOK.light, 0.44), (1.0, LOOK.pale, 0.86)]);
        let area = eclipse::trace(b, holder, size, Some(lit), None);
        let mut slots = vec![(SlotRole::Area, area)];
        for (pen, colour, low, high) in [
            (9.0, LOOK.light, 0.02, 0.16),
            (4.5, LOOK.light, 0.05, 0.28),
            (1.2, LOOK.pale, 0.3, 1.0),
        ] {
            let paint = up(&[(0.0, colour, low), (1.0, colour, high)]);
            slots.push((SlotRole::Trace, eclipse::trace(b, holder, size, None, Some((paint, pen)))));
        }
        curve(b, "lit", slots, holder);

        let holder = layer(b, "stems");
        let paint = up(&[(0.0, LOOK.pale, 0.35), (1.0, eclipse::WHITE, 0.9)]);
        let line = eclipse::trace(b, holder, size, None, Some((paint, 1.2)));
        curve(b, "stems", vec![(SlotRole::Trace, line)], holder);
        let holder = layer(b, "fall");
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(LOOK.pale, 0.2)), 1.0)));
        dashed(b, line, [2.0, 5.0]);
        curve(b, "fall", vec![(SlotRole::Trace, line)], holder);
    }

    /// Either side's first repeat is its time, its second the feedback. They
    /// play the same time while they are linked, and take turns when they
    /// bounce.
    fn handles(self, b: &mut Builder<'_>, holder: NodeId) {
        let g = self.g;
        let stereo = format!("{NS}/{}", id::STEREO);
        let mode = |b: &mut Builder<'_>, name: &str, i: f64| shown_while(b, g, holder, name, Condition::any_of(stereo.clone(), &[i]));
        let both = mode(b, "both", 0.0);
        let linked = Condition::on(format!("{NS}/{}", id::LINK));
        let same = shown_while(b, g, both, "linked", linked.clone());
        let apart = shown_while(b, g, both, "apart", linked.negated());
        let bounces = [mode(b, "from the left", 1.0), mode(b, "from the right", 2.0)];
        // The time's holder, its side, whose time it is, and where the
        // repeat after it falls.
        for (parent, down, time, next) in [
            (both, false, "left", false),
            (same, true, "left", true),
            (apart, true, "right", true),
            (bounces[0], false, "left", true),
            (bounces[1], true, "left", false),
        ] {
            let place = |b: &mut Builder<'_>, down: bool| {
                let h = self.half * OVER;
                let mut half = draw::frame("handles", self.start, self.mid - h, self.wide, h);
                if down {
                    (half.transform.d, half.transform.ty) = (-1.0, self.mid + h);
                }
                b.add(parent, half)
            };
            let beats = format!("{NS}/beats_{time}");
            let half = place(b, down);
            self.time(b, half, &beats);
            let half = if next == down { half } else { place(b, next) };
            self.feedback(b, half, &beats);
        }
    }

    fn time(self, b: &mut Builder<'_>, half: NodeId, beats: &str) {
        let g = self.g;
        let side = g.on.pick(28.0, 44.0);
        let y = self.half * (OVER - 1.0);
        let grip = b.add(half, draw::frame("Time", 0.0, y - side / 2.0, side, side));
        let drawn = LOOK.handle(b, grip, g.on, side, "", LOOK.light);
        if let Some(n) = b.scene.node_mut(drawn.picked) {
            n.visible = false;
        }
        let mut across = HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 });
        across.scale = SPANS
            .iter()
            .enumerate()
            .map(|(i, span)| Share {
                when: Some(Condition::any_of(SHOWN, &[i as f64])),
                by: 1.0 / span,
            })
            .collect();
        let control = Control::new(ControlKind::Handle {
            x: Some(Binding::param(beats)),
            y: None,
            wheel: None,
            x_map: across,
            y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
        })
        .interacting(dragged(DragMode::XOnly));
        b.controls.insert(grip, control);
    }

    fn feedback(self, b: &mut Builder<'_>, half: NodeId, beats: &str) {
        let g = self.g;
        let side = g.on.pick(24.0, 44.0);
        let feedback = format!("{NS}/{}", id::FEEDBACK);
        let level = |db: f64| 100.0 * 10.0_f64.powf(db / 20.0);
        for (i, span) in SPANS.iter().enumerate() {
            let here = b.add(half, draw::frame(SPAN_NAMES[i], 0.0, 0.0, self.wide, self.half * OVER));
            let mut shown = Control::new(ControlKind::Readout);
            shown.show_if = Some(Condition::any_of(SHOWN, &[i as f64]));
            b.controls.insert(here, shown);
            let grip = b.add(here, draw::frame("Feedback", 0.0, 0.0, side, side));
            let (c, r) = (side / 2.0, g.on.pick(4.6, 7.0));
            b.add(grip, eclipse::soft_dot("halo", (c, c), r + 1.0, 2.0, LOOK.light, 0.45));
            b.add(grip, draw::circle("ring", c, c, r + 0.75, draw::solid(LOOK.pale)));
            b.add(grip, draw::circle("disc", c, c, r - 0.75, draw::solid(LOOK.ground.hole)));
            let mut control = Control::new(ControlKind::Handle {
                x: None,
                y: Some(Binding::param(feedback.clone())),
                wheel: Some(Binding::param(feedback.clone())),
                x_map: HandleAxis::new(Axis::Linear { min: 0.0, max: span / 2.0 }).after(&[beats], 0.0),
                y_map: HandleAxis::new(Axis::Log {
                    f_min: level(-DEEP),
                    f_max: level(DEEP * (OVER - 1.0)),
                }),
            })
            .interacting(Interact {
                wheel: vec![WheelRule {
                    chord: Chord::NONE,
                    target: ParamAddr::new(feedback.clone()),
                    step: 0.01,
                    when: None,
                }],
                ..dragged(DragMode::YOnly)
            });
            // Past the end of what is shown there is none.
            control.show_if = Some(
                Condition {
                    at_least: span / 2.0,
                    ..Condition::on(beats)
                }
                .negated(),
            );
            b.controls.insert(grip, control);
        }
    }
}

fn dragged(mode: DragMode) -> Interact {
    Interact {
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode,
            when: None,
        }],
        ..Interact::default()
    }
}

/// The filters' frequencies.
fn across() -> Axis {
    Axis::Log {
        f_min: filters::MIN_HZ,
        f_max: filters::MAX_HZ,
    }
}

/// What the filters' plot spans over and under 0 dB.
const LOUD: f64 = 35.0;
const QUIET: f64 = 62.0;

/// Shapes whose gain does something; a shelf stands at half of its own.
const GAINLESS: [f64; 4] = [0.0, 1.0, 5.0, 6.0];
const SHELVES: [f64; 2] = [3.0, 4.0];
const SLOPED: [f64; 3] = [0.0, 1.0, 5.0];
/// The shapes' drawings, by the EQ's.
const SHAPES: [(&str, usize); 7] = [
    ("Low cut", 3),
    ("High cut", 4),
    ("Bell", 0),
    ("Low shelf", 1),
    ("High shelf", 2),
    ("Band pass", 6),
    ("Notch", 5),
];

fn band(id: &str) -> String {
    format!("{NS}/{id}_{{n}}")
}

/// One trip round the loop through its filters, over what comes back; the
/// next trips fainter. Gives back the repeat of the filters' handles.
fn filter_pane(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) -> (NodeId, NodeId) {
    let g = deck.room;
    for n in 1..=filters::BANDS {
        for id in [
            id::FILTER_ON,
            id::FILTER_SHAPE,
            id::FILTER_FREQUENCY,
            id::FILTER_GAIN,
            id::FILTER_Q,
            id::FILTER_SLOPE,
            id::FILTER_PAN,
        ] {
            deck.own(&delay::numbered(id, n));
        }
    }
    let lane = Lane::new(g, g.pane);
    let holder = shown_while(b, g, root, "filters", Condition::on(PANE_SHOWN));
    let tall = g.bottom - g.head;
    let mut window = draw::frame("filters", 0.0, g.head, g.pane, tall);
    window.clips_content = true;
    let window = b.add(holder, window);
    b.add(
        window,
        draw::rect("ground", 0.0, 0.0, g.pane, tall, draw::solid(&at(LOOK.ground.floor, 0.5))),
    );
    let (left, w) = (8.0, g.pane - 16.0);
    let down = lane.foot - g.head + g.on.pick(14.0, 18.0);
    for (hz, name) in [
        (50.0, ""),
        (100.0, "100"),
        (200.0, ""),
        (500.0, ""),
        (1000.0, "1k"),
        (2000.0, ""),
        (5000.0, ""),
        (10_000.0, "10k"),
    ] {
        let x = left + across().to_unit(hz) * w;
        let line = hair(if name.is_empty() { 0.035 } else { 0.09 });
        b.add(window, draw::rect("line", x - 0.5, 0.0, 1.0, lane.foot - g.head, line));
        let t = set(g.on.pick(11.5, 12.5), 450.0, eclipse::DIM, TextAlign::Center);
        if !name.is_empty() {
            eclipse::text(b, window, "frequency", name, (x, down), 40.0, t);
        }
    }
    let per = (lane.foot - lane.top) / 62.0;
    let zero = lane.top - g.head + (lane.foot - lane.top) * 0.4;
    b.add(
        window,
        draw::rect("zero", 0.0, zero - 0.5, g.pane, 1.0, draw::solid(&at(eclipse::RIM, 0.2))),
    );

    // What comes back, as it sounds.
    let size = (w, tall - 20.0);
    let heard = b.add(window, draw::frame("spectrum", left, 20.0, size.0, size.1));
    let body = draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.3)), (1.0, &at(LOOK.light, 0.04))]);
    let area = eclipse::trace(b, heard, size, Some(body), None);
    let line = eclipse::trace(b, heard, size, None, Some((draw::solid(&at(LOOK.pale, 0.35)), 1.0)));
    let mut control = plot("spectrum", (-90.0, 0.0));
    control.to_edges = true;
    b.controls
        .insert(heard, control.slot(SlotRole::Area, area.0).slot(SlotRole::Trace, line.0));

    // Down past the window's foot, so no line runs along a floor.
    let low = (tall - zero) / per + 2.0;
    let size = (w, (LOUD + low) * per);
    let frame =
        |b: &mut Builder<'_>, name: &str, size: (f64, f64)| b.add(window, draw::frame(name, left, zero - LOUD * per, size.0, size.1));
    for (trip, alpha) in [(4.0, 0.16), (3.0, 0.26), (2.0, 0.42)] {
        let holder = frame(b, "after more trips", size);
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(LOOK.light, alpha)), 1.2)));
        b.controls
            .insert(holder, plot("loop_left", (-low / trip, LOUD / trip)).slot(SlotRole::Trace, line.0));
    }
    // The right's own, where the filters are apart.
    let holder = frame(b, "right", size);
    let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at(LOOK.pale, 0.6)), 1.4)));
    dashed(b, line, [5.0, 4.0]);
    b.controls
        .insert(holder, plot("loop_right", (-low, LOUD)).slot(SlotRole::Trace, line.0));
    let holder = frame(b, "one trip", size);
    let light = eclipse::lit_traces(b, holder, size, (4.5, 3.0, 0.85), 1.4, |alpha| draw::solid(&at(LOOK.light, alpha)));
    let core = eclipse::trace(b, holder, size, None, Some((draw::solid(eclipse::BRIGHT), 2.2)));
    let control = slotted(plot("loop_left", (-low, LOUD)), SlotRole::Trace, light.into_iter().chain([core]));
    b.controls.insert(holder, control);

    let size = (w, (LOUD + QUIET) * per);
    let plot = frame(b, "handles", size);
    let each = b.add(plot, draw::frame("filter {n}", 0.0, 0.0, size.0, size.1));
    b.controls.insert(
        each,
        Control::new(ControlKind::Repeat {
            first: 1,
            count: filters::BANDS as u32,
            used: Some(ParamAddr::new(band(id::FILTER_ON))),
        }),
    );
    let side = g.on.pick(26.0, 40.0);
    let grip = b.add(
        each,
        draw::frame("filter {n} handle", (w - side) / 2.0, (size.1 - side) / 2.0, side, side),
    );
    let drawn = LOOK.handle(b, grip, g.on, side, "{n}", LOOK.light);
    let gain = || Axis::Linear { min: -QUIET, max: LOUD };
    let mut up = HandleAxis::new(gain());
    up.scale = vec![Share {
        when: Some(Condition::any_of(band(id::FILTER_SHAPE), &SHELVES)),
        by: 0.5,
    }];
    let flat = DragRule {
        chord: Chord::NONE,
        mode: DragMode::XOnly,
        when: Some(Condition::any_of(band(id::FILTER_SHAPE), &GAINLESS)),
    };
    let control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(band(id::FILTER_FREQUENCY))),
        y: Some(Binding::param(band(id::FILTER_GAIN))),
        wheel: Some(Binding::param(band(id::FILTER_Q))),
        x_map: HandleAxis::new(across()),
        y_map: up,
    })
    .interacting(Interact {
        selectable: true,
        removable: true,
        drag: vec![flat],
        ..Interact::default()
    })
    .slot(SlotRole::Selected, drawn.picked.0);
    b.controls.insert(grip, control);

    let mut marquee = draw::stroked(draw::frame("marquee", 0.0, 0.0, 10.0, 10.0), &at(LOOK.pale, 0.6), 1.0);
    marquee.fills = vec![draw::solid(&at(LOOK.light, 0.12))];
    marquee.visible = false;
    let marquee = b.add(plot, marquee);
    let add = AddRule {
        repeat: each.0,
        x: Some(ParamAddr::new(band(id::FILTER_FREQUENCY))),
        y: Some(ParamAddr::new(band(id::FILTER_GAIN))),
        set: vec![
            Assign::new(band(id::FILTER_SHAPE), 2.0),
            Assign::new(band(id::FILTER_Q), filters::DEFAULT_Q),
            Assign::new(band(id::FILTER_PAN), 0.0),
        ],
        zones: Vec::new(),
    };
    let canvas = Control::new(ControlKind::Canvas {
        x: across(),
        y: gain(),
        add: Some(add),
    });
    b.controls.insert(plot, canvas.slot(SlotRole::Marquee, marquee.0));
    b.add(window, draw::rect("edge", g.pane - 1.0, 0.0, 1.0, tall, hair(0.16)));
    (each, grip)
}

/// Feed `name` over the frequencies, `low` to `high` dB.
fn plot(name: &str, (low, high): (f64, f64)) -> Control {
    Control::new(ControlKind::Plot {
        style: PlotStyle::Line,
        x: across(),
        y: PlotRange::linear(low, high),
    })
    .bound(Binding::stream(format!("{NS}/{name}")))
}

/// Opens and shuts the filters.
fn pane_switch(b: &mut Builder<'_>, g: Room, root: NodeId) {
    for open in [false, true] {
        let sign = if open { Icon::Left } else { Icon::Right };
        let place = (14.0, g.head + 14.0, g.on.pick(84.0, 100.0), g.on.pick(28.0, 34.0));
        let commands = sets(PANE_SHOWN, f64::from(u8::from(!open)));
        let made = menus::labelled(b, root, "Filter", sign, place, commands);
        let shown = Condition::on(PANE_SHOWN);
        only_while(b, made, if open { shown } else { shown.negated() });
    }
}

/// The machines as they are called here, and what each does to a repeat,
/// drawn (24 across).
const MACHINES: [(&str, &str); 14] = [
    ("Digital", "M3 18 V6 M9 18 V9.4 M15 18 V12.2 M21 18 V14.6"),
    ("Filtered", "M3 18 V7 M9 18 V11 M15 18 V14 M21 18 V16 M7 5 C15 5.4 18 7 21.4 11.6"),
    (
        "Tape",
        "M2.8 10.5 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0 M13.2 10.5 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0 M3 17.6 H21",
    ),
    ("Oil can", "M5 8 a7 2.4 0 1 0 14 0 a7 2.4 0 1 0 -14 0 M5 8 V16 a7 2.4 0 0 0 14 0 V8"),
    (
        "Bucket brigade",
        "M2.2 9 L3.2 16 H6.8 L7.8 9 M9.2 9 L10.2 16 H13.8 L14.8 9 M16.2 9 L17.2 16 H20.8 L21.8 9",
    ),
    ("Lo-fi", "M3 15 H6 V10 H9.5 V6 H13.5 V12 H17 V17 H21"),
    ("Pitch", "M3 17 H7.6 M9.4 12 H14 M15.8 7 H20.4"),
    ("Shimmer", "M4 17 h.01 M8 14.4 h.01 M12 11.8 h.01 M16 9.2 h.01 M20 6.6 h.01"),
    ("Multi-tap", "M3 18 V12 M7.5 18 V6 M12 18 V13.8 M16.5 18 V8.4 M21 18 V11.4"),
    (
        "Rhythmic",
        "M4 13.6 a1.6 1.6 0 1 0 0 -3.2 a1.6 1.6 0 1 0 0 3.2 M10 12 h.01 M14 12 h.01 M20 13.6 a1.6 1.6 0 1 0 0 -3.2 a1.6 1.6 0 1 0 0 3.2",
    ),
    (
        "Drum",
        "M6.8 12 a5.2 5.2 0 1 0 10.4 0 a5.2 5.2 0 1 0 -10.4 0 M6.5 8.7 L4.6 7.6 M13.7 5.8 L14.3 3.7 M18.4 12 H20.6 M13.7 18.2 L14.3 20.3",
    ),
    ("Reverse", "M3 18 V16 M9 18 V14 M15 18 V10.6 M21 18 V6"),
    ("Spectral", "M4 18 L8 6 M8 18 L12 6 M12 18 L16 6 M16 18 L20 6"),
    (
        "Diffuse",
        "M4 17 V6 M7 16.6 V7.8 M10 16.2 V9.4 M13 15.6 V10.8 M16 15 V12 M19 14.4 V13",
    ),
];

/// How the sides go: together, or in turns.
const BOUNCES: [(&str, &str); 3] = [
    (
        "Stereo",
        "M6 8.6 h.01 M6 15.4 h.01 M12 8.6 h.01 M12 15.4 h.01 M18 8.6 h.01 M18 15.4 h.01",
    ),
    ("Ping-pong L", "M5 8.6 h.01 M9.7 15.4 h.01 M14.4 8.6 h.01 M19 15.4 h.01"),
    ("Ping-pong R", "M5 15.4 h.01 M9.7 8.6 h.01 M14.4 15.4 h.01 M19 8.6 h.01"),
];

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let [left, right, middle, feedback, tone, side] = g.columns;
    let (sync, link) = (deck.own(id::TIME_SYNC), deck.own(id::LINK));
    let apart = shown_while(b, g, root, "apart", Condition::on(link.clone()).negated());
    let linked = shown_while(b, g, root, "linked", Condition::on(link));
    for (parent, name, x, side, idle) in [
        (apart, "Time L", left, 0, false),
        (linked, "Time", left, 0, false),
        (apart, "Time R", right, 1, false),
        (linked, "Time R", right, 0, true),
    ] {
        let (which, time, note) = SIDES[side];
        let place = ((x, g.row), g.big);
        let free = ValueFormat {
            decimals: None,
            short: true,
            ..number(0, false)
        };
        for (id, unit, format, noted) in [(time, "ms", free, false), (note, "note", ValueFormat::default(), true)] {
            let made = if idle {
                let knob = Knob {
                    form: Form::Cap,
                    address: &deck.own(id),
                    name,
                    unit,
                    at: place.0,
                    radius: place.1,
                    format,
                };
                LOOK.idle(b, parent, &knob)
            } else {
                deck.knob(b, parent, (id, name, unit), place, format)
            };
            let timed = Condition::on(sync.clone());
            only_while(b, made, if noted { timed } else { timed.negated() });
            if noted {
                length(b, made, g, &format!("{NS}/ms_{which}"));
            }
        }
    }
    deck.shoulder(b, root, (id::TIME_SYNC, "Sync"), 0);
    deck.shoulder(b, root, (id::LINK, "Link"), 1);

    let k = g.k;
    let w = 136.0 * k;
    let machines = MACHINES.map(|(_, d)| Icon::Drawn(d));
    let at = (middle - w / 2.0, g.row - 24.0 * k, w, 36.0 * k);
    deck.choice(
        b,
        root,
        (id::PROFILE, "Machine"),
        at,
        Face::Main,
        &MACHINES.map(|m| m.0),
        &machines,
        false,
    );
    let bounces = BOUNCES.map(|(_, d)| Icon::Drawn(d));
    let at = (middle - w / 2.0, g.row + 22.0 * k, w, 28.0 * k);
    deck.choice(
        b,
        root,
        (id::STEREO, "Sides"),
        at,
        Face::Soft,
        &BOUNCES.map(|m| m.0),
        &bounces,
        true,
    );

    deck.knob(b, root, (id::FEEDBACK, "Feedback", "%"), ((feedback, g.row), g.big), whole());
    deck.knob(b, root, (id::TONE, "Tone", "%"), ((tone, g.row), g.big), whole());
    let small = |y: f64| ((side + 8.0, g.row + y * k), 26.0 * k);
    deck.knob(b, root, (id::WIDTH, "Width", "%"), small(-14.0), whole());
    deck.knob(b, root, (id::MIX, "Mix", "%"), small(89.0), whole());
    for (column, named) in [
        (id::WOW, "Wow"),
        (id::FLUTTER, "Flutter"),
        (id::DRIVE, "Drive"),
        (id::DIFFUSION, "Diffusion"),
        (id::DUCK, "Duck"),
    ]
    .into_iter()
    .enumerate()
    {
        deck.beside(b, root, named, column, ValueFormat::decimals(0));
    }
}

/// How long the note of knob `made` is now, in the place of its unit.
fn length(b: &mut Builder<'_>, made: NodeId, g: Room, address: &str) {
    let unit = b.controls.get_mut(&made).and_then(|c| {
        let at = c.slots.iter().position(|s| s.role == SlotRole::Unit)?;
        Some(c.slots.remove(at).node)
    });
    if let Some(n) = unit.and_then(|id| b.scene.node_mut(NodeId(id))) {
        n.visible = false;
    }
    let (reach, r) = (g.big + 7.0, g.big);
    let holder = b.add(made, draw::frame("length", 0.0, reach + r * 0.42 - 9.0, reach * 2.0, 18.0));
    let small = set((r * 0.27).max(10.0), 450.0, eclipse::DIM, TextAlign::Center);
    let value = eclipse::text(b, holder, "value", "", (reach, 9.0), r * 2.0, small);
    let format = ValueFormat {
        unit: Some("ms".into()),
        ..ValueFormat::decimals(0)
    };
    let shown = Control::new(ControlKind::Readout).bound(Binding::param(address)).formatted(format);
    b.controls.insert(holder, shown.slot(SlotRole::Value, value.0));
}

/// The scale either way from the ground, what comes back alone, and all of
/// what comes out.
fn scales_and_meters(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let lane = Lane::new(g, 0.0);
    for db in [0.0, -12.0, -24.0, -36.0] {
        for way in [-1.0, 1.0] {
            let name = if db == 0.0 { "0".into() } else { format!("−{:.0}", -db) };
            let colour = if db == 0.0 { eclipse::TEXT } else { eclipse::SCALE };
            let t = eclipse::Type {
                track: eclipse::FIGURES,
                ..set(11.5, 450.0, colour, TextAlign::Right)
            };
            let y = lane.mid + way * lane.height(db);
            eclipse::text(b, root, "level", &name, (g.on.side(90.0), y), 40.0, t);
        }
    }
    let shown = eclipse::Span {
        floor: -60.0,
        zoom: None,
        cut: 0.0,
    };
    let (y, h) = (g.head + 22.0, g.bottom - g.head - 56.0);
    for (name, stream, x, own) in [("Delay", "wet", 73.0, true), ("Out", "out", 32.0, false)] {
        let (stream, x) = (format!("{NS}/{stream}"), g.on.side(x));
        for (channel, off) in [(0, 5.0), (1, 14.0)] {
            let at = (x + off, y, h);
            if own {
                LOOK.added(b, root, &stream, channel, at, &shown);
            } else {
                LOOK.level(b, root, &stream, channel, at, &shown);
            }
        }
        let colour = if own { LOOK.pale } else { eclipse::TEXT };
        eclipse::peak(b, root, &stream, (x + 9.0, g.head + 4.0), colour, false);
        let t = set(g.on.pick(10.5, 12.0), 450.0, eclipse::DIM, TextAlign::Center);
        eclipse::text(b, root, "meter", name, (x + 9.0, g.bottom - 13.0), 40.0, t);
    }
}

fn footer(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let (g, t) = (deck.room, deck.room.on.pick(1.0, 1.1));
    let bar = LOOK.footer(b, root, g.on);
    deck.foot_drawer(b, bar, "Taps", (DRAWER, 1.0), 14.0);
    deck.foot_word(b, bar, (id::FREEZE, "Freeze"), 80.0 * t);
    deck.foot_choice(b, bar, ("show", "Show"), (172.0 * t, 116.0 * t), &SPAN_NAMES);
    let changes = ["Bends in", "Keeps pitch"];
    deck.foot_choice(b, bar, (id::TIME_CHANGE, "New time"), (304.0 * t, 180.0 * t), &changes);
    let pitch = ValueFormat {
        sign: true,
        minus: true,
        ..ValueFormat::decimals(1)
    };
    deck.foot_value(b, bar, (id::PITCH, "Pitch"), (g.w - 352.0 * t, 118.0 * t), pitch);
    let cross = ValueFormat::decimals(0);
    deck.foot_value(b, bar, (id::CROSS, "Cross"), (g.w - 232.0 * t, 104.0 * t), cross);
    deck.foot_value(b, bar, (id::PAN, "Pan"), (g.w - 124.0 * t, 110.0 * t), balance());
}

/// The picked filter's own, in the place of the knobs.
fn picked_filter(b: &mut Builder<'_>, deck: &mut Deck<'_>, (each, grip): (NodeId, NodeId)) {
    let g = deck.room;
    let k = g.on.pick(1.0, 1.3);
    let (w, h) = (704.0, 138.0);
    // Dark from where the deck's largest knobs begin to glow.
    let top = g.deck + 7.0;
    let tall = g.bottom - top;
    let mut holder = draw::frame("filter", 0.0, top, g.right + 4.0, tall);
    let floor = |alpha: f64| at(LOOK.ground.floor, alpha);
    holder.fills = vec![draw::linear(
        180.0,
        &[(0.0, &floor(0.0)), (0.04, &floor(0.98)), (0.1, &floor(1.0)), (1.0, &floor(1.0))],
    )];
    let holder = b.add(deck.above.root, holder);
    menus::blocks(b, holder, (g.right + 4.0, tall));
    let inside = eclipse::enlarged(b, holder, (14.0, (tall - h * k) / 2.0 + g.on.pick(6.0, 8.0), w, h), k);
    let shell = LOOK.panel(b, inside, "shell", (w, h), 1.0).root;
    LOOK.power(b, shell, &band(id::FILTER_ON), (20.0, 14.0, 28.0, 26.0));
    let act = |b: &mut Builder<'_>, name: &str, sign: Icon, x: f64, command: Command| {
        menus::act(b, shell, name, sign, (x, 27.0), vec![command]);
    };
    act(b, "The filter before", Icon::Left, 65.0, Command::SelectBefore);
    act(b, "The filter after", Icon::Right, 109.0, Command::SelectNext);
    act(b, "Remove", Icon::Close, 674.0, Command::Remove);
    let t = set(14.0, 600.0, eclipse::WHITE, TextAlign::Center);
    eclipse::text(b, shell, "number", "{n}", (87.0, 27.0), 30.0, t);

    let shape = band(id::FILTER_SHAPE);
    let icons = SHAPES.map(|(_, eq)| Icon::Shape(eq));
    let rows = SHAPES.iter().enumerate().map(|(i, (name, eq))| {
        let row = Row::option(name, &shape, i as f64).with(Icon::Shape(*eq));
        if GAINLESS.contains(&(i as f64)) {
            row.also(sets(&band(id::FILTER_GAIN), 0.0))
        } else {
            row
        }
    });
    let list = LOOK.menu(b, deck.above, "shapes", 164.0, rows.collect(), Some(each));
    let place = (20.0, 49.0, 116.0, 32.0);
    LOOK.choice(b, shell, "Shape", &shape, place, Face::Raised, &icons, (list, &SHAPES.map(|s| s.0)));
    let slope = band(id::FILTER_SLOPE);
    let says = filters::SLOPES.map(|s| format!("{s} dB/oct"));
    let says = says.each_ref().map(String::as_str);
    let rows = says.iter().enumerate();
    let rows = rows.map(|(i, name)| Row::option(name, &slope, i as f64)).collect();
    let list = LOOK.menu(b, deck.above, "slopes", 130.0, rows, Some(each));
    let place = (20.0, 90.0, 116.0, 26.0);
    let (made, _) = LOOK.choice(b, shell, "Slope", &slope, place, Face::Soft, &[], (list, &says));
    only_while(b, made, Condition::any_of(shape.clone(), &SLOPED));

    let hz = ValueFormat {
        short: true,
        ..ValueFormat::default()
    };
    for (id, name, unit, at, radius, format) in [
        (id::FILTER_FREQUENCY, "Frequency", "Hz", (196.0, 59.0), 30.0, hz),
        (id::FILTER_GAIN, "Gain", "dB", (296.0, 56.0), 38.0, number(1, true)),
        (id::FILTER_Q, "Q", "", (396.0, 59.0), 30.0, number(2, false)),
        (id::FILTER_PAN, "Pan", "", (490.0, 59.0), 30.0, balance()),
    ] {
        let address = band(id);
        let knob = Knob {
            form: Form::Cap,
            address: &address,
            name,
            unit,
            at,
            radius,
            format,
        };
        let (made, _) = LOOK.knob(b, shell, &knob);
        if id == id::FILTER_GAIN {
            let without = Condition::any_of(shape.clone(), &GAINLESS);
            only_while(b, made, without.clone().negated());
            let idle = LOOK.idle(b, shell, &knob);
            only_while(b, idle, without);
        }
    }
    eclipse::divider(b, shell, (546.0, 12.0, h - 24.0));
    let joined = ["In a row", "Side by side", "L and R"];
    let place = (562.0, 49.0, 124.0, 32.0);
    deck.choice(b, shell, (id::FILTER_ROUTING, "Joined"), place, Face::Raised, &joined, &[], false);
    deck.word(b, shell, (id::FILTER_AUTO_MUTE, "Auto mute"), (584.0, 89.0, 80.0, 28.0));
    b.controls.insert(holder, follows(each, grip));
}

/// A panel for the picked item of `each`, where it is drawn.
fn follows(each: NodeId, grip: NodeId) -> Control {
    Control::new(ControlKind::Popover {
        anchor: Some(grip.0),
        placement: Placement::Pinned,
        gap: 0.0,
        show: Show::Active,
        context: Some(each.0),
    })
}

/// The taps' drawer: one trip round the loop, up to fifteen more repeats
/// placed along it, and the picked one's own beside it.
fn taps(b: &mut Builder<'_>, deck: &mut Deck<'_>) {
    const PAGE: (f64, f64) = (876.0, 304.0);
    let (x, y, w, h) = (26.0, 66.0, 560.0, 210.0);
    for n in 1..=delay::PLACED_TAPS {
        for id in [id::TAP_ON, id::TAP_TIME, id::TAP_LEVEL, id::TAP_PAN] {
            deck.own(&delay::numbered(id, n));
        }
    }
    let g = deck.room;
    let page = deck.drawer(b, "taps", (DRAWER, 1.0), PAGE);
    caption(b, page, "Taps along one trip", (30.0, 36.0));
    deck.word(b, page, (id::TAPS, "On"), (150.0, 23.0, 46.0, 26.0));
    caption(b, page, "Double click for a new one", (216.0, 36.0));

    let mut lane = eclipse::round(draw::frame("graph", x, y, w, h), 14.0);
    lane.fills = vec![draw::solid(&at(LOOK.ground.floor, 0.7))];
    lane.clips_content = true;
    let lane = b.add(page, lane);
    let plot = b.add(lane, draw::frame("taps", 14.0, 16.0, w - 28.0, h - 44.0));
    let size = (w - 28.0, h - 44.0);
    for i in 0..=16 {
        let at = f64::from(i) / 16.0;
        let strong = i % 4 == 0;
        let line = draw::rect(
            "line",
            14.0 + at * size.0 - 0.5,
            0.0,
            1.0,
            h - 28.0,
            hair(if strong { 0.13 } else { 0.05 }),
        );
        b.add(lane, line);
        if strong {
            let (name, align, x) = match i {
                0 => ("0", TextAlign::Left, 14.0),
                4 => ("¼", TextAlign::Center, 14.0 + at * size.0),
                8 => ("½", TextAlign::Center, 14.0 + at * size.0),
                12 => ("¾", TextAlign::Center, 14.0 + at * size.0),
                _ => ("Time", TextAlign::Right, 14.0 + size.0),
            };
            let t = set(10.5, 450.0, eclipse::DIM, align);
            eclipse::text(b, lane, "part", name, (x, h - 13.0), 40.0, t);
        }
    }
    b.add(lane, draw::rect("ground", 0.0, h - 28.0, w, 1.0, draw::solid(&at(LOOK.pale, 0.3))));
    let stems = b.add(plot, draw::frame("stems", 0.0, 0.0, size.0, size.1));
    let paint = draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.9)), (1.0, &at(LOOK.light, 0.3))]);
    let line = eclipse::trace(b, stems, size, None, Some((paint, 2.0)));
    let every = (1..=delay::PLACED_TAPS).flat_map(|n| {
        [("on", id::TAP_ON), ("time", id::TAP_TIME), ("level", id::TAP_LEVEL)]
            .map(|(name, id)| CurveInput::param(format!("{name}_{n}"), format!("{NS}/{}", delay::numbered(id, n))))
    });
    let shown = Control::new(ControlKind::Curve {
        provider: "delay.taps".into(),
        inputs: every.collect(),
        series: None,
        style: PlotStyle::Line,
        x: Axis::Linear { min: 0.0, max: 100.0 },
        y: PlotRange::linear(0.0, 100.0),
    });
    b.controls.insert(stems, shown.slot(SlotRole::Trace, line.0));
    let own = |id: &str| format!("{NS}/{id}_{{n}}");
    let each = b.add(plot, draw::frame("tap {n}", 0.0, 0.0, size.0, size.1));
    b.controls.insert(
        each,
        Control::new(ControlKind::Repeat {
            first: 1,
            count: delay::PLACED_TAPS as u32,
            used: Some(ParamAddr::new(own(id::TAP_ON))),
        }),
    );
    let side = g.on.pick(26.0, 36.0);
    let grip = b.add(
        each,
        draw::frame("tap {n} handle", (size.0 - side) / 2.0, (size.1 - side) / 2.0, side, side),
    );
    let drawn = LOOK.handle(b, grip, g.on, side, "{n}", LOOK.light);
    let whole = || Axis::Linear { min: 0.0, max: 100.0 };
    let control = Control::new(ControlKind::Handle {
        x: Some(Binding::param(own(id::TAP_TIME))),
        y: Some(Binding::param(own(id::TAP_LEVEL))),
        wheel: Some(Binding::param(own(id::TAP_PAN))),
        x_map: HandleAxis::new(whole()),
        y_map: HandleAxis::new(whole()),
    })
    .interacting(Interact {
        selectable: true,
        removable: true,
        ..Interact::default()
    });
    b.controls.insert(grip, control.slot(SlotRole::Selected, drawn.picked.0));
    let add = AddRule {
        repeat: each.0,
        x: Some(ParamAddr::new(own(id::TAP_TIME))),
        y: Some(ParamAddr::new(own(id::TAP_LEVEL))),
        set: vec![Assign::new(own(id::TAP_PAN), 0.0), Assign::new(format!("{NS}/{}", id::TAPS), 1.0)],
        zones: Vec::new(),
    };
    b.controls.insert(
        plot,
        Control::new(ControlKind::Canvas {
            x: whole(),
            y: whole(),
            add: Some(add),
        }),
    );

    // The repeat at the end of the trip, and the picked tap.
    let left = 612.0;
    caption(b, page, "The end of the trip", (left, 84.0));
    let percent = || number(0, false);
    deck.small(b, page, (id::MAIN_LEVEL, "Level"), ((left + 148.0, 88.0), 18.0), percent());
    deck.small(b, page, (id::MAIN_PAN, "Pan"), ((left + 208.0, 88.0), 18.0), balance());
    let quiet = set(12.5, 450.0, eclipse::DIM, TextAlign::Center);
    eclipse::text(b, page, "note", "Pick a tap to set it", (left + 118.0, 212.0), 240.0, quiet);

    let (k, pw, ph) = (g.drawers, 242.0, 140.0);
    let place = (14.0 + (left - 4.0) * k, g.head + 18.0 + 138.0 * k, pw * k, ph * k);
    let holder = b.add(deck.above.root, draw::frame("tap", place.0, place.1, place.2, place.3));
    let inside = eclipse::enlarged(b, holder, (0.0, 0.0, pw, ph), k);
    let mut shell = draw::frame("shell", 0.0, 0.0, pw, ph);
    shell.fills = vec![draw::linear(180.0, &[(0.0, "#202020"), (1.0, "#161616")])];
    let shell = b.add(inside, eclipse::round(shell, 14.0));
    menus::blocks(b, shell, (pw, ph));
    for (name, sign, x, command) in [
        ("The tap before", Icon::Left, 24.0, Command::SelectBefore),
        ("The tap after", Icon::Right, 72.0, Command::SelectNext),
        ("Remove", Icon::Close, pw - 22.0, Command::Remove),
    ] {
        menus::act(b, shell, name, sign, (x, 20.0), vec![command]);
    }
    let t = set(14.0, 600.0, eclipse::WHITE, TextAlign::Center);
    eclipse::text(b, shell, "number", "{n}", (48.0, 20.0), 30.0, t);
    for (id, name, unit, x, format) in [
        (id::TAP_TIME, "Time", "%", 44.0, number(1, false)),
        (id::TAP_LEVEL, "Level", "%", 121.0, percent()),
        (id::TAP_PAN, "Pan", "", 198.0, balance()),
    ] {
        let knob = Knob {
            form: Form::Cap,
            address: &own(id),
            name,
            unit,
            at: (x, 76.0),
            radius: 27.0,
            format,
        };
        LOOK.knob(b, shell, &knob);
    }
    let mut follows = follows(each, grip);
    follows.show_if = Some(Condition::any_of(DRAWER, &[1.0]));
    b.controls.insert(holder, follows);
}

/// The rest, behind the header's sign.
fn rest(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    const PAGE: (f64, f64) = (780.0, 180.0);
    deck.more(b, root, (DRAWER, 2.0));
    let page = deck.drawer(b, "more", (DRAWER, 2.0), PAGE);
    let places = ["In the loop", "After"];
    for (id, name, x) in [(id::DIFFUSION_PLACE, "Smear", 28.0), (id::PITCH_PLACE, "Pitch shift", 170.0)] {
        caption(b, page, name, (x + 4.0, 26.0));
        deck.choice(b, page, (id, name), (x, 38.0, 128.0, 32.0), Face::Raised, &places, &[], false);
    }
    for (id, name, x, w) in [
        (id::DUCK_LOOP, "Duck the loop", 316.0, 98.0),
        (id::UNITY_CENTER, "Full at centre", 418.0, 98.0),
        (id::INVERT_LEFT, "Invert L", 520.0, 64.0),
        (id::INVERT_RIGHT, "Invert R", 588.0, 64.0),
    ] {
        deck.word(b, page, (id, name), (x, 41.0, w, 26.0));
    }
    for (id, name, x) in [(id::BOOST, "Boost", 64.0), (id::DIFFUSION_SIZE, "Smear size", 148.0)] {
        deck.small(b, page, (id, name), ((x, 116.0), 19.0), whole());
    }
    menus::window_bar(b, page, (PAGE.0 - 26.0 - 136.0, 104.0, 136.0));
}
