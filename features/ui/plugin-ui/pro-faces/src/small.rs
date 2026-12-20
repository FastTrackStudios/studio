//! The Pros of the effects with a handful of controls: the limiter and the
//! transient designer. Each is its knobs, large, with the block's levels in
//! and out (the chain's taps either side of it: neither engine meters
//! itself).

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::draw;
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, DIM, FAINT, GROUND, Sheet};

/// A small Pro: `title` across the top, `knobs` in a row, `toggles` beside
/// them, the levels in and out at the right.
struct Layout {
    ns: &'static str,
    title: &'static str,
    knobs: &'static [(&'static str, &'static str)],
    toggles: &'static [(&'static str, &'static str)],
    section: &'static str,
}

const W: f64 = 960.0;
const H: f64 = 360.0;

fn build(b: &mut Builder<'_>, root: NodeId, sheet: &mut Sheet, layout: &Layout) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size { width: W, height: H };
    }
    let mut ground = draw::frame("Pro", 0.0, 0.0, W, H);
    ground.fills = vec![draw::solid(GROUND)];
    let page = b.add(root, ground);
    let power = format!("{}/on", layout.ns);
    kit::label(b, page, layout.title, (16.0, 15.0, 200.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (826.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, &power, (890.0, 10.0, 58.0, 28.0));

    let main = kit::section(b, page, layout.section, (12.0, 52.0, 780.0, 296.0));
    let step = 780.0 / layout.knobs.len() as f64;
    for (at, (id, short)) in layout.knobs.iter().enumerate() {
        kit::knob(b, sheet, main, id, short, (step * (at as f64 + 0.5), 120.0), 64.0);
    }
    for (at, (id, legend)) in layout.toggles.iter().enumerate() {
        kit::toggle(b, sheet, main, id, legend, (20.0 + at as f64 * 150.0, 244.0, 136.0, 32.0));
    }

    let levels = kit::section(b, page, "Levels", (800.0, 52.0, 148.0, 296.0));
    let input = format!("{}/in", layout.ns);
    let output = format!("{}/out", layout.ns);
    let bars: [(&str, &str, Option<u8>, &str); 4] = [
        ("IN", &input, Some(0), ACCENT),
        ("", &input, Some(1), ACCENT),
        ("OUT", &output, Some(0), AMBER),
        ("", &output, Some(1), AMBER),
    ];
    let mut x = 22.0;
    for (name, stream, channel, color) in bars {
        kit::meter(b, levels, stream, channel, (x, 28.0, 12.0, 230.0), color, false);
        if !name.is_empty() {
            kit::label(b, levels, name, (x - 4.0, 264.0, 40.0), 8.0, DIM, TextAlign::Left);
        }
        x += if channel == Some(0) { 16.0 } else { 40.0 };
    }
}

fn pro(
    effect: &'static str,
    name: &'static str,
    description: &'static str,
    schema: u32,
    layout: &Layout,
    parameters: Vec<parameters::Parameter>,
) -> Pro {
    let mut sheet = Sheet::new(layout.ns, parameters);
    let scene = plugin_faces::face::canvas(&format!("{name} Pro"), |b, root| build(b, root, &mut sheet, layout));
    let scene = plugin_faces::face::stable_ids(scene, &format!("fts.{effect}.pro"));
    Pro {
        effect,
        name,
        description,
        schema,
        scene,
        size: (W, H),
        controls: sheet.controls,
        meters: vec![(format!("{}/in", layout.ns), "input"), (format!("{}/out", layout.ns), "output")],
        power: Some(format!("{}/on", layout.ns)),
    }
}

/// The limiter's Pro.
#[must_use]
pub fn limiter() -> Pro {
    let layout = Layout {
        ns: "limiter",
        title: "LIMITER",
        section: "Limiting",
        knobs: &[
            (limiter::id::INPUT, "Input"),
            (limiter::id::CEILING, "Ceiling"),
            (limiter::id::RELEASE, "Release"),
            (limiter::id::CHARACTER, "Character"),
        ],
        toggles: &[(limiter::id::TRUE_PEAK, "TRUE PEAK")],
    };
    pro(
        "limiter",
        "Limiter",
        "Every part of the limiter: input against the ceiling, release, the ceiling stage's character, true peak.",
        effect_schemas::LIMITER_VERSION,
        &layout,
        limiter::parameters(),
    )
}

/// The transient designer's Pro.
#[must_use]
pub fn transient() -> Pro {
    let layout = Layout {
        ns: "transient",
        title: "TRANSIENT",
        section: "Attack · sustain",
        knobs: &[
            (transient::id::ATTACK, "Attack"),
            (transient::id::ATTACK_TIME, "Attack time"),
            (transient::id::SUSTAIN, "Sustain"),
            (transient::id::SUSTAIN_TIME, "Sustain time"),
            (transient::id::KEY_WINDOW, "Key window"),
            (transient::id::OUTPUT, "Output"),
        ],
        toggles: &[],
    };
    pro(
        "transient",
        "Transient",
        "Every part of the transient designer: the attack's and the sustain's gain and time, the keyed window, the output.",
        effect_schemas::TRANSIENT_VERSION,
        &layout,
        transient::parameters(),
    )
}
