//! The MIDI effects in Eclipse: what each of them plays, over what it was
//! given, and its controls under it. One window for all ten, told by
//! [`Look`]: the notes of a bar as the effect itself plays them, or its keys
//! (a scale's, a chord's), or how hard a note comes out; an arpeggiator has
//! its steps in faders under its notes.

use frame::document::proto::{NodeId, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Condition, CurveInput, PlotRange};
use frame::surface::widgets::Builder;
use note_effects::{NoteEffect, Outside, Pattern, ROOTS, Rate, STEPS, ScaleKind};

use effect_face::phone::{Cell, Page, Phone};

use crate::eclipse::{self, Form, Screen, Theme, at, number, set};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, only_while, sets, shown_while, whole};
use crate::eclipse_levels::Drawing;
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_phone::{Deck as Pages, picture};
use crate::kit::Sheet;
use crate::{Drawn, Pro};

const LOOK: Theme = Theme::CYAN;
const NS: &str = "notes";
const POWER: &str = "notes/on";

/// The keys that are black, of twelve from C.
const BLACK: [i32; 5] = [1, 3, 6, 8, 10];

/// A MIDI effect's window.
struct Look {
    effect: NoteEffect,
    description: &'static str,
    picture: Picture,
    /// Its controls, the ones it is about first, and a smaller row of them.
    big: Vec<Part>,
    small: Vec<Part>,
}

/// What is drawn of an effect.
#[derive(Clone, Copy)]
enum Picture {
    /// A bar of notes, from this key to that one.
    Bar(f64, f64),
    /// The same, over the steps of a pattern.
    Steps(f64, f64),
    /// How hard a note plays for how hard it was struck.
    Hardness,
    /// The twelve keys, a scale's lit: pressing one makes it the root.
    Scale,
    /// Four octaves of keys, a chord's lit.
    Chord,
}

/// One control: its parameter and its name.
struct Part {
    id: &'static str,
    name: &'static str,
    is: Is,
}

