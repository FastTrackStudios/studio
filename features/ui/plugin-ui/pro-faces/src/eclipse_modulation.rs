//! The modulation effect in Eclipse: the whole window is what the circuit
//! moves, over time, on its own true scale (a chorus's delay in ms, a
//! flanger's comb, a phaser's notches and a wah's filter in Hz, a vibrato's pitch in cents, a
//! tremolo's level in dB), with a light that runs along it where the sound is
//! now ([`motion`]). At the left, on the same scale, who stands where between
//! the sides, or what the filter does to each frequency ([`pane`]). The
//! controls stand in the dark below ([`knobs`]), and every circuit is in one
//! list ([`circuits`]).
//!
//! What it draws is computed by the engine's own functions
//! (`modulation-dsp`'s `picture`, through `effect-panel`'s
//! `modulation.motion` and `modulation.now`).

mod circuits;
mod knobs;
mod motion;
mod pane;
mod strip;

use frame::document::proto::{Node, NodeId, Paint, Size, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::motion::proto::{Motion, Target};
use frame::surface::kit::draw;
use frame::surface::proto::{
    Axis, Binding, Command, Condition, Control, ControlKind, CurveInput, EntryId, InputSource, ParamAddr, PlotRange, PlotStyle, SlotRole,
};
use frame::surface::widgets::Builder;
use modulation::profiles::{ADDED_CATEGORIES, CATEGORIES, Category, Character, PROFILES, Profile, circuit, circuit_index, circuits};
use parameters::{Parameter, ParameterId, Unit};

use modulation::id;

use crate::eclipse::{self, Screen, Theme, at, number, set};
use crate::eclipse_menu::Above;
use crate::kit::Sheet;
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::CYAN;

const NS: &str = "modulation";
const POWER: &str = "modulation/on";
/// The circuit picked, by its number among all of them: the panel's own, for
/// the two parameters that say it (`effect_panel::modulation::CIRCUIT`).
const CIRCUIT: &str = "modulation/circuit";
const SYNC: &str = "modulation/rate_sync";
/// Whether every circuit is listed.
const DRAWER: &str = "modulation/drawer";
const CREST_AT: &str = "modulation/crest";
const REST_AT: &str = "modulation/rest";
const PANE_SHOWN: &str = "modulation/pane";
/// The most lines there are (`modulation_dsp::picture::LINES`).
const LINES: usize = modulation_dsp::picture::LINES;

/// Where the window's parts are on one screen.
#[derive(Clone, Copy)]
struct Room {
    on: Screen,
    w: f64,
    head: f64,
    bottom: f64,
    /// The picture ends here; the scale and the meters stand right of it.
    right: f64,
    pane: f64,
    /// How large the knobs are beside a desk's; the big ones.
    k: f64,
    big: f64,
    /// The knobs' middles, and where the dark they stand in begins.
    row: f64,
    deck: f64,
    /// The scale's highest and lowest.
    top: f64,
    foot: f64,
}

impl Room {
    fn new(on: Screen) -> Self {
        let (k, bottom) = (on.pick(1.0, 1.28), on.bottom());
        let big = on.pick(40.0, 39.0 * k);
        let row = bottom - on.pick(96.0, 124.0);
        let deck = row - big - on.pick(30.0, 34.0);
        let right = on.side(118.0);
        Self {
            on,
            w: on.w,
            head: on.head,
            bottom,
            right,
            pane: (right * 0.27).round(),
            k,
            big,
            row,
            deck,
            top: on.head + 50.0,
            foot: deck - 26.0,
        }
    }

    fn tall(&self) -> f64 {
        self.foot - self.top
    }

    /// Where the scale's names stand.
    fn names(&self) -> f64 {
        self.on.side(84.0)
    }
}

/// The modulation effect's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn modulation() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, modulation::parameters());
        let mut scene = plugin_faces::face::canvas("Modulation", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.modulation.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    let feeds = [
        ("out", "output"),
        ("light", "motion_light"),
        ("now", "motion_now"),
        ("place", "motion_place"),
        ("loud", "motion_loud"),
        ("moment", "motion_moment"),
        ("slow", "motion_slow"),
        ("heard", "motion_heard"),
    ];
    Pro {
        effect: "modulation",
        name: "Modulation",
        description: "Every part of the modulation effect: its 24 circuits (chorus, flanger, phaser, vibrato, tremolo, wah) as they move, the rate in Hz or a note, depth, mix, output, and each circuit's own knobs by what they do.",
        schema: effect_schemas::MODULATION_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), strip::modulation()],
        phone: None,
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

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size {
            width: g.w,
            height: g.on.h,
        };
        n.clips_content = true;
        n.fills = vec![draw::solid(LOOK.ground.floor)];
    }
    sheet.local("drawer", "Circuits", &["Closed", "Open"]);
    sheet.local_as("pane", Parameter::toggle(ParameterId::name("pane"), "Stereo", true));
    let last = (circuits().count() - 1) as f64;
    let picked = Parameter::new(
        ParameterId::name("circuit"),
        "Circuit",
        Unit::Number { decimals: 0 },
        0.0,
        last,
        0.0,
    );
    sheet.local_as("circuit", picked.with_steps(last as u32 + 1));
    // How high up the plot the two rings are: the panel's to see to.
    for (at, name) in [(CREST_AT, "The crest's height"), (REST_AT, "The resting height")] {
        let id = at.strip_prefix(NS).and_then(|id| id.strip_prefix('/')).expect("it's the effect's");
        let height = Parameter::new(ParameterId::name(id), name, Unit::Number { decimals: 2 }, 0.0, 1.0, 0.5);
        sheet.local_as(id, height);
    }
    for of in parameters_of(sheet) {
        sheet.take(&of);
    }
    let reads = Reads::new(sheet);

    LOOK.well(b, root, (g.w, g.head, g.deck + 40.0));
    motion::scale(b, g, sheet, root);
    let open = shown_while(b, g, root, "beside the pane", Condition::on(PANE_SHOWN));
    motion::plot(b, g, sheet, &reads, open, (g.pane, g.right - g.pane));
    let closed = shown_while(b, g, root, "alone", Condition::on(PANE_SHOWN).negated());
    motion::plot(b, g, sheet, &reads, closed, (0.0, g.right));
    pane::pane(b, g, &reads, root);

    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    deck(b, g, root);
    pane::switch(b, g, root);
    knobs::knobs(b, g, sheet, root, above);
    circuits::button(b, g, root);
    meters(b, g, root);
    LOOK.header(b, root, g.on, "Modulation", POWER);
    let heading = LOOK.window(b, root, g.on, "Modulation");
    LOOK.rest(b, heading, g.on);
    circuits::footer(b, g, sheet, root);
    circuits::list(b, g, above);
    // Menus and drawers stand over everything.
    crate::kit::to_front(b, above.root);
    if g.on.touch {
        eclipse::for_fingers(b);
    }
}

