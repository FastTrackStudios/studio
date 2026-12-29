//! The reverb in Eclipse: how long every frequency rings, as a line on an
//! axis of time, and under it the sound itself running off along that axis
//! and dying where the line says; the knobs below, and the EQ after it on
//! the same frequencies.

use frame::document::proto::{NodeId, Paint, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{
    AddRule, Assign, Axis, Binding, Chord, Command, Condition, Control, ControlKind, CurveInput, DragMode, DragRule, HandleAxis, Interact,
    ParamAddr, PlotRange, PlotStyle, Share, SlotRole,
};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use reverb::live::{FIRST_SHOWN, RIDGES, SHOWN_LABELS, SHOWN_S, SOONEST_S};
use reverb::profiles::PROFILES;
use reverb::{DECAY_BANDS, POST_EQ_BANDS, band_id, id};

use crate::eclipse::{self, Form, Knob, Screen, Theme, at, number, set};
use crate::eclipse_deck::{Deck, Room, caption, finish, follows, ground, hair, only_while, sets, shown_while, slotted, unit_reads, whole};
use crate::eclipse_menu::{self as menus, Above, Face, Family, Icon, Row};
use crate::kit::{NOTES, Sheet, contract};
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::PURPLE;

const NS: &str = "reverb";
const POWER: &str = "reverb/on";
const DRAWER: &str = "reverb/drawer";
/// The tail, or the EQ after it.
const PAGE: &str = "reverb/page";
const SHOWN: &str = "reverb/show";
/// The decay and the pre-delay as heights on the axis, and where a band
/// that changes nothing is: the panel's own (`effect_panel::tail`).
const RING: &str = "reverb/ring";
const WAIT: &str = "reverb/wait";

/// The reverb's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn reverb() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, reverb::parameters());
        let mut scene = plugin_faces::face::canvas("Reverb", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.reverb.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    let feeds = [
        ("out", "output"),
        ("wet", "wet"),
        ("spectrum", "spectrum_wet"),
        ("spectrum_in", "spectrum_input"),
        ("tail_past", "tail_past"),
    ];
    Pro {
        effect: "reverb",
        name: "Reverb",
        description: "Every part of the reverb: how long each frequency rings, with the sound dying away under it, the pre-delay, the space and its own controls, and the EQ after it.",
        schema: effect_schemas::REVERB_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::reverb()],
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

/// How a ridge is drawn: what it hides what is behind it with, its line,
/// and the light of that.
pub(crate) struct Ridge {
    pub hides: Paint,
    pub line: (Paint, f64),
    pub glow: Option<(Paint, f64)>,
}

/// The sound `k` ridges off, in `window`, which clips it at its sides and
/// foot: `w` wide, its axis `h` tall from `y` down. Its body's outline is
/// its line, so that each ridge is one shape with every reading; the rest
/// of the outline is past the window's edges.
pub(crate) fn ridge(b: &mut Builder<'_>, window: NodeId, (y, w, h): (f64, f64, f64), k: usize, look: Ridge) {
    const PAST: f64 = 4.0;
    let size = (w + 2.0 * PAST, h + PAST);
    let own = b.add(window, draw::frame("ridge", -PAST, y, size.0, size.1));
    let body = eclipse::trace(b, own, size, Some(look.hides), Some(look.line));
    let glow = look.glow.map(|glow| eclipse::trace(b, own, size, None, Some(glow)));
    let past = CurveInput::feed("tail_past", format!("{NS}/tail_past"));
    let hz = |x: f64| across().from_unit(x / w);
    let control = Control::new(ControlKind::Curve {
        provider: "reverb.tail".into(),
        inputs: vec![past],
        series: Some(format!("ridge_{k}")),
        style: PlotStyle::Area { baseline: -PAST / h },
        x: Axis::Log {
            f_min: hz(-PAST),
            f_max: hz(w + PAST),
        },
        y: PlotRange::linear(-PAST / h, 1.0),
    });
    b.controls
        .insert(own, slotted(control.slot(SlotRole::Area, body.0), SlotRole::Trace, glow));
}

/// How long each frequency rings, `show` (an input of that name) seconds
/// high. It reads no feed, so it isn't drawn again while the reverb plays.
pub(crate) fn ringing(show: CurveInput) -> Control {
    let told = CurveInput::param("told", format!("{NS}/told"));
    Control::new(ControlKind::Curve {
        provider: "reverb.ring".into(),
        inputs: vec![show, told],
        series: Some("ring".into()),
        style: PlotStyle::Area { baseline: 0.0 },
        x: across(),
        y: PlotRange::linear(0.0, 1.0),
    })
}

/// How long the tail rings altogether.
pub(crate) fn overall() -> Binding {
    Binding::param(format!("{NS}/rings_all"))
}

pub(crate) fn seconds() -> ValueFormat {
    ValueFormat {
        unit: Some("s".into()),
        ..ValueFormat::decimals(2)
    }
    .mark(reverb::live::FOR_EVER_S, "endless")
}

pub(crate) fn across() -> Axis {
    Axis::Log {
        f_min: 20.0,
        f_max: 20_000.0,
    }
}

/// What a space has of its own: the parameter, and what it does there. A
/// parameter its algorithm doesn't read isn't among them.
fn own(space: &str) -> &'static [(&'static str, &'static str)] {
    match space {
        "hall_concert" | "hall_cathedral" | "hall_arena" => &[(id::CHARACTER_A, "Reflections"), (id::CHARACTER_B, "Crossfeed")],
        "plate_progenitor" => &[(id::CHARACTER_A, "Bass cut")],
        "room_medium" => &[(id::CHARACTER_A, "Reflections"), (id::CHARACTER_B, "Tail width")],
        "room_chamber" => &[(id::CHARACTER_A, "Reflections")],
        "room_studio" => &[(id::CHARACTER_A, "Bass cut"), (id::CHARACTER_B, "Tail width")],
        "spring_classic" => &[(id::SPRINGS, "Springs"), (id::CHARACTER_A, "Tension")],
        "spring_vintage" => &[(id::SPRINGS, "Springs"), (id::CHARACTER_A, "Drive")],
        "cloud" => &[(id::CHARACTER_B, "Crossfeed")],
        "bloom" => &[
            (id::HARMONICS, "Harmonics"),
            (id::CHARACTER_A, "Stages"),
            (id::CHARACTER_B, "Tail width"),
        ],
        "swell" => &[(id::CHARACTER_A, "Speed"), (id::CHARACTER_B, "Release")],
        "velvet" => &[(id::CHARACTER_A, "Low cut")],
        "shimmer" => &[(id::SHIMMER_INTERVAL, "Interval"), (id::CHARACTER_A, "Amount")],
        "chorale" => &[(id::CHARACTER_A, "Choir"), (id::CHARACTER_B, "Vowel"), (id::SINGERS, "Singers")],
        "magneto" => &[(id::REGEN, "Regen"), (id::CHARACTER_A, "Saturation")],
        "nonlinear" => &[(id::CHARACTER_A, "Shape"), (id::CHOP, "Chop")],
        "reflections" => &[(id::CHARACTER_A, "Pattern")],
        _ => &[],
    }
}

/// How the value of one of [`own`] is written.
fn owned(of: &str) -> ValueFormat {
    match of {
        id::SHIMMER_INTERVAL => ValueFormat {
            sign: true,
            ..ValueFormat::decimals(0)
        },
        _ => ValueFormat::decimals(0),
    }
}

/// Those of [`PROFILES`] that hold `is`, as the space's values.
fn spaces(is: impl Fn(&reverb::profiles::Profile) -> bool) -> Vec<f64> {
    let all = PROFILES.iter().enumerate();
    all.filter(|(_, p)| is(p)).map(|(i, _)| i as f64).collect()
}

/// Where a space that has no loop is picked: nothing in it takes a decay.
fn loopless() -> Condition {
    Condition::any_of(format!("{NS}/{}", id::PROFILE), &spaces(|p| !p.decay_bands()))
}

/// Where the decay is a time, so it has a place on the axis.
fn timed() -> Condition {
    Condition::any_of(format!("{NS}/{}", id::PROFILE), &spaces(reverb::profiles::Profile::decay_is_a_time))
}

/// The controls that aren't the parameter as the contract has it.
fn mapped(sheet: &mut Sheet) {
    // Shares of one in the contract, % here.
    for (id, (low, high)) in [
        (id::WIDTH, (0.0, 200.0)),
        (id::DECAY_RATE_ALL, (reverb::MIN_DECAY_RATE * 100.0, reverb::MAX_DECAY_RATE * 100.0)),
    ] {
        let taper = contract(sheet, id).taper;
        let shown = Parameter::new(id, "", Unit::Other("%".into()), low, high, 100.0).with_taper(taper);
        sheet.map(id, id, shown, "@linear{slope 0.01, at 0}");
    }
    // Notes from the shortest to the longest: a knob turned up is later.
    let beats = |note: usize| effect_face::note_beats(note as f64);
    let mut order: Vec<usize> = (0..NOTES.len()).collect();
    order.sort_by(|a, b| beats(*a).total_cmp(&beats(*b)));
    let names: Vec<&str> = order.iter().map(|i| NOTES[*i]).collect();
    let values: Vec<String> = order.iter().map(ToString::to_string).collect();
    for id in [id::PREDELAY_NOTE, id::DECAY_NOTE, id::GATE_NOTE] {
        let first = contract(sheet, id).default;
        let shown = Parameter {
            default: order.iter().position(|i| *i as f64 == first).unwrap_or(0) as f64,
            ..Parameter::choice(ParameterId::name(id), "", &names)
        };
        sheet.map(id, id, shown, &format!("@table{{values ({})}}", values.join(" ")));
    }
    sheet.synced_view(
        "ms_wait",
        id::PREDELAY,
        (0.0, 24_000.0),
        (id::PREDELAY_SYNC, 1.0, id::PREDELAY_NOTE),
    );
}

/// The face's own controls: what is open and shown, and the places the panel
/// works out ([`RING`]).
fn locals(sheet: &mut Sheet) {
    sheet.local("drawer", "Drawer", &["Closed", "Space"]);
    sheet.local("page", "Page", &["Decay", "EQ"]);
    let show = Parameter {
        default: FIRST_SHOWN as f64,
        ..Parameter::choice(ParameterId::name("show"), "Show", &SHOWN_LABELS)
    };
    sheet.local_as("show", show);
    // Below its foot is a double click: the default.
    let place = |id: &str, name: &str| Parameter::new(id, name, Unit::Number { decimals: 3 }, -1.0, 2.0, -1.0);
    sheet.local_as("ring", place("ring", "Decay"));
    sheet.local_as("wait", place("wait", "Pre-delay"));
    let rings = |id: &str| Parameter::new(id, "Rings", Unit::Seconds, 0.0, reverb::live::FOR_EVER_S, 0.0);
    for n in 1..=DECAY_BANDS {
        sheet.local_as(&format!("rest_{n}"), place(&format!("rest_{n}"), "Band"));
        sheet.local_as(&format!("rings_{n}"), rings(&format!("rings_{n}")));
    }
    sheet.local_as("rings_all", rings("rings_all"));
    let told = Parameter::new("told", "Told", Unit::Number { decimals: 0 }, 0.0, 1000.0, 0.0);
    sheet.local_as("told", told);
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    mapped(sheet);
    locals(sheet);
    ground(b, LOOK, g, root);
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
    let field = Field::new(g);
    field.frequencies(b, root);
    let pages = [0.0, 1.0].map(|i| {
        let name = if i == 0.0 { "tail" } else { "after it" };
        shown_while(b, g, root, name, Condition::any_of(PAGE, &[i]))
    });
    let tail = field.tail(b, &mut deck, pages[0]);
    let after = field.after(b, &mut deck, pages[1]);
    deck.dark(b, root);
    field.names(b, root);
    tabs(b, g, root);
    controls(b, &mut deck, root);
    meters(b, g, root);

    LOOK.header(b, root, g.on, "Reverb", POWER);
    LOOK.window(b, root, g.on, "Reverb");
    footer(b, &mut deck, root);
    picked(b, &mut deck, tail, &DECAY);
    picked(b, &mut deck, after, &AFTER);
    space(b, &mut deck, root);
    finish(b, g, root, above);
}

/// The line `name` of either page.
fn tabs(b: &mut Builder<'_>, g: Room, root: NodeId) {
    const FIRST: f64 = 14.0;
    const BETWEEN: f64 = 5.0;
    let (size, h) = (g.on.pick(12.5, 14.0), g.on.pick(28.0, 34.0));
    let wide = |name: &str| 18.0 + eclipse::width(name, size);
    // What rings longer than is shown is drawn along the top: behind them.
    let all = wide("Decay") + BETWEEN + wide("EQ");
    let mut ground = eclipse::round(draw::frame("ground", FIRST, g.head + 12.0, all, h), h / 2.0);
    ground.fills = vec![draw::solid(&at("#17161a", 0.88))];
    b.add(root, ground);
    let mut x = FIRST;
    for (i, name) in ["Decay", "EQ"].into_iter().enumerate() {
        let w = wide(name);
        for open in [false, true] {
            let here = Condition::any_of(PAGE, &[i as f64]);
            let tab = LOOK.tab(b, root, name, (x, g.head + 12.0, w, h), (size, open), sets(PAGE, i as f64));
            only_while(b, tab, if open { here } else { here.negated() });
        }
        x += w + BETWEEN;
    }
}

/// Where both pages are drawn.
#[derive(Clone, Copy)]
struct Field {
    g: Room,
    w: f64,
    top: f64,
    foot: f64,
}

/// What the EQ's plot reaches either way, dB, and where its 0 is, of its
/// height.
const LOUD: f64 = 26.0;

/// One page's bands: their ids, and how many.
struct Bands {
    page: f64,
    name: &'static str,
    count: usize,
    on: &'static str,
    shape: &'static str,
    freq: &'static str,
    /// What its height is, and that knob's name.
    height: (&'static str, &'static str),
    q: &'static str,
    /// The shapes, as the EQ's drawings.
    shapes: &'static [(&'static str, usize)],
}

