//! The amps in Eclipse: what is loaded, large, to choose
//! another; the sound that goes in and, in light, what is made of it; and
//! how hard it is driven.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Binding, ButtonMode, Control, ControlKind, SlotRole};
use frame::surface::widgets::Builder;
use parameters::Parameter;

use crate::eclipse::{self, Screen, Theme, number, set};
use crate::eclipse_deck::{Deck, Room, finish, ground};
use crate::eclipse_levels::{Levels, one_row};
use crate::eclipse_menu::Above;
use crate::eclipse_sound::{DEEP, MARKS, Sound};
use crate::kit::Sheet;
use crate::{Drawn, Pro, ProFile};

/// A file it holds: the action's name, what it is, its endings, and the
/// field of the block's state it goes in (`None`: the block's own file).
type Held = (&'static str, &'static str, &'static [&'static str], Option<&'static str>);

/// The lines of an amp's and a cabinet's picture, Hz.
pub(crate) const MIDDLE_LINES: [(f64, &str); 8] = [
    (50.0, ""),
    (100.0, "100"),
    (200.0, ""),
    (500.0, ""),
    (1000.0, "1k"),
    (2000.0, ""),
    (5000.0, ""),
    (10_000.0, "10k"),
];

struct Kind {
    effect: &'static str,
    ns: &'static str,
    name: &'static str,
    description: &'static str,
    schema: u32,
    look: Theme,
    parameters: Vec<Parameter>,
    knobs: &'static [(&'static str, &'static str)],
    files: &'static [Held],
}

/// The amp's own look: a capture and its cabinet.
#[must_use]
pub fn amp_sim() -> Pro {
    face(&Kind {
        effect: "amp-sim",
        ns: "amp",
        name: "Amp",
        description: "Every part of the amp: its capture and its cabinet, the sound before and after them, how hard it is driven and how loud it comes out.",
        schema: effect_schemas::AMP_SIM_VERSION,
        look: crate::eclipse_bass::LOOK,
        parameters: amp_sim::parameters(),
        knobs: &[(amp_sim::id::INPUT, "Input"), (amp_sim::id::OUTPUT, "Output")],
        files: &[
            ("choose_amp", "Amp", &["nam"], Some("amp")),
            ("choose_cab", "Cabinet", &["wav"], Some("cab")),
        ],
    })
}

/// The capture player's.
#[must_use]
pub fn nam() -> Pro {
    face(&Kind {
        effect: "nam",
        ns: "nam",
        name: "Capture",
        description: "Every part of the capture player: the capture, the sound before and after it, how hard it is driven and how loud it comes out.",
        schema: effect_schemas::NAM_VERSION,
        look: crate::eclipse_bass::LOOK,
        parameters: nam::parameters(),
        knobs: &[(nam::id::INPUT, "Input"), (nam::id::OUTPUT, "Output")],
        files: &[("choose", "Capture", &["nam"], None)],
    })
}

/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
fn face(kind: &Kind) -> Pro {
    let id = format!("fts.{}.pro", kind.effect);
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(kind.ns, kind.parameters.clone());
        let mut scene = plugin_faces::face::canvas(kind.name, |b, root| build(b, one_row(Room::new(screen)), root, &mut sheet, kind));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, &id), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    Pro {
        effect: kind.effect,
        name: kind.name,
        description: kind.description,
        schema: kind.schema,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::sound(&format!("{id} strip"), kind.ns, kind.look, 16_000.0),
        ],
        phone: None,
        controls: sheet.controls,
        views: sheet.views,
        meters: [("before", "spectrum_input"), ("after", "spectrum"), ("out", "output")]
            .map(|(address, feed)| (format!("{}/{address}", kind.ns), feed.to_string()))
            .into(),
        files: kind
            .files
            .iter()
            .map(|(key, label, accepts, state)| ProFile {
                key: format!("{}/{key}", kind.ns),
                label,
                accepts,
                state: *state,
            })
            .collect(),
        power: Some(format!("{}/on", kind.ns)),
    }
}

fn build(b: &mut Builder<'_>, g: Room, root: NodeId, sheet: &mut Sheet, kind: &Kind) {
    let look = kind.look;
    let zero = g.head + g.on.pick(104.0, 128.0);
    let levels = Levels {
        look,
        ns: kind.ns,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: DEEP,
        zoom: None,
    };
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: 30.0,
        high: 16_000.0,
    };
    ground(b, look, g, root);
    levels.lines(b, root, &MARKS);
    sound.lines(b, root, &MIDDLE_LINES);
    levels.scale(b, root, &MARKS);

    // What moves.
    sound.both(b, root, "before", "after");
    sound.output(b, root, "out");
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    let mut deck = Deck {
        look,
        room: g,
        sheet,
        above,
    };
    deck.dark(b, root);

    // And what stands still over it.
    let (wide, tall, apart) = (g.on.pick(400.0, 480.0), g.on.pick(56.0, 68.0), 16.0);
    let all = wide * kind.files.len() as f64 + apart * (kind.files.len() - 1) as f64;
    for (i, (key, name, ..)) in kind.files.iter().enumerate() {
        let x = (g.right - all) / 2.0 + i as f64 * (wide + apart);
        let place = (x, g.head + g.on.pick(24.0, 28.0), wide, tall);
        file(b, look, root, (&format!("{}/{key}", kind.ns), name), place);
    }
    let apart = 0.24 * g.right;
    let first = g.right / 2.0 - apart * (kind.knobs.len() - 1) as f64 / 2.0;
    for (i, (id, name)) in kind.knobs.iter().enumerate() {
        let place = ((first + i as f64 * apart, g.row), g.big);
        let knob = deck.knob(b, root, (id, name, "dB"), place, number(1, true));
        b.controls.get_mut(&knob).expect("a knob").arc_from = Some(0.0);
    }
    let power = format!("{}/on", kind.ns);
    look.header(b, root, g.on, kind.name, &power);
    let heading = look.window(b, root, g.on, kind.name);
    look.rest(b, heading, g.on);
    look.footer(b, root, g.on);
    finish(b, g, root, above);
}

/// What it has loaded: its name, large, on a button that asks for another.
pub(crate) fn file(b: &mut Builder<'_>, look: Theme, parent: NodeId, (key, name): (&str, &str), (x, y, w, h): (f64, f64, f64, f64)) {
    let root = b.add(parent, draw::frame(name, x, y, w, h));
    look.raised(b, root, (w, h));
    let quiet = set(11.0, 450.0, eclipse::DIM, TextAlign::Center);
    eclipse::text(b, root, "what it is", name, (w / 2.0, h * 0.27), w - 40.0, quiet);
    let shown = b.add(root, draw::frame("loaded", 0.0, 0.0, w, h));
    let loud = set(16.0, 550.0, eclipse::BRIGHT, TextAlign::Center);
    let value = eclipse::text(b, shown, "name", "None", (w / 2.0, h * 0.64), w - 40.0, loud);
    let control = Control::new(ControlKind::Readout).bound(Binding::param(format!("{key}/name")));
    b.controls.insert(shown, control.slot(SlotRole::Value, value.0));
    let press = b.add(root, draw::frame("Choose", 0.0, 0.0, w, h));
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).bound(Binding::action(key.to_string()));
    b.controls.insert(press, control);
}