fn parameters_of(sheet: &Sheet) -> Vec<String> {
    let name = |p: &Parameter| match &p.id {
        ParameterId::Name(name) => Some(name.clone()),
        ParameterId::Number(_) => None,
    };
    sheet.parameters.iter().filter_map(name).collect()
}

/// What the curve providers read of the effect.
struct Reads(Vec<CurveInput>);

impl Reads {
    fn new(sheet: &mut Sheet) -> Self {
        let whole = |sheet: &mut Sheet, name: &str, id: &str| {
            let address = sheet.view(&format!("{id}_whole"), id, "@same", (0.0, 1.0));
            CurveInput::param(name, address)
        };
        let mut inputs = vec![
            CurveInput::param("profile", sheet.address(id::PROFILE)),
            CurveInput::param("added", sheet.address(id::ADDED)),
            CurveInput::param("rate", sheet.address(id::RATE)),
            CurveInput::param("sync", SYNC),
            CurveInput::param("note", sheet.address(id::RATE_NOTE)),
        ];
        for (name, id) in [
            ("depth", id::DEPTH),
            ("mix", id::MIX),
            ("a", id::KNOB_A),
            ("b", id::KNOB_B),
            ("c", id::KNOB_C),
            ("d", id::KNOB_D),
        ] {
            inputs.push(whole(sheet, name, id));
        }
        inputs.push(CurveInput::param("tempo", sheet.tempo_view()));
        Self(inputs)
    }