const DECAY: Bands = Bands {
    page: 0.0,
    name: "decay band",
    count: DECAY_BANDS,
    on: id::DECAY_ON,
    shape: id::DECAY_SHAPE,
    freq: id::DECAY_FREQ,
    height: (id::DECAY_RATE, "Rate"),
    q: id::DECAY_Q,
    shapes: &[("Bell", 0), ("Low shelf", 1), ("High shelf", 2)],
};
const AFTER: Bands = Bands {
    page: 1.0,
    name: "band",
    count: POST_EQ_BANDS,
    on: id::POST_ON,
    shape: id::POST_SHAPE,
    freq: id::POST_FREQ,
    height: (id::POST_GAIN, "Gain"),
    q: id::POST_Q,
    shapes: &[("Bell", 0), ("Low shelf", 1), ("High shelf", 2), ("Low cut", 3), ("High cut", 4)],
};
/// The cuts: they have a slope and no gain.
const CUTS: [f64; 2] = [3.0, 4.0];

fn of(id: &str) -> String {
    format!("{NS}/{id}_{{n}}")
}

fn y_of(seconds: f64, shown: f64) -> f64 {
    (seconds / SOONEST_S).ln() / (shown / SOONEST_S).ln()
}

impl Field {
    fn new(g: Room) -> Self {
        Self {
            g,
            w: g.right,
            top: g.head + g.on.pick(16.0, 20.0),
            foot: g.deck - g.on.pick(42.0, 50.0),
        }
    }

