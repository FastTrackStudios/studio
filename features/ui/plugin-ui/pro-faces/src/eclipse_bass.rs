//! The bass enhancer in Eclipse: the lowest octaves of the sound, the
//! harmonics made of them in light, and the band they are made from to pull
//! by either end.

use frame::document::proto::NodeId;
use frame::motion::proto::Target;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, Control, ControlKind, DragMode, HandleAxis, PlotRange};
use frame::surface::widgets::Builder;
use parameters::{ParameterId, Unit};

use crate::eclipse::{self, Screen, Theme, at, number, width};
use crate::eclipse_deck::{Deck, Room, finish, ground, measured, shown_while, whole};
use crate::eclipse_levels::{Drawing, Levels, handle, moves};
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_sound::{DEEP, MARKS, Sound};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

/// Bass effects and amps: a warm orange.
pub(crate) const LOOK: Theme = Theme {
    light: "#ff9440",
    pale: "#ffd9b8",
    ..Theme::NEUTRAL
};

const NS: &str = "bass";
const POWER: &str = "bass/on";
const KEY: &str = "bass/key";

/// What the picture shows of the music, Hz.
const LOW: f64 = 20.0;
const HIGH: f64 = 800.0;
/// Its lines, Hz.
const LINES: [(f64, &str); 11] = [
    (30.0, ""),
    (40.0, ""),
    (50.0, "50"),
    (60.0, ""),
    (80.0, ""),
    (100.0, "100"),
    (200.0, "200"),
    (300.0, ""),
    (400.0, ""),
    (500.0, "500"),
    (600.0, ""),
];
/// The lowest note its key can be: A0.
const LOWEST_NOTE: f64 = 27.5;

/// The bass enhancer's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn enhancer() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, bass_enhancer::parameters());
        let mut scene = plugin_faces::face::canvas("Bass enhancer", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.bass-enhancer.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: "bass-enhancer",
        name: "Bass enhancer",
        description: "Every part of the bass enhancer: the band its harmonics are made from, what it adds over the sound as it plays, and what is mixed of each.",
        schema: effect_schemas::BASS_ENHANCER_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::sound("fts.bass-enhancer.pro strip", NS, LOOK, HIGH),
        ],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: [("before", "spectrum_input"), ("after", "spectrum_wet"), ("out", "output")]
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .into(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

/// While the band begins at a frequency (0), a note (1) or the last note
/// played (2).
fn key(is: f64) -> Condition {
    Condition::any_of(KEY, &[is])
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet) {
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
        from: 0.0,
        low: LOW,
        high: HIGH,
    };
    let band = Band { sound: &sound };
    ground(b, LOOK, g, root);
    levels.lines(b, root, &MARKS);
    sound.lines(b, root, &LINES);
    band.still(b, root);
    levels.scale(b, root, &MARKS);

    // What moves.
    sound.both(b, root, "before", "after");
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

    // And what stands still over it.
    band.handles(b, root);
    controls(b, &mut deck, root);
    LOOK.header(b, root, g.on, "Bass enhancer", POWER);
    let heading = LOOK.window(b, root, g.on, "Bass enhancer");
    LOOK.rest(b, heading, g.on);
    let bar = LOOK.footer(b, root, g.on);
    let mut x = 14.0;
    for (id, name) in [
        ("solo", "Only the harmonics"),
        ("oversampling", "Oversampling"),
        ("power", "Process"),
        ("bypass", "Bypass"),
    ] {
        deck.foot_word(b, bar, (id, name), x);
        x += 18.0 + width(name, g.on.pick(12.0, 13.5)) + 10.0;
    }
    finish(b, g, root, above);
}

/// The band the harmonics are made from, over the lowest octaves.
struct Band<'a> {
    sound: &'a Sound<'a>,
}