enum Is {
    /// A knob, with its unit.
    Knob(&'static str, ValueFormat),
    /// One of these; the first of a window is what it is about.
    Menu(Vec<&'static str>),
    Switch,
}

fn knob(id: &'static str, name: &'static str) -> Part {
    let is = Is::Knob("", whole());
    Part { id, name, is }
}

fn share(id: &'static str, name: &'static str) -> Part {
    let is = Is::Knob("%", whole());
    Part { id, name, is }
}

fn time(id: &'static str, name: &'static str) -> Part {
    let is = Is::Knob("ms", whole());
    Part { id, name, is }
}

fn menu<const N: usize>(id: &'static str, name: &'static str, says: [&'static str; N]) -> Part {
    let is = Is::Menu(says.to_vec());
    Part { id, name, is }
}

fn rate(name: &'static str) -> Part {
    menu("rate", name, Rate::ALL.map(Rate::name))
}

/// Each MIDI effect's own look.
///
/// # Panics
/// If one draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn notes() -> Vec<Pro> {
    NoteEffect::ALL.map(|effect| pro(&look(effect))).into()
}

fn look(effect: NoteEffect) -> Look {
    let of = |description, picture, big, small| Look {
        effect,
        description,
        picture,
        big,
        small,
    };
    let bar = Picture::Bar(50.0, 86.0);
    match effect {
        NoteEffect::Transpose => of(
            "Every note up or down by semitones, and what a bar of notes becomes.",
            Picture::Bar(36.0, 98.0),
            vec![Part {
                is: Is::Knob("st", number(0, true)),
                ..knob("semitones", "Semitones")
            }],
            vec![],
        ),
        NoteEffect::Velocity => of(
            "How hard each note plays for how hard it was struck: the curve, and the softest and the hardest it plays.",
            Picture::Hardness,
            vec![
                knob("softest", "Softest"),
                Part {
                    is: Is::Knob("", number(2, true)),
                    ..knob("bend", "Curve")
                },
                knob("hardest", "Hardest"),
            ],
            vec![],
        ),
        NoteEffect::Scale => of(
            "Notes outside a scale moved into it, or left out: the scale's keys, its root by pressing one.",
            Picture::Scale,
            vec![
                menu("root", "Root", ROOTS),
                menu("scale", "Scale", ScaleKind::ALL.map(ScaleKind::name)),
                menu("outside", "Other notes", Outside::ALL.map(Outside::name)),
            ],
            vec![],
        ),
        NoteEffect::Chord => of(
            "Up to five more notes with each, strummed, on the keys they fall on.",
            Picture::Chord,
            [
                ("voice_1", "Note 1"),
                ("voice_2", "Note 2"),
                ("voice_3", "Note 3"),
                ("voice_4", "Note 4"),
                ("voice_5", "Note 5"),
            ]
            .map(|(id, name)| Part {
                is: Is::Knob("st", number(0, true)),
                ..knob(id, name)
            })
            .into(),
            vec![time("strum", "Strum"), share("softer", "Softer")],
        ),
        NoteEffect::Length => of(
            "Each note as long as it says, in milliseconds or as a note value, however long it was held.",
            bar,
            vec![
                menu("by", "Length in", ["Milliseconds", "Notes"]),
                time("milliseconds", "Length"),
                rate("Note"),
            ],
            vec![],
        ),
        NoteEffect::Arpeggiator => of(
            "The held notes one after another in time: their order, how fast, over how many octaves, and how hard each step is.",
            Picture::Steps(56.0, 100.0),
            vec![
                rate("Rate"),
                knob("octaves", "Octaves"),
                menu("pattern", "Order", Pattern::ALL.map(Pattern::name)),
                share("gate", "Gate"),
                share("swing", "Swing"),
                knob("steps", "Steps"),
            ],
            vec![
                Part {
                    is: Is::Switch,
                    ..knob("latch", "Latch")
                },
                menu("start", "Starts", ["On the grid", "On the note"]),
                knob("seed", "Seed"),
            ],
        ),
        NoteEffect::Repeat => of(
            "The held notes struck again and again in time.",
            bar,
            vec![rate("Rate"), share("gate", "Gate"), share("swing", "Swing"), share("fade", "Fade")],
            vec![],
        ),
        NoteEffect::Echo => of(
            "Each note again after it, softer each time, and up or down.",
            Picture::Bar(36.0, 98.0),
            vec![
                rate("Delay"),
                knob("repeats", "Repeats"),
                share("fade", "Fade"),
                Part {
                    is: Is::Knob("st", number(0, true)),
                    ..knob("pitch", "Pitch")
                },
            ],
            vec![],
        ),
        NoteEffect::Random => of(
            "Each note a little late, louder or softer, or left out, the same every time the song plays.",
            bar,
            vec![
                time("late", "Late"),
                knob("velocity", "Velocity"),
                share("chance", "Chance"),
                knob("seed", "Seed"),
            ],
            vec![],
        ),
        NoteEffect::Filter => of(
            "Only some channels, keys and strengths, and what channel they go out on.",
            bar,
            vec![
                knob("low_key", "Lowest key"),
                knob("high_key", "Highest key"),
                knob("softest", "Softest"),
                knob("hardest", "Hardest"),
            ],
            vec![
                knob("low_channel", "Low channel"),
                knob("high_channel", "High channel"),
                Part {
                    is: Is::Knob("", whole().mark(0.0, "As it is")),
                    ..knob("to_channel", "To channel")
                },
            ],
        ),
    }
}

fn pro(look: &Look) -> Pro {
    let effect = look.effect;
    let id = format!("fts.{}.pro", effect.name());
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, effect.parameters());
        let mut scene = plugin_faces::face::canvas(effect.title(), |b, root| build(b, screen, root, look, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, &id), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: effect.name(),
        name: effect.title(),
        description: look.description,
        schema: effect_schemas::NOTES_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![Drawn::tablet(on(Screen::TABLET).0), strip(look, &id)],
        phone: Some((phone(look, &id), pages(look))),
        controls: sheet.controls,
        views: sheet.views,
        meters: Vec::new(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, on: Screen, root: NodeId, look: &Look, sheet: &mut Sheet) {
    // Notes have no meters: the picture is as wide as the window.
    let g = Room {
        right: on.w,
        pane: on.w,
        ..Room::new(on)
    };
    ground(b, LOOK, g, root);
    let tall = g.deck - g.head;
    let steps = matches!(look.picture, Picture::Steps(..));
    // The steps have what is under their notes.
    let drawn = if steps { tall - on.pick(150.0, 190.0) } else { tall };
    let window = pictured(b, root, (0.0, g.head, g.w, drawn), look);
    if matches!(look.picture, Picture::Scale) {
        roots(b, window, (g.w, drawn), on);
    }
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
    if steps {
        faders(b, root, &mut deck, g.head + drawn);
    }
    // One row of controls stands in the middle of the deck.
    let row = if look.small.is_empty() {
        g.row + on.pick(24.0, 30.0)
    } else {
        g.row
    };
    for (part, x) in spread(&look.big, g.w) {
        part.big(b, root, &mut deck, (x, row));
    }
    for (part, x) in spread(&look.small, g.w) {
        part.small(b, root, &mut deck, x);
    }
    let title = look.effect.title();
    LOOK.header(b, root, on, title, POWER);
    let heading = LOOK.window(b, root, on, title);
    LOOK.rest(b, heading, on);
    LOOK.footer(b, root, on);
    finish(b, g, root, above);
}

/// `parts` beside each other about the middle of `w`: the middle of each.
fn spread(parts: &[Part], w: f64) -> impl Iterator<Item = (&Part, f64)> {
    let apart = w * 0.152;
    let first = w / 2.0 - apart * (parts.len() as f64 - 1.0) / 2.0;
    parts.iter().enumerate().map(move |(n, part)| (part, first + apart * n as f64))
}

impl Part {
    fn big(&self, b: &mut Builder<'_>, root: NodeId, deck: &mut Deck<'_>, (x, y): (f64, f64)) {
        let k = deck.room.k;
        match &self.is {
            Is::Knob(unit, format) => {
                deck.knob(b, root, (self.id, self.name, unit), ((x, y), deck.room.big), format.clone());
            }
            Is::Menu(says) => {
                let place = (x - 70.0 * k, y - 18.0 * k, 140.0 * k, 36.0 * k);
                deck.choice(b, root, (self.id, self.name), place, Face::Main, says, &[], false);
                named(b, root, self.name, (x, y + 38.0 * k), deck.room.on);
            }
            Is::Switch => {
                deck.word(b, root, (self.id, self.name), (x - 40.0 * k, y - 16.0 * k, 80.0 * k, 32.0 * k));
            }
        }
    }

    fn small(&self, b: &mut Builder<'_>, root: NodeId, deck: &mut Deck<'_>, x: f64) {
        let (k, y) = (deck.room.k, deck.room.under);
        match &self.is {
            Is::Knob(unit, format) => {
                let place = ((x - 32.0 * k, y), 15.0 * k);
                deck.turned(b, root, Form::Beside, (self.id, self.name, unit), place, format.clone());
            }
            Is::Menu(says) => {
                let place = (x - 62.0 * k, y - 15.0 * k, 124.0 * k, 30.0 * k);
                deck.choice(b, root, (self.id, self.name), place, Face::Soft, says, &[], false);
            }
            Is::Switch => {
                deck.word(b, root, (self.id, self.name), (x - 34.0 * k, y - 14.0 * k, 68.0 * k, 28.0 * k));
            }
        }
    }
}

/// What a menu is called, under it.
fn named(b: &mut Builder<'_>, root: NodeId, name: &str, at: (f64, f64), on: Screen) {
    let quiet = set(on.pick(12.0, 14.0), 450.0, eclipse::NAME, TextAlign::Center);
    eclipse::text(b, root, "name", name, at, 140.0, quiet);
}

/// The steps of a pattern, a fader each, from `top` to the knobs: only as
/// many as it has.
fn faders(b: &mut Builder<'_>, root: NodeId, deck: &mut Deck<'_>, top: f64) {
    let g = deck.room;
    let (steps, k) = (deck.address("steps"), g.on.pick(1.0, 1.2));
    let tall = g.deck - top - 44.0 * k;
    let apart = (g.w - 40.0) / STEPS as f64;
    for n in 1..=STEPS {
        let id = format!("step_{n}");
        let address = deck.own(&id);
        let there: Vec<f64> = (n..=STEPS).map(|steps| steps as f64).collect();
        let holder = shown_while(b, g, root, &id, Condition::any_of(&steps, &there));
        let x = 20.0 + apart * (n as f64 - 0.5);
        let (made, _) = LOOK.fader(b, holder, &format!("Step {n}"), &address, (x, top + 12.0, tall, k), None);
        b.controls.get_mut(&made).expect("a fader").format = Some(whole());
    }
}

/// The twelve keys' names at the foot of their picture: one pressed is the
/// scale's root, and lit.
fn roots(b: &mut Builder<'_>, window: NodeId, (w, h): (f64, f64), on: Screen) {
    let address = format!("{NS}/root");
    let (each, tall) = (w / 12.0, on.pick(30.0, 40.0));
    for (n, name) in ROOTS.iter().enumerate() {
        let value = n as f64;
        for lit in [false, true] {
            let place = (each * value + 6.0, h - tall - on.pick(26.0, 34.0), each - 12.0, tall);
            let made = LOOK.tab(b, window, name, place, (on.pick(13.0, 16.0), lit), sets(&address, value));
            let root = Condition::any_of(&address, &[value]);
            only_while(b, made, if lit { root } else { root.negated() });
        }
    }
}

/// Parameter `n` of the effect as a picture's input `p<n>`.
fn inputs(effect: NoteEffect) -> Vec<CurveInput> {
    let given = |(n, p): (usize, parameters::Parameter)| match p.id {
        parameters::ParameterId::Name(id) => Some(CurveInput::param(format!("p{n}"), format!("{NS}/{id}"))),
        parameters::ParameterId::Number(_) => None,
    };
    effect.parameters().into_iter().enumerate().filter_map(given).collect()
}

/// The effect's picture, in a window of its own of `parent`.
fn pictured(b: &mut Builder<'_>, parent: NodeId, (x, y, w, h): (f64, f64, f64, f64), look: &Look) -> NodeId {
    let mut window = draw::frame("picture", x, y, w, h);
    window.clips_content = true;
    let window = b.add(parent, window);
    let small = h < 100.0;
    let effect = look.effect;
    match look.picture {
        Picture::Bar(low, high) | Picture::Steps(low, high) => bar(b, window, (w, h), effect, (low, high)),
        Picture::Hardness => hardness(b, window, (w, h), small),
        Picture::Scale => {
            let of = |name: &str, id: &str| CurveInput::param(name, format!("{NS}/{id}"));
            keys(
                b,
                window,
                (w, h),
                "notes.scale",
                vec![of("root", "root"), of("scale", "scale")],
                0..12,
            );
        }
        Picture::Chord => keys(b, window, (w, h), "notes.chord", inputs(effect), -24..25),
    }
    window
}

/// A bar of notes: what was played, in grey, and what the effect plays.
fn bar(b: &mut Builder<'_>, window: NodeId, size: (f64, f64), effect: NoteEffect, (low, high): (f64, f64)) {
    let (w, h) = size;
    for beat in 1..4 {
        b.add(window, draw::rect("beat", w * f64::from(beat) / 4.0, 0.0, 1.0, h, hair(0.1)));
    }
    let place = NoteEffect::ALL.iter().position(|each| *each == effect).expect("one of them");
    let mut given = inputs(effect);
    given.push(CurveInput::constant("effect", place as f64));
    let drawing = Drawing {
        provider: "notes.heard",
        inputs: given,
        x: Axis::Linear { min: 0.0, max: 4.0 },
        y: PlotRange::linear(low, high),
        size,
    };
    let pen = (h / (high - low) * 0.7).clamp(1.5, 7.0);
    drawing.line(b, window, "in", (draw::solid(&at(eclipse::HAIR, 0.28)), pen), None);
    let holder = b.add(window, draw::frame("out", 0.0, 0.0, w, h));
    let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
    let mut traces = eclipse::lit_traces(b, holder, size, (pen * 2.0, pen, 1.0), 1.25, light);
    traces.push(eclipse::trace(b, holder, size, None, Some((draw::solid(LOOK.pale), pen))));
    drawing.traced(b, holder, "out", traces);
}

/// How hard a note plays, up, for how hard it was struck, across.
fn hardness(b: &mut Builder<'_>, window: NodeId, size: (f64, f64), small: bool) {
    let (w, h) = size;
    for part in [0.25, 0.5, 0.75] {
        b.add(window, draw::rect("line", w * part, 0.0, 1.0, h, hair(0.08)));
        b.add(window, draw::rect("line", 0.0, h * part, w, 1.0, hair(0.08)));
    }
    let of = Drawing {
        provider: "notes.hardness",
        inputs: inputs(NoteEffect::Velocity),
        x: Axis::Linear { min: 0.0, max: 128.0 },
        y: PlotRange::linear(-4.0, 134.0),
        size,
    };
    of.body(b, window, "curve", -10.0, draw::solid(&at(LOOK.light, 0.14)));
    let holder = b.add(window, draw::frame("light", 0.0, 0.0, w, h));
    let light = |alpha: f64| draw::solid(&at(LOOK.light, alpha));
    let mut traces = eclipse::lit_traces(b, holder, size, if small { (3.5, 1.5, 1.0) } else { (14.0, 8.0, 1.0) }, 1.25, light);
    traces.push(eclipse::trace(
        b,
        holder,
        size,
        None,
        Some((draw::solid(LOOK.pale), if small { 1.4 } else { 2.0 })),
    ));
    of.traced(b, holder, "curve", traces);
}

/// `keys` of a keyboard side by side, those `provider` says lit.
fn keys(
    b: &mut Builder<'_>,
    window: NodeId,
    size: (f64, f64),
    provider: &'static str,
    inputs: Vec<CurveInput>,
    keys: std::ops::Range<i32>,
) {
    let (w, h) = size;
    let each = w / f64::from(keys.end - keys.start);
    let gap = (each * 0.06).clamp(0.5, 4.0);
    for (n, key) in keys.clone().enumerate() {
        let black = BLACK.contains(&key.rem_euclid(12));
        let shade = draw::solid(&at(eclipse::HAIR, if black { 0.05 } else { 0.15 }));
        b.add(window, draw::rect("key", each * n as f64 + gap / 2.0, 0.0, each - gap, h, shade));
    }
    let drawing = Drawing {
        provider,
        inputs,
        x: Axis::Linear {
            min: keys.start.into(),
            max: keys.end.into(),
        },
        y: PlotRange::linear(0.0, 1.0),
        size,
    };
    let light = draw::linear(180.0, &[(0.0, &at(LOOK.light, 0.7)), (1.0, &at(LOOK.light, 0.28))]);
    drawing.body(b, window, "lit", 0.0, light);
}

/// It in a strip of the mixer.
fn strip(look: &Look, id: &str) -> Drawn {
    crate::eclipse_strip::small(
        &format!("{} in a strip", look.effect.title()),
        &format!("{id} strip"),
        84.0,
        |b, window, (w, h)| {
            pictured(b, window, (0.0, 0.0, w, h), look);
        },
        |_, _| {},
    )
}

fn phone(look: &Look, id: &str) -> Drawn {
    picture(&format!("{} on a phone", look.effect.title()), id, |b, root, g| {
        pictured(b, root, (0.0, 0.0, g.w, g.bottom), look);
    })
}

/// Its controls under the picture on a phone; a pattern's steps on a page of
/// their own.
fn pages(look: &Look) -> Phone {
    let cell = |part: &Part| {
        let cell = Cell::new(format!("{NS}/{}", part.id), part.name);
        match &part.is {
            Is::Menu(says) => cell.says(says),
            Is::Knob(..) | Is::Switch => cell,
        }
    };
    let mut pages = vec![Page::new("Main", look.big.iter().chain(&look.small).map(cell))];
    if matches!(look.picture, Picture::Steps(..)) {
        let step = |n: usize| Cell::new(format!("{NS}/step_{n}"), &format!("Step {n}"));
        pages.push(Page::new("Steps", (1..=STEPS).map(step)));
    }
    Pages {
        look: LOOK,
        bands: Vec::new(),
        pages,
    }
    .phone()
}