    fn tall(&self) -> f64 {
        self.foot - self.top
    }

    fn frequencies(self, b: &mut Builder<'_>, root: NodeId) {
        for hz in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0] {
            let strong = [100.0, 1000.0, 10_000.0].contains(&hz);
            let x = across().to_unit(hz) * self.w;
            let line = draw::rect(
                "line",
                x - 0.5,
                self.g.head,
                1.0,
                self.g.deck - 10.0 - self.g.head,
                hair(if strong { 0.1 } else { 0.05 }),
            );
            b.add(root, line);
        }
    }

    /// The frequencies' names, over the dark of the deck.
    fn names(self, b: &mut Builder<'_>, root: NodeId) {
        let t = set(self.g.on.pick(11.5, 12.5), 450.0, eclipse::SCALE, TextAlign::Center);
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
            let x = across().to_unit(hz) * self.w;
            eclipse::text(b, root, "frequency", name, (x, self.g.deck + self.g.on.pick(5.0, 4.0)), 40.0, t);
        }
    }

    /// One picture as large as the field, in `parent`.
    fn layer(self, b: &mut Builder<'_>, parent: NodeId, name: &str) -> NodeId {
        b.add(parent, draw::frame(name, 0.0, self.top, self.w, self.tall()))
    }

    /// The tail: its axis, the sound running off along it, how long each
    /// frequency rings, and what moves them. Gives back its bands' repeat.
    fn tail(self, b: &mut Builder<'_>, deck: &mut Deck<'_>, holder: NodeId) -> (NodeId, NodeId) {
        let g = self.g;
        let size = (self.w, self.tall());
        for (i, shown) in SHOWN_S.iter().enumerate() {
            self.times(b, holder, i, *shown);
        }
        let rings = || ringing(CurveInput::param("show", SHOWN));

        // Under the line it still rings.
        let ringing = self.layer(b, holder, "ringing");
        let body = draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.17)), (1.0, &at(LOOK.light, 0.1))]);
        let area = eclipse::trace(b, ringing, size, Some(body), None);
        b.controls.insert(ringing, rings().slot(SlotRole::Area, area.0));

        // The farthest first: each hides what is behind it.
        let mut window = draw::frame("sound", 0.0, self.top, size.0, size.1 + 1.0);
        window.clips_content = true;
        let window = b.add(holder, window);
        for k in (0..RIDGES).rev() {
            let near = 1.0 - k as f64 / RIDGES as f64;
            let look = Ridge {
                hides: draw::solid(&at("#15101c", 0.25 + 0.3 * near)),
                line: (draw::solid(&at(LOOK.pale, 0.12 + 0.68 * near * near)), 1.2),
                // Farther off it can't be told from the line.
                glow: (k < 4).then(|| (draw::solid(&at(LOOK.light, 0.16 - 0.04 * k as f64)), 4.0)),
            };
            ridge(b, window, (0.0, size.0, size.1), k, look);
        }

        // What goes in, on the ground.
        let deep = g.deck - 8.0 - self.foot;
        let heard = b.add(holder, draw::frame("going in", 0.0, self.foot, self.w, deep));
        let (body, edge) = eclipse::heard();
        let area = eclipse::trace(b, heard, (self.w, deep), Some(body), None);
        let trace = eclipse::trace(b, heard, (self.w, deep), None, Some((edge, 1.0)));
        b.controls.insert(
            heard,
            spectrum("spectrum_in").slot(SlotRole::Area, area.0).slot(SlotRole::Trace, trace.0),
        );
        let floor = draw::solid(&at(LOOK.pale, 0.2));
        b.add(holder, draw::rect("ground", 0.0, self.foot - 0.5, self.w, 1.0, floor));

        let ring = self.layer(b, holder, "how long it rings");
        let light = eclipse::lit_traces(b, ring, size, (6.0, 4.0, 0.9), 1.5, |alpha| draw::solid(&at(LOOK.light, alpha)));
        let core = eclipse::trace(b, ring, size, None, Some((draw::solid(eclipse::BRIGHT), 2.2)));
        let control = slotted(rings(), SlotRole::Trace, light.into_iter().chain([core]));
        b.controls.insert(ring, control);

        let plot = self.layer(b, holder, "handles");
        let bands = self.decay_bands(b, deck, plot);
        only_while(b, plot, loopless().negated());
        let t = set(g.on.pick(12.0, 13.0), 450.0, eclipse::DIM, TextAlign::Left);
        let note = shown_while(b, g, holder, "no bands", loopless());
        eclipse::text(
            b,
            note,
            "note",
            "This space rings as it is: it has no bands",
            (self.w * 0.18, g.head + g.on.pick(26.0, 29.0)),
            320.0,
            t,
        );
        self.place(b, holder, "Pre-delay", WAIT);
        let decay = self.place(b, holder, "Decay", RING);
        only_while(b, decay, timed());
        bands
    }

    /// The axis of time, `shown` seconds high.
    fn times(self, b: &mut Builder<'_>, holder: NodeId, i: usize, shown: f64) {
        let g = self.g;
        let here = shown_while(b, g, holder, SHOWN_LABELS[i], Condition::any_of(SHOWN, &[i as f64]));
        let t = eclipse::Type {
            track: eclipse::FIGURES,
            ..set(g.on.pick(11.5, 12.5), 450.0, eclipse::SCALE, TextAlign::Right)
        };
        let mut last = f64::INFINITY;
        for (s, name) in [
            (0.05, ".05"),
            (0.1, ".1"),
            (0.25, ".25"),
            (0.5, ".5"),
            (1.0, "1 s"),
            (2.0, "2 s"),
            (4.0, "4 s"),
            (8.0, "8 s"),
            (15.0, "15 s"),
            (30.0, "30 s"),
            (60.0, "1 m"),
            (120.0, "2 m"),
        ] {
            let y = self.foot - y_of(s, shown) * self.tall();
            if s > shown || last - y < 20.0 || y < self.top + 8.0 {
                continue;
            }
            last = y;
            b.add(here, draw::rect("line", 0.0, y - 0.5, self.w, 1.0, hair(0.05)));
            eclipse::text(b, here, "time", name, (g.on.side(90.0), y), 44.0, t);
        }
    }

    /// The handle at the axis's own end that moves `address` along it.
    /// Its name is a little over it: beside it are the line and its bands,
    /// or the ground.
    fn place(self, b: &mut Builder<'_>, holder: NodeId, name: &str, address: &str) -> NodeId {
        let g = self.g;
        let plot = self.layer(b, holder, name);
        let side = g.on.pick(28.0, 44.0);
        let grip = b.add(plot, draw::frame(name, self.w - side / 2.0 - 11.0, 0.0, side, side));
        let c = side / 2.0;
        let t = set(g.on.pick(11.0, 12.5), 450.0, eclipse::DIM, TextAlign::Right);
        let named = eclipse::width(name, g.on.pick(11.0, 12.5));
        eclipse::text(b, grip, "name", name, (c - 16.0, c - 13.0), named + 6.0, t);
        let mut reach = draw::rect("reach", c - 40.0, c - 0.5, 28.0, 1.0, draw::solid(&at(LOOK.pale, 0.4)));
        reach.name = "reach".into();
        b.add(grip, reach);
        let drawn = LOOK.handle(b, grip, g.on, side, "", LOOK.light);
        if let Some(n) = b.scene.node_mut(drawn.picked) {
            n.visible = false;
        }
        let whole = || HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 });
        let control = Control::new(ControlKind::Handle {
            x: None,
            y: Some(Binding::param(address)),
            wheel: None,
            x_map: whole(),
            y_map: whole(),
        })
        .interacting(Interact {
            drag: vec![DragRule {
                chord: Chord::NONE,
                mode: DragMode::YOnly,
                when: None,
            }],
            ..Interact::default()
        });
        b.controls.insert(grip, control);
        // Its control is the grip's: this only comes and goes.
        b.controls.insert(plot, Control::new(ControlKind::Readout));
        plot
    }

    fn decay_bands(self, b: &mut Builder<'_>, deck: &mut Deck<'_>, plot: NodeId) -> (NodeId, NodeId) {
        for band in 0..DECAY_BANDS {
            for id in [
                id::DECAY_ON,
                id::DECAY_SHAPE,
                id::DECAY_FREQ,
                id::DECAY_RATE,
                id::DECAY_Q,
                id::DECAY_NOTCH,
            ] {
                deck.own(&band_id(id, band));
            }
        }
        // A dB of rate is as high as the axis has it; a notch, whose rate is
        // the least there is, stands on the line.
        let share = |i: usize| 10.0_f64.ln() / 20.0 / (SHOWN_S[i] / SOONEST_S).ln();
        let notch = Share {
            when: Some(Condition::on(of(id::DECAY_NOTCH))),
            by: 1e-6,
        };
        let shares = (0..SHOWN_S.len()).map(|i| Share {
            when: Some(Condition::any_of(SHOWN, &[i as f64])),
            by: share(i),
        });
        let mut up = HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }).after(&["reverb/rest_{n}"], 0.0);
        up.scale = std::iter::once(notch).chain(shares).collect();
        let flat = Condition::on(of(id::DECAY_NOTCH));
        self.handles(b, plot, &DECAY, (up, flat), Axis::Linear { min: 0.0, max: 1.0 })
    }

    /// `bands`' handles in `plot`; `flat` while a band's height means
    /// nothing. Gives back the repeat and its handle.
    fn handles(
        self,
        b: &mut Builder<'_>,
        plot: NodeId,
        bands: &Bands,
        (up, flat): (HandleAxis, Condition),
        height: Axis,
    ) -> (NodeId, NodeId) {
        let g = self.g;
        let size = b.scene.node(plot).map_or((self.w, self.tall()), |n| (n.size.width, n.size.height));
        let each = b.add(plot, draw::frame(&format!("{} {{n}}", bands.name), 0.0, 0.0, size.0, size.1));
        b.controls.insert(
            each,
            Control::new(ControlKind::Repeat {
                first: 1,
                count: bands.count as u32,
                used: Some(ParamAddr::new(of(bands.on))),
            }),
        );
        let side = g.on.pick(26.0, 40.0);
        let grip = b.add(
            each,
            draw::frame(
                &format!("{} {{n}} handle", bands.name),
                (size.0 - side) / 2.0,
                (size.1 - side) / 2.0,
                side,
                side,
            ),
        );
        // One that changes nothing is there to be taken, no more: under half
        // a dB. (`flat`: a notch has no rate and a cut no gain, they always
        // do something.)
        let nothing = Condition::any_of(of(bands.height.0), &[0.0]);
        let drawn = eclipse::quiet(b, grip, nothing, flat.clone(), |b, holder| {
            LOOK.handle(b, holder, g.on, side, "{n}", LOOK.light)
        });
        let control = Control::new(ControlKind::Handle {
            x: Some(Binding::param(of(bands.freq))),
            y: Some(Binding::param(of(bands.height.0))),
            wheel: Some(Binding::param(of(bands.q))),
            x_map: HandleAxis::new(across()),
            y_map: up,
        })
        .interacting(Interact {
            selectable: true,
            removable: true,
            drag: vec![DragRule {
                chord: Chord::NONE,
                mode: DragMode::XOnly,
                when: Some(flat),
            }],
            ..Interact::default()
        });
        b.controls.insert(grip, control.slot(SlotRole::Selected, drawn.picked.0));
        // On an axis of time the height of a new one isn't its rate: it
        // starts on the line.
        let gain = bands.page == 1.0;
        let mut set = vec![Assign::new(of(bands.shape), 0.0), Assign::new(of(bands.q), 0.707)];
        if !gain {
            set.push(Assign::new(of(bands.height.0), 0.0));
        }
        let add = AddRule {
            repeat: each.0,
            x: Some(ParamAddr::new(of(bands.freq))),
            y: gain.then(|| ParamAddr::new(of(bands.height.0))),
            set,
            zones: Vec::new(),
        };
        let canvas = Control::new(ControlKind::Canvas {
            x: across(),
            y: height,
            add: Some(add),
        });
        b.controls.insert(plot, canvas);
        (each, grip)
    }

    /// The EQ after the tail, over what comes out of it.
    fn after(self, b: &mut Builder<'_>, deck: &mut Deck<'_>, holder: NodeId) -> (NodeId, NodeId) {
        let g = self.g;
        // 0 dB in the middle of what is seen of it, and down past the
        // window's foot, so no line runs along a floor.
        let per = (g.deck - 14.0 - self.top) / (2.0 * LOUD);
        let zero = self.top + LOUD * per;
        for db in [18.0, 12.0, 6.0, 0.0, -6.0, -12.0, -18.0] {
            let y = zero - db * per;
            let line = if db == 0.0 {
                draw::solid(&at(eclipse::RIM, 0.24))
            } else {
                hair(0.05)
            };
            b.add(holder, draw::rect("line", 0.0, y - 0.5, self.w, 1.0, line));
            let name = match db {
                0.0 => "0".into(),
                db if db > 0.0 => format!("+{db:.0}"),
                db => format!("−{:.0}", -db),
            };
            let t = eclipse::Type {
                track: eclipse::FIGURES,
                ..set(
                    g.on.pick(11.5, 12.5),
                    450.0,
                    if db == 0.0 { eclipse::TEXT } else { eclipse::SCALE },
                    TextAlign::Right,
                )
            };
            eclipse::text(b, holder, "gain", &name, (g.on.side(90.0), y), 44.0, t);
        }
        let tall = g.bottom - g.head;
        let mut window = draw::frame("window", 0.0, g.head, self.w + 1.0, tall);
        window.clips_content = true;
        let window = b.add(holder, window);
        let size = (self.w, tall - 60.0);
        let heard = b.add(window, draw::frame("spectrum", 0.0, 60.0, size.0, size.1));
        let body = draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.34)), (1.0, &at(LOOK.light, 0.05))]);
        let area = eclipse::trace(b, heard, size, Some(body), None);
        let edge = eclipse::trace(b, heard, size, None, Some((draw::solid(&at(LOOK.pale, 0.35)), 1.0)));
        b.controls.insert(
            heard,
            spectrum("spectrum").slot(SlotRole::Area, area.0).slot(SlotRole::Trace, edge.0),
        );

        let slopes: Vec<String> = reverb::POST_SLOPES_DB.iter().map(ToString::to_string).collect();
        let slopes = format!("@lookup{{values ({})}}", slopes.join(" "));
        let mut inputs = Vec::new();
        for band in 0..POST_EQ_BANDS {
            let n = band + 1;
            for (input, id) in [
                ("shape", id::POST_SHAPE),
                ("freq", id::POST_FREQ),
                ("gain", id::POST_GAIN),
                ("q", id::POST_Q),
                ("on", id::POST_ON),
            ] {
                inputs.push(CurveInput::param(format!("b{n}_{input}"), deck.own(&band_id(id, band))));
            }
            deck.own(&band_id(id::POST_PLACE, band));
            deck.own(&band_id(id::POST_SLOPE, band));
            let slope = deck
                .sheet
                .view(&format!("slope_{n}"), &band_id(id::POST_SLOPE, band), &slopes, (6.0, 96.0));
            inputs.push(CurveInput::param(format!("b{n}_slope"), slope));
        }
        let low = (tall - (zero - g.head)) / per + 2.0;
        let size = (self.w, (LOUD + low) * per);
        let place = zero - g.head - LOUD * per;
        let sum = b.add(window, draw::frame("response", 0.0, place, size.0, size.1));
        let light = eclipse::lit_traces(b, sum, size, (6.0, 4.0, 0.9), 1.5, |alpha| draw::solid(&at(LOOK.light, alpha)));
        let core = eclipse::trace(b, sum, size, None, Some((draw::solid(eclipse::BRIGHT), 2.2)));
        let control = Control::new(ControlKind::Curve {
            provider: "eq.response".into(),
            inputs,
            series: Some("sum".into()),
            style: PlotStyle::Line,
            x: across(),
            y: PlotRange::linear(-low, LOUD),
        });
        b.controls
            .insert(sum, slotted(control, SlotRole::Trace, light.into_iter().chain([core])));

        let plot = b.add(window, draw::frame("handles", 0.0, place, self.w, 2.0 * LOUD * per));
        let axis = || Axis::Linear { min: -LOUD, max: LOUD };
        let mut up = HandleAxis::new(axis());
        // A cut stands on 0 dB whatever its gain.
        up.scale = vec![Share {
            when: Some(Condition::any_of(of(id::POST_SHAPE), &CUTS)),
            by: 1e-6,
        }];
        let flat = Condition::any_of(of(id::POST_SHAPE), &CUTS);
        self.handles(b, plot, &AFTER, (up, flat), axis())
    }
}

