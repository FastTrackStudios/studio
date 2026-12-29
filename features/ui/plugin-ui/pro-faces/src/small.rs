//! The Pros of the effects with a handful of controls: the limiter, the
//! transient designer, the amp simulator, the capture player and the
//! cabinet. Each is its knobs, large, with the block's levels in and out
//! (the chain's taps either side of it: none of these engines meters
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
    /// A line under the knobs.
    note: &'static str,
    /// Its file pickers: the action's name after the namespace, the label,
    /// the extensions, and the state field the file goes in (`None`: the
    /// block's asset).
    files: &'static [(&'static str, &'static str, &'static [&'static str], Option<&'static str>)],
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
    for (at, (key, label, _, _)) in layout.files.iter().enumerate() {
        kit::file_picker(
            b,
            main,
            &format!("{}/{key}", layout.ns),
            label,
            (20.0 + at as f64 * 376.0, 200.0, 364.0, 52.0),
        );
    }
    if !layout.note.is_empty() {
        kit::label(b, main, layout.note, (20.0, 266.0, 740.0), 10.0, DIM, TextAlign::Left);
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
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{}/in", layout.ns), "input".into()),
            (format!("{}/out", layout.ns), "output".into()),
        ],
        files: layout
            .files
            .iter()
            .map(|(key, label, accepts, state)| crate::ProFile {
                key: format!("{}/{key}", layout.ns),
                label,
                accepts,
                state: *state,
            })
            .collect(),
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
        note: "",
        files: &[],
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
        note: "",
        files: &[],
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

/// The amp simulator's Pro: its capture's trims.
#[must_use]
pub fn amp_sim() -> Pro {
    let layout = Layout {
        ns: "amp",
        title: "AMP",
        section: "Trims",
        knobs: &[(amp_sim::id::INPUT, "Input"), (amp_sim::id::OUTPUT, "Output")],
        toggles: &[],
        note: "The amp is a NAM capture and its cabinet an impulse response: choose each above. Input drives the capture; output trims after it.",
        files: &[
            ("choose_amp", "Amp capture", &["nam"], Some("amp")),
            ("choose_cab", "Cabinet", &["wav"], Some("cab")),
        ],
    };
    pro(
        "amp-sim",
        "Amp",
        "Every part of the amp simulator: the input into its capture and the output after it. The amp and its cabinet are files the block holds, not parameters.",
        effect_schemas::AMP_SIM_VERSION,
        &layout,
        amp_sim::parameters(),
    )
}

/// The capture player's Pro: its trims.
#[must_use]
pub fn nam() -> Pro {
    let layout = Layout {
        ns: "nam",
        title: "CAPTURE",
        section: "Trims",
        knobs: &[(nam::id::INPUT, "Input"), (nam::id::OUTPUT, "Output")],
        toggles: &[],
        note: "The capture is a NAM file: choose it above. Input drives it; output trims after it.",
        files: &[("choose", "Capture", &["nam"], None)],
    };
    pro(
        "nam",
        "Capture",
        "Every part of the capture player: the input into the capture and the output after it. The capture is a file the block holds, not a parameter.",
        effect_schemas::NAM_VERSION,
        &layout,
        nam::parameters(),
    )
}

/// The cabinet's Pro: its level.
#[must_use]
pub fn cab() -> Pro {
    let layout = Layout {
        ns: "cab",
        title: "CABINET",
        section: "Level",
        knobs: &[(amp_sim::cab::id::LEVEL, "Level")],
        toggles: &[],
        note: "The cabinet is an impulse response, played as it is: choose it above. Level trims after it.",
        files: &[("choose", "Impulse response", &["wav"], None)],
    };
    pro(
        "cab",
        "Cabinet",
        "Every part of the cabinet: the level after its impulse response. The response is a file the block holds, not a parameter.",
        effect_schemas::CAB_VERSION,
        &layout,
        amp_sim::cab::parameters(),
    )
}