    /// The movement over the window, for a pane `pane` wide.
    fn motion(&self, pane: f64) -> Vec<CurveInput> {
        let slow = InputSource::Stream {
            id: EntryId::new(format!("{NS}/slow")),
            channel: Some(0),
        };
        let more = [
            CurveInput {
                name: "slow".into(),
                source: slow,
            },
            CurveInput::constant("pane", pane),
        ];
        self.0.iter().cloned().chain(more).collect()
    }

    /// What moves with every frame: a tail is `tail` of the window long, and
    /// the newest of what was heard is at `edge`.
    fn now(&self, (tail, edge): (f64, f64), pane: f64) -> Vec<CurveInput> {
        let feeds = ["light", "moment", "heard"].map(|feed| CurveInput::feed(feed, format!("{NS}/{feed}")));
        let more = [
            CurveInput::constant("tail", tail),
            CurveInput::constant("edge", edge),
            CurveInput::constant("pane", pane),
        ];
        self.0.iter().cloned().chain(feeds).chain(more).collect()
    }
}

/// A curve of `provider`'s over a plot 1 wide and 1 high.
fn curve(provider: &str, inputs: Vec<CurveInput>, series: impl Into<String>) -> Control {
    Control::new(ControlKind::Curve {
        provider: provider.into(),
        inputs,
        series: Some(series.into()),
        style: PlotStyle::Line,
        x: Axis::Linear { min: 0.0, max: 1.0 },
        y: PlotRange::linear(0.0, 1.0),
    })
}

fn traced(control: Control, traces: impl IntoIterator<Item = NodeId>) -> Control {
    traces.into_iter().fold(control, |c, id| c.slot(SlotRole::Trace, id.0))
}

/// Series of `modulation.motion` or `modulation.now` drawn in a plot of `size`.
struct Plot<'a> {
    provider: &'static str,
    inputs: &'a [CurveInput],
    size: (f64, f64),
}

impl Plot<'_> {
    fn holder(&self, b: &mut Builder<'_>, parent: NodeId, name: &str) -> NodeId {
        b.add(parent, draw::frame(name, 0.0, 0.0, self.size.0, self.size.1))
    }

    /// Series `series`, closed as it is, filled with `paint`.
    fn body(&self, b: &mut Builder<'_>, parent: NodeId, series: &str, paint: Paint) -> NodeId {
        let holder = self.holder(b, parent, series);
        let body = eclipse::trace(b, holder, self.size, Some(paint), None);
        b.controls
            .insert(holder, traced(curve(self.provider, self.inputs.to_vec(), series), [body]));
        holder
    }

    /// Series `series` as a line, `glow` (width, blur, strength) behind it.
    fn line(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        series: &str,
        glow: Option<((f64, f64, f64), &str)>,
        (paint, weight): (Paint, f64),
    ) -> NodeId {
        let holder = self.holder(b, parent, series);
        let mut traces = Vec::new();
        if let Some((glow, colour)) = glow {
            traces = eclipse::lit_traces(b, holder, self.size, glow, 2.0, |alpha| draw::solid(&at(colour, alpha)));
        }
        traces.push(eclipse::trace(b, holder, self.size, None, Some((paint, weight))));
        b.controls
            .insert(holder, traced(curve(self.provider, self.inputs.to_vec(), series), traces));
        holder
    }
}

fn hair(alpha: f64) -> Paint {
    draw::solid(&at(eclipse::HAIR, alpha))
}

/// The colour of line `n` (from 0): the left's, or the right's.
const fn colour(line: usize) -> &'static str {
    if line < LINES / 2 { LOOK.light } else { LOOK.pale }
}

/// A frame the size of the window that is there while `when` holds.
fn shown_while(b: &mut Builder<'_>, g: Room, parent: NodeId, name: &str, when: Condition) -> NodeId {
    let holder = b.add(parent, draw::frame(name, 0.0, 0.0, g.w, g.on.h));
    only_while(b, holder, when);
    holder
}