/// Feed `name` over the frequencies.
fn spectrum(name: &str) -> Control {
    let mut control = Control::new(ControlKind::Plot {
        style: PlotStyle::Line,
        x: across(),
        y: PlotRange::linear(-90.0, 0.0),
    })
    .bound(Binding::stream(format!("{NS}/{name}")));
    control.to_edges = true;
    control
}

/// The spaces in the menu's columns, with what each is, drawn (24 across).
const MENU: [&[(&str, &[(&str, &str)])]; 4] = [
    &[
        (
            "Hall",
            &[
                ("hall_concert", "M5 18 V12 a7 7 0 0 1 14 0 V18 M9 15 a3 3 0 0 1 6 0"),
                ("hall_cathedral", "M6 18 V11 Q7 7 12 4.5 Q17 7 18 11 V18 M12 18 V10"),
                (
                    "hall_arena",
                    "M3 13 a9 5 0 1 0 18 0 a9 5 0 1 0 -18 0 M8 13 a4 2 0 1 0 8 0 a4 2 0 1 0 -8 0",
                ),
            ],
        ),
        (
            "Room",
            &[
                ("room_medium", "M5 8 L12 5 L19 8 V16 L12 19 L5 16 Z M5 8 L12 11 L19 8 M12 11 V19"),
                (
                    "room_chamber",
                    "M5 6.5 H19 V17.5 H5 Z M5 6.5 L9 10 H15 L19 6.5 M9 10 V17.5 M15 10 V17.5",
                ),
                ("room_studio", "M6 6 H18 V18 H6 Z M12 12 h.01"),
            ],
        ),
    ],
    &[
        (
            "Plate",
            &[
                ("plate_classic", "M4 16 L8 7 H20 L16 16 Z"),
                (
                    "plate_224",
                    "M7.8 8 h.01 M11.8 8 h.01 M15.8 8 h.01 M19.8 8 h.01 M6.4 12 h.01 M10.4 12 h.01 M14.4 12 h.01 M18.4 12 h.01 M5 16 h.01 M9 16 h.01 M13 16 h.01 M17 16 h.01",
                ),
                ("plate_progenitor", "M4 14 L7 6 H20 L17 14 Z M4 18 H17"),
            ],
        ),
        (
            "Spring",
            &[
                (
                    "spring_classic",
                    "M3.6 12 a2.4 5.4 0 1 0 4.8 0 a2.4 5.4 0 1 0 -4.8 0 M7.6 12 a2.4 5.4 0 1 0 4.8 0 a2.4 5.4 0 1 0 -4.8 0 M11.6 12 a2.4 5.4 0 1 0 4.8 0 a2.4 5.4 0 1 0 -4.8 0 M15.6 12 a2.4 5.4 0 1 0 4.8 0 a2.4 5.4 0 1 0 -4.8 0",
                ),
                (
                    "spring_vintage",
                    "M3 8.6 L4.5 6.2 L7.5 11 L10.5 6.2 L13.5 11 L16.5 6.2 L19.5 11 L21 8.6 M3 15.4 L4.5 13 L7.5 17.8 L10.5 13 L13.5 17.8 L16.5 13 L19.5 17.8 L21 15.4",
                ),
            ],
        ),
        (
            "Recorded",
            &[(
                "ir",
                "M4 5 V19 M6.6 7 V17 M9.2 8.5 V15.5 M11.8 9.6 V14.4 M14.4 10.5 V13.5 M17 11 V13 M19.6 11.4 V12.6",
            )],
        ),
    ],
    &[
        (
            "Ambient",
            &[
                (
                    "cloud",
                    "M8 17.6 a3.7 3.7 0 0 1 -.8 -7.2 a4.6 4.6 0 0 1 8.6 -1.6 a4.4 4.4 0 1 1 1.4 8.8 Z",
                ),
                (
                    "bloom",
                    "M9.2 16.8 a3 3 0 0 1 5.6 0 M6.2 15.6 a6.2 6.2 0 0 1 11.6 0 M3.2 14.4 a9.4 9.4 0 0 1 17.6 0 M12 17.6 h.01",
                ),
                ("swell", "M21 6 L3 12 L21 18"),
                (
                    "velvet",
                    "M4.6 9 h.01 M6.4 15.4 h.01 M8.4 7.4 h.01 M9.6 12.6 h.01 M11.4 17 h.01 M12.6 9.2 h.01 M14.6 13.8 h.01 M15.8 6.6 h.01 M17.2 16.4 h.01 M18.4 10.6 h.01 M20 13.4 h.01",
                ),
            ],
        ),
        (
            "Random",
            &[("random", "M4 13 L7 8 M8 16 L11 14 M12 9 L15 11.4 M16 16.4 L19 12 M17.4 7 L20.4 8.4")],
        ),
    ],
    &[(
        "Special",
        &[
            ("shimmer", "M4 17 h.01 M8 14.4 h.01 M12 11.8 h.01 M16 9.2 h.01 M20 6.6 h.01"),
            (
                "chorale",
                "M4 9 a2 2 0 1 0 4 0 a2 2 0 1 0 -4 0 M10 9 a2 2 0 1 0 4 0 a2 2 0 1 0 -4 0 M16 9 a2 2 0 1 0 4 0 a2 2 0 1 0 -4 0 M3 18 a3 3 0 0 1 6 0 M9 18 a3 3 0 0 1 6 0 M15 18 a3 3 0 0 1 6 0",
            ),
            (
                "magneto",
                "M2.8 10.5 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0 M13.2 10.5 a4 4 0 1 0 8 0 a4 4 0 1 0 -8 0 M6.8 10.5 h.01 M17.2 10.5 h.01 M3 17.6 H21",
            ),
            ("nonlinear", "M3 18 H6 V7 L17 9 V18 H21"),
            ("reflections", "M3 7 L8 17 L13 7 L17 15 L21 10"),
            (
                "freeverb",
                "M4 17 V6 M7.2 17 V7.2 M10.4 17 V8.4 M13.6 17 V9.6 M16.8 17 V10.8 M20 17 V12",
            ),
        ],
    )],
];

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let [wait, decay, middle, size, damping, side] = g.columns;
    let (sync, mode) = (deck.own(id::PREDELAY_SYNC), deck.own(id::DECAY_MODE));
    let free = ValueFormat {
        short: true,
        ..number(0, false)
    };
    let place = ((wait, g.row), g.big);
    let made = deck.knob(b, root, (id::PREDELAY, "Pre-delay", "ms"), place, free);
    only_while(b, made, Condition::on(sync.clone()).negated());
    let made = deck.knob(b, root, (id::PREDELAY_NOTE, "Pre-delay", "note"), place, ValueFormat::default());
    only_while(b, made, Condition::on(sync));
    let ms = ValueFormat {
        unit: Some("ms".into()),
        ..ValueFormat::decimals(0)
    };
    unit_reads(b, made, g, Binding::param(format!("{NS}/ms_wait")), ms);
    deck.shoulder(b, root, (id::PREDELAY_SYNC, "Sync"), 0);

    // A share of what the space can, a time or a note; whichever, how long
    // that rings.
    let place = ((decay, g.row), g.big);
    for (i, (id, unit, format)) in [
        (id::DECAY, "%", whole()),
        (id::DECAY_TIME, "s", number(2, false)),
        (id::DECAY_NOTE, "note", ValueFormat::default()),
    ]
    .into_iter()
    .enumerate()
    {
        let made = deck.knob(b, root, (id, "Decay", unit), place, format);
        only_while(b, made, Condition::any_of(mode.clone(), &[i as f64]));
        if i != 1 {
            unit_reads(b, made, g, overall(), seconds());
        }
    }
    let shoulder = (g.columns[1] + g.big * 0.72 + 2.0, g.row - g.big - g.on.pick(4.0, 7.0));
    let at = (shoulder.0, shoulder.1, 58.0 * g.on.pick(1.0, 1.15), 20.0 * g.on.pick(1.0, 1.3));
    deck.choice(
        b,
        root,
        (id::DECAY_MODE, "Decay as"),
        at,
        Face::Soft,
        &["%", "Time", "Note"],
        &[],
        false,
    );

    let k = g.k;
    let w = 146.0 * k;
    the_space(b, deck, root, (middle - w / 2.0, g.row - 24.0 * k, w, 36.0 * k));
    // The first of what it has of its own, under it.
    let bar = b.add(root, draw::frame("its own", middle - w / 2.0, g.row + 17.0 * k, w, g.on.foot));
    for list in lists() {
        let [(first, name), ..] = list.controls else { continue };
        let address = deck.own(first);
        let wide = 18.0 + eclipse::width(name, g.on.pick(12.0, 13.5)) + g.on.pick(48.0, 54.0);
        let made = eclipse::footer_item(b, bar, g.on, name, &address, ((w - wide) / 2.0, wide), None, Some(owned(first)));
        only_while(b, made, list.picked());
    }

    deck.knob(b, root, (id::SIZE, "Size", "%"), ((size, g.row), g.big), whole());
    deck.knob(b, root, (id::DAMPING, "Damping", "%"), ((damping, g.row), g.big), whole());
    let small = |y: f64| ((side + 8.0, g.row + y * k), 26.0 * k);
    deck.knob(b, root, (id::WIDTH, "Width", "%"), small(-14.0), whole());
    deck.knob(b, root, (id::MIX, "Mix", "%"), small(89.0), whole());
    let times = ValueFormat {
        unit: Some("×".into()),
        ..ValueFormat::decimals(2)
    };
    for (column, (id, name, format)) in [
        (id::MODULATION, "Movement", whole()),
        (id::DECAY_RATE_ALL, "Rate", ValueFormat::decimals(0)),
        (id::DIFFUSION, "Diffusion", ValueFormat::decimals(0)),
        (id::BASS, "Bass", times),
        (id::TONE, "Tone", ValueFormat::decimals(0)),
    ]
    .into_iter()
    .enumerate()
    {
        let format = if column == 0 { ValueFormat::decimals(0) } else { format };
        deck.beside(b, root, (id, name), column, format);
    }
}