impl Band<'_> {
    fn drawing(&self) -> Drawing {
        let param = |name: &str, id: &str| self.sound.levels.param(name, id);
        Drawing {
            provider: "bass.band",
            inputs: vec![
                param("focus", "focus"),
                param("note", "note"),
                param("key", "key"),
                param("octaves", "range"),
            ],
            x: self.sound.across(),
            y: PlotRange::linear(-DEEP, 0.0),
            size: self.sound.size(),
        }
    }

    fn still(&self, b: &mut Builder<'_>, root: NodeId) {
        let window = self.sound.window(b, root, "band");
        let light = eclipse::vertical(&at(LOOK.light, 0.16), &at(LOOK.light, 0.02));
        self.drawing().body(b, window, "band", -1000.0, light);
    }

    /// Where the band begins and how far up it goes.
    fn handles(&self, b: &mut Builder<'_>, root: NodeId) {
        let (sound, levels) = (self.sound, self.sound.levels);
        let (g, size, octaves) = (levels.room, sound.size(), sound.octaves());
        let side = g.on.pick(28.0, 44.0);
        let window = sound.window(b, root, "edges");
        let paint = eclipse::vertical(&at(LOOK.light, 0.75), &at(LOOK.light, 0.0));
        self.drawing().line(b, window, "edges", (paint, 1.2), None);
        let row = (g.deck - levels.zero) * 0.5;
        // The lowest note and one a semitone are places on the picture too.
        let semitones = octaves * 12.0;
        let lowest = (LOWEST_NOTE / LOW).log2() * 12.0;
        let notes = Axis::Linear {
            min: -lowest,
            max: semitones - lowest,
        };
        let focused = format!("norm({NS}/focus) * {:.6}", 16.0_f64.log2() / octaves);
        let noted = format!("(param({NS}/note) + {lowest:.6}) / {semitones:.6}");
        for (name, id, axis, begins, is) in [
            ("Focus", "focus", sound.across(), focused, 0.0),
            ("Note", "note", notes, noted, 1.0),
        ] {
            let own = b.add(window, draw::frame(name, 0.0, 0.0, size.0, size.1));
            let mut shown = Control::new(ControlKind::Readout);
            shown.show_if = Some(key(is));
            b.controls.insert(own, shown);
            // How far up it goes is counted from where it begins.
            let mut carried = draw::frame("from there", 0.0, 0.0, size.0, size.1);
            moves(&mut carried, Target::X, begins, (0.0, size.0));
            let carried = b.add(own, carried);
            let grip = b.add(carried, draw::frame("Octaves", 0.0, row - side / 2.0, side, side));
            levels.ring(b, grip, side);
            let across = HandleAxis::new(Axis::Linear { min: 0.0, max: octaves });
            let control = handle(Some((levels.address("range"), across)), None, DragMode::XOnly, 0.05);
            b.controls.insert(grip, control);

            let grip = b.add(own, draw::frame(name, 0.0, row - side / 2.0, side, side));
            levels.ring(b, grip, side);
            let across = HandleAxis::new(axis);
            let control = handle(Some((levels.address(id), across)), None, DragMode::XOnly, 0.02);
            b.controls.insert(grip, control);
        }
    }
}

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    let frequency = shown_while(b, g, root, "a frequency", key(0.0));
    let note = shown_while(b, g, root, "a note", key(1.0));
    deck.knob(b, frequency, ("focus", "Focus", "Hz"), big(first), number(0, false));
    let names = bass_enhancer::parameters()
        .into_iter()
        .find(|p| p.id == ParameterId::name("note"))
        .and_then(|p| match p.unit {
            Unit::Choice(names) => Some(names),
            _ => None,
        });
    let names = names.expect("the notes' names");
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let says = frame::feed::proto::ValueFormat::labels(&names);
    deck.knob(b, note, ("note", "Note", ""), big(first), says);
    deck.knob(b, root, ("range", "Octaves", ""), big(second), number(1, false));
    deck.knob(b, root, ("harmonics", "Harmonics", "%"), big(fourth), whole());
    deck.knob(b, root, ("boost", "Boost", "%"), big(fifth), whole());
    let place = ((side + 8.0, g.row - 14.0 * k), 26.0 * k);
    let output = deck.knob(b, root, ("output", "Output", "dB"), place, number(1, true));

    let main = (middle - 68.0 * k, g.row - 24.0 * k, 136.0 * k, 36.0 * k);
    let soft = (middle - 68.0 * k, g.row + 22.0 * k, 136.0 * k, 28.0 * k);
    deck.choice(
        b,
        root,
        ("key", "Begins at"),
        main,
        Face::Main,
        &["A frequency", "A note", "Played notes"],
        &[],
        false,
    );
    deck.choice(
        b,
        root,
        ("slope", "Slope"),
        soft,
        Face::Soft,
        &["12 dB", "24 dB", "48 dB"],
        &[],
        false,
    );
    let input = deck.beside(b, root, ("input", "Input"), 0, measured(1, true));
    for gain in [input, output] {
        b.controls.get_mut(&gain).expect("a knob").arc_from = Some(0.0);
    }
    deck.beside(b, root, ("pre_delay", "Delay"), 1, measured(0, false));
    deck.beside(b, root, ("mono", "Mono"), 3, measured(0, false));
}
