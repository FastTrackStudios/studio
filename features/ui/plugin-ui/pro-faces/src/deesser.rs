//! The de-esser's Pro: the spectrum it listens to with the detection band,
//! the reduction over time, then its detection, band, channels, key and
//! monitor, and every knob.

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::proto::Binding;
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, FAINT, GROUND, Sheet};

const NS: &str = "deesser";
const W: f64 = 1000.0;
const H: f64 = 540.0;
const POWER: &str = "deesser/on";

/// The de-esser's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn deesser() -> Pro {
    let mut sheet = Sheet::new(NS, deesser::parameters());
    let scene = plugin_faces::face::canvas("De-esser Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.de-esser.pro");
    Pro {
        effect: "de-esser",
        name: "De-esser",
        description: "Every part of the de-esser: what it listens to and how, the band it works on, the key and what you monitor, with the spectrum and the reduction live.",
        schema: effect_schemas::DEESSER_VERSION,
        scene,
        size: (W, H),
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/spectrum"), "spectrum".into()),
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

    kit::label(b, page, "DE-ESSER", (16.0, 15.0, 100.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "DETECTION", (118.0, 17.0, 80.0), 8.5, FAINT, TextAlign::Left);
    kit::segments(b, sheet, page, "mode", (192.0, 10.0, 240.0, 28.0), &[]);
    kit::label(b, page, "POWER", (866.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (930.0, 10.0, 58.0, 28.0));

    let spectrum = Place::new("Spectrum")
        .size(600.0)
        .bind(Binding::stream(format!("{NS}/spectrum")))
        .options(&["h=250", "floor=-90", "ceiling=0", &format!("color={ACCENT}")]);
    let id = frame::surface::kit::place(b, page, "viz.spectrum", &spectrum).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, 12.0, 52.0);
    let history = Place::new("Reduction")
        .size(250.0)
        .bind(Binding::stream(format!("{NS}/gr_history")))
        .options(&["h=250", "range=24", "len=240"]);
    let id = frame::surface::kit::place(b, page, "viz.gr_history", &history).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, 620.0, 52.0);

    let levels = kit::section(b, page, "Levels", (878.0, 52.0, 110.0, 250.0));
    let bars: [(&str, &str, bool, &str); 3] = [
        ("IN", "deesser/in", false, ACCENT),
        ("GR", "deesser/gr", true, kit::RED),
        ("OUT", "deesser/out", false, kit::AMBER),
    ];
    for (at, (name, stream, reduction, color)) in bars.iter().enumerate() {
        let x = 14.0 + at as f64 * 32.0;
        kit::meter(b, levels, stream, Some(0), (x, 28.0, 12.0, 190.0), color, *reduction);
        kit::label(b, levels, name, (x - 8.0, 222.0, 30.0), 8.0, kit::DIM, TextAlign::Left);
    }

    let main = kit::section(b, page, "De-essing", (12.0, 310.0, 976.0, 116.0));
    let knobs: [(&str, &str); 8] = [
        ("threshold", "Threshold"),
        ("range", "Range"),
        ("split", "Split"),
        ("hp", "High-pass"),
        ("lp", "Low-pass"),
        ("lookahead", "Lookahead"),
        ("link", "Stereo Link"),
        ("output", "Output"),
    ];
    let step = 976.0 / knobs.len() as f64;
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, main, id, short, (step * (at as f64 + 0.5), 46.0), 42.0);
    }

    let routing = kit::section(b, page, "Band · channels · key · monitor", (12.0, 434.0, 976.0, 94.0));
    let rows: [(&str, &str, f64, f64); 5] = [
        ("band", "PROCESSING", 12.0, 190.0),
        ("channel", "CHANNELS", 214.0, 220.0),
        ("key", "SIDECHAIN", 446.0, 160.0),
        ("monitor", "MONITOR", 618.0, 200.0),
        ("oversampling", "OVERSAMPLING", 830.0, 134.0),
    ];
    for (id, legend, x, w) in rows {
        kit::label(b, routing, legend, (x, 24.0, w), 8.0, FAINT, TextAlign::Left);
        kit::segments(b, sheet, routing, id, (x, 38.0, w, 26.0), &[]);
    }
}