/// Which space it is, its menu in the families' columns.
fn the_space(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId, place: (f64, f64, f64, f64)) {
    let address = deck.own(id::PROFILE);
    let row = |(space, lines): &(&str, &'static str)| {
        let i = PROFILES.iter().position(|p| p.id == *space).expect("a space");
        Row::option(PROFILES[i].name, &address, i as f64).with(Icon::Drawn(lines))
    };
    let columns = MENU.map(|column| {
        let families = column.iter().map(|(name, spaces)| Family {
            name,
            rows: spaces.iter().map(row).collect(),
        });
        families.collect()
    });
    let list = LOOK.menu_in_columns(b, deck.above, "Spaces", 166.0, columns.into());
    let names: Vec<&str> = PROFILES.iter().map(|p| p.name).collect();
    LOOK.choice(b, root, "Space", &address, place, Face::Main, &[], (list, &names));
}

/// Spaces that have the same of their own.
struct List {
    controls: &'static [(&'static str, &'static str)],
    spaces: Vec<f64>,
}

impl List {
    fn picked(&self) -> Condition {
        Condition::any_of(format!("{NS}/{}", id::PROFILE), &self.spaces)
    }
}

fn lists() -> Vec<List> {
    let mut out: Vec<List> = Vec::new();
    for (i, space) in PROFILES.iter().enumerate() {
        let controls = own(space.id);
        match out.iter_mut().find(|l| l.controls == controls) {
            Some(list) => list.spaces.push(i as f64),
            None => out.push(List {
                controls,
                spaces: vec![i as f64],
            }),
        }
    }
    out
}