fn only_while(b: &mut Builder<'_>, node: NodeId, when: Condition) {
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(when);
    b.controls.insert(node, shown);
}

/// `node`, a line of text, says the value at `address`.
fn says(b: &mut Builder<'_>, node: NodeId, address: &str, format: ValueFormat) {
    let control = Control::new(ControlKind::Readout)
        .bound(Binding::param(address))
        .formatted(format)
        .slot(SlotRole::Value, node.0);
    b.controls.insert(node, control);
}

fn set_to(address: impl Into<String>, value: f64) -> Command {
    Command::Set {
        addr: ParamAddr::new(address),
        value,
    }
}

/// `node`'s `target` follows `input`, `from` at 0 and `to` at 1.
fn moves(node: &mut Node, target: Target, input: impl Into<String>, (from, to): (f64, f64)) {
    node.motion.push(Motion {
        from,
        to,
        ..Motion::new(target).input(input)
    });
}

/// Feed `feed`'s value number `at`, in a motion's words.
fn fed(feed: &str, at: usize) -> String {
    format!("feed({NS}/{feed}, {at})")
}

/// What a line's end looks like where the sound is now: a bead with its
/// light, its middle at the frame's origin.
fn bead(b: &mut Builder<'_>, parent: NodeId, colour: &str, radius: f64, place: impl FnOnce(&mut Node)) -> NodeId {
    let mut n = draw::frame("now", 0.0, 0.0, 0.0, 0.0);
    // Until something is heard there is none.
    n.opacity = 0.0;
    place(&mut n);
    let root = b.add(parent, n);
    b.add(root, eclipse::soft_dot("light", (0.0, 0.0), radius * 1.9, radius, colour, 0.95));
    b.add(root, draw::circle("bead", 0.0, 0.0, radius, draw::solid(eclipse::WHITE)));
    root
}

fn family(name: &str) -> &'static Category {
    families().find(|c| c.id == name).expect("one of the six")
}

/// Every family, those added since last.
fn families() -> impl Iterator<Item = &'static Category> {
    CATEGORIES.iter().chain(ADDED_CATEGORIES)
}

/// A circuit's number.
fn place(profile: &str) -> f64 {
    circuit_index(profile).expect("one of the circuits") as f64
}

fn places(profiles: &[&str]) -> Vec<f64> {
    profiles.iter().map(|id| place(id)).collect()
}

/// One of these circuits is picked.
fn picked(profiles: &[&str]) -> Condition {
    Condition::any_of(CIRCUIT, &places(profiles))
}

/// One of the circuits of these families is.
fn one_of(families: &[&str]) -> Condition {
    let all: Vec<&str> = families.iter().flat_map(|name| family(name).profiles).copied().collect();
    picked(&all)
}

/// The circuits that wait for somebody to play, or for a foot.
const STILL: [&str; 2] = ["wah_auto", "wah_pedal"];

/// The dark the controls stand in.
fn deck(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let night = |alpha: f64| at(LOOK.ground.floor, alpha);
    let fall = draw::linear(
        180.0,
        &[(0.0, &night(0.0)), (0.16, &night(0.72)), (0.4, &night(0.93)), (1.0, &night(0.97))],
    );
    b.add(root, draw::rect("deck", 0.0, g.deck, g.right + 4.0, g.bottom - g.deck, fall));
}

/// The output's meter with its peak over it.
fn meters(b: &mut Builder<'_>, g: Room, root: NodeId) {
    let (zero, stream) = (g.head + 20.0, format!("{NS}/out"));
    let span = eclipse::Span {
        floor: -60.0,
        zoom: None,
        cut: 12.0,
    };
    for (channel, x) in [(0, 5.0), (1, 14.0)] {
        LOOK.level(b, root, &stream, channel, (g.on.side(32.0) + x, zero, g.bottom - zero), &span);
    }
    let over = (g.on.side(32.0) + 9.0, g.head + 4.0);
    eclipse::peak(b, root, &stream, over, eclipse::TEXT, false);
}

const fn quiet(size: f64, colour: &str, align: TextAlign) -> eclipse::Type<'_> {
    set(size, 450.0, colour, align)
}
