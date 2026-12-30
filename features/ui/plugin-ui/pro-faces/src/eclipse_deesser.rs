//! The de-esser in Eclipse: at the left the sound with what it listens for
//! in light, the band's edges to pull and what is taken away over it; at the
//! right how loud that was against the threshold, and how much it took.

use frame::document::proto::NodeId;
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, DragMode, HandleAxis, PlotRange};
use frame::surface::widgets::Builder;

use crate::eclipse::{self, Screen, Theme, at, number, width};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, shown_while};
use crate::eclipse_levels::{Drawing, Levels, TRACES, handle};
use crate::eclipse_menu::{Above, Face};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

pub(crate) const LOOK: Theme = Theme::YELLOW;

const NS: &str = "deesser";
const POWER: &str = "deesser/on";
const MONITOR: &str = "deesser/monitor";

/// What the pane shows of the music, Hz.
const LOW: f64 = 100.0;
const HIGH: f64 = 20_000.0;
/// The most it takes away, dB, and what of that the pane has room for over
/// its line at 0 dB.
const MOST: f64 = 24.0;

/// The de-esser's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn deesser() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, deesser::parameters());
        let mut scene = plugin_faces::face::canvas("De-esser", |b, root| build(b, screen, root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.de-esser.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "de-esser",
        name: "De-esser",
        description: "Every part of the de-esser: the band it listens to over the sound, how loud that was against the threshold, what it takes away and where, and what you hear of it.",
        schema: effect_schemas::DEESSER_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), crate::eclipse_strip::deesser()],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: TRACES
            .into_iter()
            .chain([("in", "input"), ("out", "output"), ("spectrum", "spectrum")])
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// While only the highs are turned down.
fn highs() -> Condition {
    Condition::any_of(format!("{NS}/band"), &[1.0])
}

fn build(b: &mut Builder<'_>, on: Screen, root: NodeId, sheet: &mut Sheet) {
    let mut g = Room::new(on);
    g.pane = (g.right * 0.56).round();
    let zero = g.head + 20.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: 60.0,
        zoom: None,
    };
    let bands = Bands::new(&levels);
    ground(b, LOOK, g, root);
    let marks: Vec<f64> = (0..6).map(|i| -10.0 * f64::from(i)).collect();
    levels.lines(b, root, &marks);
    let still = bands.still(b, root);
    levels.scale(b, root, &marks);

    // What moves.
    let window = levels.window(b, root, g.pane, g.bottom);
    levels.played(b, window, g.pane);
    levels.curtain(b, window, g.pane, zero);
    bands.moving(b, root);
    levels.meters(b, root, zero, ("out", "out"));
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
    levels.around(b, root, g.columns[0], (-60.0, 0.0));

    // And what stands still over it.
    let _ = still;
    bands.handles(b, root);
    levels.threshold(b, root, ("threshold", "Threshold"), g.pane);
    controls(b, &mut deck, root);
    LOOK.header(b, root, on, "De-esser", POWER);
    let heading = LOOK.window(b, root, on, "De-esser");
    LOOK.rest(b, heading, on);
    let bar = LOOK.footer(b, root, on);
    foot(b, &mut deck, bar);
    finish(b, g, root, above);
}

/// The sound across the band, and what is taken from it.
struct Bands<'a> {
    levels: &'a Levels,
    /// 0 dB of what is taken, px under the header, and how much a dB is.
    middle: f64,
    per: f64,
    size: (f64, f64),
}

impl<'a> Bands<'a> {
    fn new(levels: &'a Levels) -> Self {
        let g = levels.room;
        let middle = 92.0 * g.on.pick(1.0, 1.15);
        let foot = g.deck - g.head + g.on.pick(4.0, 6.0);
        Self {
            levels,
            middle,
            per: (foot - middle) / (MOST + 6.0),
            size: (g.pane - 1.0, g.bottom - g.head),
        }
    }

    fn across() -> Axis {
        Axis::Log { f_min: LOW, f_max: HIGH }
    }

    fn x(&self, hz: f64) -> f64 {
        (hz / LOW).ln() / (HIGH / LOW).ln() * self.size.0
    }

    fn window(&self, b: &mut Builder<'_>, parent: NodeId, name: &str) -> NodeId {
        let g = self.levels.room;
        let mut window = draw::frame(name, 0.0, g.head, self.size.0, self.size.1);
        window.clips_content = true;
        b.add(parent, window)
    }