/// What the reverb alone is, and all of what comes out.
fn meters(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let shown = eclipse::Span {
        floor: -60.0,
        zoom: None,
        cut: 0.0,
    };
    let (y, h) = (g.head + 22.0, g.bottom - g.head - 56.0);
    for (name, stream, x, own) in [("Reverb", "wet", 73.0, true), ("Out", "out", 32.0, false)] {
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
        eclipse::text(b, root, "meter", name, (x + 9.0, g.bottom - 13.0), 44.0, t);
    }
}

fn footer(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let (g, t) = (deck.room, deck.room.on.pick(1.0, 1.1));
    let bar = LOOK.footer(b, root, g.on);
    deck.foot_word(b, bar, (id::FREEZE, "Freeze"), 14.0);
    deck.foot_word(b, bar, (id::GATE, "Gate"), 85.0 * t);
    // How long it stays open is there while it is on.
    let (gate, sync) = (deck.address(id::GATE), deck.address(id::GATE_SYNC));
    let gated = b.add(bar, draw::frame("gated", 0.0, 0.0, g.w, g.on.foot));
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(Condition::on(gate));
    b.controls.insert(gated, shown);
    for (id, noted) in [(id::GATE_HOLD, false), (id::GATE_NOTE, true)] {
        let made = deck.foot_value(b, gated, (id, "Hold"), (142.0 * t, 112.0 * t), ValueFormat::decimals(0));
        let timed = Condition::on(sync.clone());
        only_while(b, made, if noted { timed } else { timed.negated() });
    }
    deck.foot_word(b, gated, (id::GATE_SYNC, "Sync"), 262.0 * t);
    deck.foot_choice(b, bar, ("show", "Show"), (330.0 * t, 104.0 * t), &SHOWN_LABELS);
    let cut = ValueFormat::decimals(0);
    deck.foot_value(b, bar, (id::DUCK, "Duck"), (g.w - 272.0 * t, 104.0 * t), cut);
    let level = ValueFormat {
        sign: true,
        minus: true,
        ..ValueFormat::decimals(1)
    };
    deck.foot_value(b, bar, (id::WET_GAIN, "Level"), (g.w - 150.0 * t, 124.0 * t), level);
}

