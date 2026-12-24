//! Live pitch correction's Pro: how far the voice is from the note and how
//! far what's played is, over the last seconds; who sings; the key and the
//! scale; and how it's brought there.

use frame::document::proto::{CornerRadii, Node, NodeId, NodeKind, Size, Stroke, StrokeCap, StrokeJoin, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Binding, Control, ControlKind, PlotRange, PlotStyle, SlotRole};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, DIM, FAINT, GROUND, LINE, Sheet, WELL};

const NS: &str = "tune";
const W: f64 = 1000.0;
const H: f64 = 560.0;
const POWER: &str = "tune/on";
/// Cents either side of the note the trace shows.
const REACH: f64 = 100.0;

/// Live pitch correction's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn pitch_correction() -> Pro {
    let mut sheet = Sheet::new(NS, pitch_correction::parameters());
    let scene = plugin_faces::face::canvas("Pitch Correction Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.pitch-correction.pro");
    Pro {
        effect: "pitch-correction",
        name: "Pitch Correction",
        description: "Every part of live pitch correction: who sings, the key and scale, how fast and how much a note is brought in, the voice's colour and the delay, with the pitch sung and the pitch played live.",
        schema: effect_schemas::PITCH_CORRECTION_VERSION,
        scene,
        size: (W, H),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/sung"), "pitch_sung"),
            (format!("{NS}/played"), "pitch_played"),
            (format!("{NS}/in"), "input"),
            (format!("{NS}/out"), "output"),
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

    kit::label(b, page, "PITCH CORRECTION", (16.0, 15.0, 160.0), 12.0, ACCENT, TextAlign::Left);
    kit::segments(b, sheet, page, "voice", (184.0, 10.0, 400.0, 28.0), &[]);
    kit::label(b, page, "LATENCY", (610.0, 17.0, 60.0), 8.5, FAINT, TextAlign::Right);
    kit::segments(b, sheet, page, "latency", (680.0, 10.0, 140.0, 28.0), &[]);
    kit::label(b, page, "POWER", (866.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (930.0, 10.0, 58.0, 28.0));

    trace(b, page, (12.0, 48.0, 812.0, 210.0));
    let levels = kit::section(b, page, "Levels", (832.0, 48.0, 156.0, 210.0));
    kit::levels(b, levels, NS, (22.0, 30.0, 140.0));

    let key = kit::section(b, page, "Key and scale", (12.0, 266.0, 976.0, 142.0));
    kit::grid(b, sheet, key, "key", (12.0, 26.0, 952.0, 34.0), 12);
    kit::grid(b, sheet, key, "scale", (12.0, 68.0, 952.0, 62.0), 7);

    let main = kit::section(b, page, "Correction", (12.0, 416.0, 976.0, 132.0));
    let knobs = [
        ("speed", "Speed"),
        ("humanise", "Humanise"),
        ("amount", "Amount"),
        ("formant", "Formant"),
        ("reference", "Reference"),
        ("mix", "Mix"),
        ("output", "Output"),
    ];
    let step = 976.0 / knobs.len() as f64;
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, main, id, short, (step * (at as f64 + 0.5), 56.0), 52.0);
    }
}

/// The pitch sung and the pitch played, in cents from the note, which is the
/// line across the middle.
fn trace(b: &mut Builder<'_>, page: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    let mut well = draw::frame("Pitch", x, y, w, h);
    well.fills = vec![draw::solid(WELL)];
    well.corner_radii = CornerRadii::uniform(6.0);
    let well = b.add(page, draw::stroked(well, LINE, 1.0));
    let (left, top, wide, tall) = (44.0, 12.0, w - 56.0, h - 24.0);
    for cents in [-100, -50, 0, 50, 100] {
        let at = top + tall * (0.5 - f64::from(cents) / (2.0 * REACH));
        b.add(
            well,
            draw::rect(
                "line",
                left,
                at - 0.5,
                wide,
                1.0,
                draw::solid(if cents == 0 { FAINT } else { LINE }),
            ),
        );
        let said = if cents > 0 {
            format!("+{cents}")
        } else {
            cents.to_string().replace('-', "−")
        };
        kit::label(b, well, &said, (0.0, at - 6.0, 36.0), 9.0, DIM, TextAlign::Right);
    }
    for (stream, name, color, weight, from) in [("sung", "SUNG", AMBER, 1.4, 0.0), ("played", "PLAYED", ACCENT, 2.0, 52.0)] {
        let frame = b.add(well, draw::frame(name, left, top, wide, tall));
        let mut line = Node::new(NodeKind::Vector, "line");
        line.size = Size { width: wide, height: tall };
        line.stroke = Stroke {
            paints: vec![draw::solid(color)],
            weight,
            cap: StrokeCap::Round,
            join: StrokeJoin::Round,
            ..Stroke::default()
        };
        let line = b.add(frame, line);
        let control = Control::new(ControlKind::Plot {
            style: PlotStyle::Line,
            x: Axis::Time { len: 240 },
            y: PlotRange::linear(-REACH, REACH),
        })
        .bound(Binding::stream(format!("{NS}/{stream}")))
        .slot(SlotRole::Trace, line.0);
        b.controls.insert(frame, control);
        kit::label(b, well, name, (left + 8.0 + from, top + 4.0, 48.0), 8.5, color, TextAlign::Left);
    }
}
