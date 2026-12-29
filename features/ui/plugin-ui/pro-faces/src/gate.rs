//! The gate's Pro: its style (Classic or Drum) as the algorithm, the
//! picture (the keyed level scrolling past, the attenuation, the threshold
//! to drag), the drum source and the Drum style's own controls, the Classic
//! style's envelope and key.

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, FAINT, GROUND, Sheet};

const NS: &str = "gate";
const W: f64 = 1000.0;
const H: f64 = 560.0;
const POWER: &str = "gate/on";

/// The gate's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn gate() -> Pro {
    let mut sheet = Sheet::new(NS, gate::parameters());
    let scene = plugin_faces::face::canvas("Gate Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.gate.pro");
    Pro {
        effect: "gate",
        name: "Gate",
        description: "Every part of the gate: its style, the drum source it is voiced for, debleed and ghost notes, the Classic envelope and key, with the keyed level and the attenuation live.",
        schema: effect_schemas::GATE_VERSION,
        scene,
        size: (W, H),
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/in_history"), "input_history".into()),
            (format!("{NS}/gr_history"), "gain_reduction_history".into()),
            (format!("{NS}/in"), "input".into()),
            (format!("{NS}/out"), "output".into()),
            (format!("{NS}/gr"), "gain_reduction".into()),
        ],
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size { width: W, height: H };
    }
    let mut ground = draw::frame("Pro", 0.0, 0.0, W, H);
    ground.fills = vec![draw::solid(GROUND)];
    let page = b.add(root, ground);

    kit::label(b, page, "GATE", (16.0, 15.0, 80.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "STYLE", (88.0, 17.0, 60.0), 8.5, FAINT, TextAlign::Left);
    kit::segments(b, sheet, page, gate::id::STYLE, (140.0, 10.0, 220.0, 28.0), &[]);
    kit::label(b, page, "POWER", (866.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (930.0, 10.0, 58.0, 28.0));

    // The picture: frame's gate viz over the threshold the Pro writes too.
    let place = Place::new("Picture")
        .size(340.0)
        .options(&[&format!("ns={NS}"), "h=496", "gr_range=60", "len=300"]);
    let picture = frame::surface::kit::place(b, page, "viz.gate", &place).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, picture, 12.0, 52.0);
    sheet.take(gate::id::THRESHOLD);

    let levels = kit::section(b, page, "Levels", (364.0, 52.0, 120.0, 496.0));
    let bars: [(&str, &str, bool, &str); 3] = [
        ("IN", "gate/in", false, ACCENT),
        ("GR", "gate/gr", true, kit::RED),
        ("OUT", "gate/out", false, kit::AMBER),
    ];
    for (at, (name, stream, reduction, color)) in bars.iter().enumerate() {
        let x = 16.0 + at as f64 * 34.0;
        kit::meter(b, levels, stream, Some(0), (x, 30.0, 12.0, 300.0), color, *reduction);
        kit::label(b, levels, name, (x - 8.0, 336.0, 30.0), 8.0, kit::DIM, TextAlign::Left);
    }
    kit::knob(b, sheet, levels, gate::id::OUTPUT, "Output", (60.0, 410.0), 40.0);

    let drum = kit::section(b, page, "Drum", (492.0, 52.0, 496.0, 220.0));
    kit::label(b, drum, "SOURCE", (12.0, 22.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, drum, gate::id::MODE, (12.0, 34.0, 472.0, 26.0), &[]);
    let knobs: [(&str, &str); 3] = [
        (gate::id::REDUCTION, "Reduction"),
        (gate::id::LENGTH, "Length"),
        (gate::id::DEBLEED, "Debleed"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, drum, id, short, (64.0 + at as f64 * 120.0, 120.0), 46.0);
    }
    kit::toggle(b, sheet, drum, gate::id::GHOST, "GHOST NOTES", (392.0, 104.0, 92.0, 30.0));

    let classic = kit::section(b, page, "Classic", (492.0, 280.0, 496.0, 268.0));
    kit::label(b, classic, "KEY", (12.0, 22.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, classic, gate::id::KEY, (12.0, 34.0, 200.0, 26.0), &[]);
    kit::toggle(b, sheet, classic, gate::id::SIDECHAIN, "SIDECHAIN", (224.0, 34.0, 100.0, 26.0));
    let knobs: [(&str, &str); 5] = [
        (gate::id::ATTACK, "Attack"),
        (gate::id::HOLD, "Hold"),
        (gate::id::RELEASE, "Release"),
        (gate::id::RANGE, "Range"),
        (gate::id::HYSTERESIS, "Hysteresis"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, classic, id, short, (52.0 + at as f64 * 98.0, 140.0), 42.0);
    }
}