/// The picked band's own, in the place of the knobs.
fn picked(b: &mut Builder<'_>, deck: &mut Deck<'_>, (each, grip): (NodeId, NodeId), bands: &Bands) {
    const W: f64 = 704.0;
    let (holder, shell) = deck.picked(b, bands.name, (W, 138.0));
    LOOK.power(b, shell, &of(bands.on), (20.0, 14.0, 28.0, 26.0));
    let act = |b: &mut Builder<'_>, name: &str, sign: Icon, x: f64, command: Command| {
        menus::act(b, shell, name, sign, (x, 27.0), vec![command]);
    };
    act(b, "The band before", Icon::Left, 65.0, Command::SelectBefore);
    act(b, "The band after", Icon::Right, 109.0, Command::SelectNext);
    act(b, "Remove", Icon::Close, W - 30.0, Command::Remove);
    let t = set(14.0, 600.0, eclipse::WHITE, TextAlign::Center);
    eclipse::text(b, shell, "number", "{n}", (87.0, 27.0), 30.0, t);

    let shape = of(bands.shape);
    let icons: Vec<Icon> = bands.shapes.iter().map(|(_, eq)| Icon::Shape(*eq)).collect();
    let names: Vec<&str> = bands.shapes.iter().map(|s| s.0).collect();
    let rows = names.iter().zip(&icons).enumerate();
    let rows = rows.map(|(i, (name, icon))| Row::option(name, &shape, i as f64).with(*icon));
    let list = LOOK.menu(b, deck.above, &format!("{} shapes", bands.name), 164.0, rows.collect(), Some(each));
    LOOK.choice(
        b,
        shell,
        "Shape",
        &shape,
        (20.0, 49.0, 124.0, 32.0),
        Face::Raised,
        &icons,
        (list, &names),
    );
    let tail = bands.page == 0.0;
    let without = if tail {
        LOOK.word(b, shell, "Notch", &of(id::DECAY_NOTCH), (50.0, 89.0, 62.0, 28.0));
        Condition::on(of(id::DECAY_NOTCH))
    } else {
        let slope = of(id::POST_SLOPE);
        let says: Vec<String> = reverb::POST_SLOPES_DB.iter().map(|s| format!("{s} dB/oct")).collect();
        let says: Vec<&str> = says.iter().map(String::as_str).collect();
        let rows = says.iter().enumerate();
        let rows = rows.map(|(i, name)| Row::option(name, &slope, i as f64)).collect();
        let list = LOOK.menu(b, deck.above, "slopes", 130.0, rows, Some(each));
        let place = (20.0, 90.0, 124.0, 26.0);
        let (made, _) = LOOK.choice(b, shell, "Slope", &slope, place, Face::Soft, &[], (list, &says));
        let cut = Condition::any_of(shape, &CUTS);
        only_while(b, made, cut.clone());
        cut
    };

    let hz = ValueFormat {
        short: true,
        ..ValueFormat::default()
    };
    let (height, called) = bands.height;
    for (id, name, unit, at, radius, format) in [
        (bands.freq, "Frequency", "Hz", (218.0, 59.0), 30.0, hz),
        (height, called, "dB", (322.0, 56.0), 38.0, number(1, true)),
        (bands.q, "Q", "", (426.0, 59.0), 30.0, number(2, false)),
    ] {
        let address = of(id);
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
        if id == height {
            only_while(b, made, without.clone().negated());
            let idle = LOOK.idle(b, shell, &knob);
            only_while(b, idle, without.clone());
        }
    }
    eclipse::divider(b, shell, (486.0, 12.0, 114.0));
    if tail {
        let holder = b.add(shell, draw::frame("rings", 500.0, 44.0, 190.0, 30.0));
        let large = set(19.0, 600.0, eclipse::WHITE, TextAlign::Center);
        let value = eclipse::text(b, holder, "value", "", (95.0, 15.0), 180.0, large);
        let format = ValueFormat {
            unit: Some("s".into()),
            ..ValueFormat::decimals(2)
        };
        let rings = Control::new(ControlKind::Readout)
            .bound(Binding::param("reverb/rings_{n}"))
            .formatted(format);
        b.controls.insert(holder, rings.slot(SlotRole::Value, value.0));
        let quiet = set(12.0, 450.0, eclipse::DIM, TextAlign::Center);
        eclipse::text(b, shell, "note", "is how long it rings here", (595.0, 86.0), 190.0, quiet);
    } else {
        let place = of(id::POST_PLACE);
        let icons: Vec<Icon> = (0..reverb::POST_PLACE_LABELS.len()).map(Icon::Place).collect();
        let rows = reverb::POST_PLACE_LABELS.iter().zip(&icons).enumerate();
        let rows = rows.map(|(i, (name, icon))| Row::option(name, &place, i as f64).with(*icon));
        let list = LOOK.menu(b, deck.above, "places", 140.0, rows.collect(), Some(each));
        let at = (530.0, 49.0, 130.0, 32.0);
        LOOK.choice(
            b,
            shell,
            "Place",
            &place,
            at,
            Face::Raised,
            &icons,
            (list, reverb::POST_PLACE_LABELS),
        );
    }
    let mut follows = follows(each, grip);
    follows.show_if = Some(Condition::any_of(PAGE, &[bands.page]));
    b.controls.insert(holder, follows);
}

/// What the space has of its own, behind the header's sign.
fn space(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    const SIZE: (f64, f64) = (470.0, 150.0);
    deck.more(b, root, (DRAWER, 1.0));
    let page = deck.drawer(b, "space", (DRAWER, 1.0), SIZE);
    for list in lists() {
        let here = b.add(page, draw::frame("its own", 0.0, 0.0, SIZE.0, SIZE.1));
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(list.picked());
        b.controls.insert(here, shown);
        if list.controls.is_empty() {
            caption(b, here, "Nothing more in this space", (30.0, 76.0));
        }
        for (i, (id, name)) in list.controls.iter().enumerate() {
            let place = ((62.0 + 86.0 * i as f64, 70.0), 22.0);
            deck.small(b, here, (id, name), place, owned(id));
        }
    }
    menus::window_bar(b, page, (SIZE.0 - 26.0 - 136.0, 66.0, 136.0));
}