    fn drawing(&self, y: PlotRange, more: &[&str]) -> Drawing {
        let param = |name: &str, id: &str| self.levels.param(name, id);
        let mut inputs = vec![
            param("range", "range"),
            param("split", "split"),
            param("band", "band"),
            param("from", "hp"),
            param("to", "lp"),
        ];
        for name in more {
            inputs.push(match *name {
                "reduction" => CurveInput::stream("reduction", self.levels.address("gr")),
                feed => self.levels.feed(feed, feed),
            });
        }
        Drawing {
            provider: "deesser.cut",
            inputs,
            x: Self::across(),
            y,
            size: self.size,
        }
    }

    /// What is taken, dB, on the window's whole height.
    fn cuts(&self, more: &[&str]) -> Drawing {
        let top = self.middle / self.per;
        self.drawing(PlotRange::linear(top - self.size.1 / self.per, top), more)
    }

    /// The sound, its loudest at the line of 0 dB.
    fn heard(&self) -> Drawing {
        let above = 10.0;
        let per = 72.0 / (self.size.1 - self.middle);
        self.drawing(PlotRange::linear(-72.0 - above, self.middle * per - above), &["spectrum"])
    }

    fn still(&self, b: &mut Builder<'_>, root: NodeId) -> NodeId {
        let marks: Vec<f64> = [6.0, 0.0, -6.0, -12.0, -18.0, -24.0]
            .iter()
            .map(|db| self.middle - db * self.per)
            .collect();
        let window = self.levels.pane(b, root, &marks);
        for (hz, says) in [
            (100.0, ""),
            (200.0, ""),
            (500.0, ""),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10_000.0, "10k"),
        ] {
            let bold = matches!(says, "1k" | "10k");
            let line = draw::rect(
                "line",
                self.x(hz) - 0.5,
                0.0,
                1.0,
                self.size.1,
                hair(if bold { 0.09 } else { 0.04 }),
            );
            b.add(window, line);
            if !says.is_empty() {
                let kind = eclipse::set(10.5, 450.0, eclipse::DIM, frame::document::proto::TextAlign::Left);
                eclipse::text(b, window, "frequency", says, (self.x(hz) + 5.0, 12.0), 40.0, kind);
            }
        }
        // What it listens to.
        let band = eclipse::vertical(&at(LOOK.light, 0.13), &at(LOOK.light, 0.0));
        let levels = self.cuts(&[]);
        levels.body(b, window, "listens", -1000.0, band);
        let dash = Some([2.0, 5.0]);
        levels.line(b, window, "most", (draw::solid(&at(LOOK.pale, 0.34)), 1.0), dash);
        window
    }

    fn moving(&self, b: &mut Builder<'_>, root: NodeId) {
        let window = self.window(b, root, "sound");
        let heard = self.heard();
        let grey = |top: f64, foot: f64| eclipse::vertical(&at("#b0b0b0", top), &at("#6e6e6e", foot));
        heard.body(b, window, "heard", -1000.0, grey(0.36, 0.06));
        heard.line(b, window, "heard", (draw::solid(&at("#d2d2d2", 0.45)), 1.0), None);
        let lit = eclipse::vertical(&at(LOOK.light, 0.6), &at(LOOK.light, 0.1));
        heard.body(b, window, "caught", -1000.0, lit);
        heard.line(b, window, "caught", (draw::solid(&at(LOOK.pale, 0.8)), 1.2), None);
        let cuts = self.cuts(&["reduction"]);
        cuts.body(b, window, "now", 0.0, draw::solid(&at(LOOK.light, 0.28)));
        let holder = b.add(window, draw::frame("now", 0.0, 0.0, self.size.0, self.size.1));
        let line = self.levels.lit(b, holder, self.size, (5.0, 3.0, 1.0), 1.4);
        cuts.traced(b, holder, "now", line);
    }

    /// Its band's edges, where the highs begin, and the most it takes.
    fn handles(&self, b: &mut Builder<'_>, root: NodeId) {
        let g = self.levels.room;
        let side = g.on.pick(28.0, 44.0);
        let window = self.window(b, root, "band");
        let edge = self.cuts(&[]);
        // From under the numbers at the top: one never runs through them.
        let (dark, lit) = (at(LOOK.light, 0.0), at(LOOK.light, 0.75));
        let under = 22.0 / self.size.1;
        let paint = draw::linear(180.0, &[(0.0, &dark), (under, &dark), (under + 0.02, &lit), (1.0, &dark)]);
        edge.line(b, window, "edges", (paint, 1.2), None);
        let foot = g.deck - g.head - g.on.pick(24.0, 30.0);
        for (id, name) in [("hp", "From"), ("lp", "To")] {
            let grip = b.add(window, draw::frame(name, 0.0, foot - side / 2.0, side, side));
            self.levels.ring(b, grip, side);
            let across = HandleAxis::new(Self::across());
            let control = handle(Some((self.levels.address(id), across)), None, DragMode::XOnly, 0.02);
            b.controls.insert(grip, control);
        }
        // Where the highs begin, on the line of 0 dB.
        let own = b.add(window, draw::frame("highs", 0.0, 0.0, self.size.0, self.size.1));
        let mut shown = frame::surface::proto::Control::new(frame::surface::proto::ControlKind::Readout);
        shown.show_if = Some(highs());
        b.controls.insert(own, shown);
        let grip = b.add(own, draw::frame("Split", 0.0, self.middle - side / 2.0, side, side));
        self.levels.ring(b, grip, side);
        let across = HandleAxis::new(Self::across());
        let control = handle(Some((self.levels.address("split"), across)), None, DragMode::XOnly, 0.02);
        b.controls.insert(grip, control);
        // How much it may take, at the right: a bar on the line's own end.
        let tall = MOST * self.per;
        let track = b.add(window, draw::frame("most", self.size.0 - side - 2.0, self.middle, side, tall));
        let grip = b.add(track, draw::frame("Range", 0.0, 0.0, side, side));
        let c = side / 2.0;
        b.add(grip, eclipse::soft_dot("halo", (c, c), 7.0, 3.0, LOOK.light, 0.5));
        let bar = draw::rect("bar", c - 9.0, c - 1.5, 18.0, 3.0, draw::solid(LOOK.pale));
        b.add(grip, eclipse::round(bar, 1.5));
        let down = HandleAxis::new(Axis::Linear { min: MOST, max: 0.0 });
        let control = handle(None, Some((self.levels.address("range"), down)), DragMode::YOnly, 0.02);
        b.controls.insert(grip, control);
    }
}

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    // In kHz from 1 kHz up.
    let hertz = ValueFormat::default();
    deck.knob(b, root, ("threshold", "Threshold", "dB"), big(first), number(1, false));
    deck.knob(b, root, ("range", "Range", "dB"), big(second), number(1, false));
    deck.knob(b, root, ("hp", "From", "Hz"), big(fourth), hertz.clone());
    deck.knob(b, root, ("lp", "To", "Hz"), big(fifth), hertz.clone());
    let output = deck.knob(
        b,
        root,
        ("output", "Output", "dB"),
        ((side + 8.0, g.row - 14.0 * k), 26.0 * k),
        number(1, true),
    );
    b.controls.get_mut(&output).expect("a knob").arc_from = Some(0.0);

    let main = (middle - 68.0 * k, g.row - 24.0 * k, 136.0 * k, 36.0 * k);
    let soft = (middle - 68.0 * k, g.row + 22.0 * k, 136.0 * k, 28.0 * k);
    deck.choice(
        b,
        root,
        ("mode", "Listens for"),
        main,
        Face::Main,
        &["Voice", "All sources"],
        &[],
        false,
    );
    deck.choice(
        b,
        root,
        ("band", "Turns down"),
        soft,
        Face::Soft,
        &["Whole sound", "Only the highs"],
        &[],
        false,
    );
    deck.beside(b, root, ("lookahead", "Lookahead"), 0, ValueFormat::decimals(1));
    deck.beside(b, root, ("link", "Stereo link"), 1, ValueFormat::decimals(0));
    let own = shown_while(b, g, root, "split", highs());
    deck.beside(b, own, ("split", "Split"), 2, hertz);
}

/// What you hear, and how it is played.
fn foot(b: &mut Builder<'_>, deck: &mut Deck<'_>, bar: NodeId) {
    let on = deck.room.on;
    let words = on.pick(12.0, 13.5);
    let _ = deck.own("monitor");
    let mut x = 14.0;
    for (name, value) in [("Listen", 2.0), ("Hear what it catches", 1.0)] {
        deck.foot_drawer(b, bar, name, (MONITOR, value), x);
        x += 18.0 + width(name, words) + 8.0;
    }
    x += 14.0;
    let wide = on.pick(1.0, 1.15);
    for (id, name, w, says) in [
        ("channel", "Channels", 136.0, &["Stereo", "Mid only", "Side only"][..]),
        ("key", "Key", 128.0, &["Own sound", "Side chain"]),
        ("oversampling", "Oversampling", 142.0, &["Off", "2×", "4×", "8×"]),
    ] {
        deck.foot_choice(b, bar, (id, name), (x, w * wide), says);
        x += w * wide + 10.0;
    }
}
