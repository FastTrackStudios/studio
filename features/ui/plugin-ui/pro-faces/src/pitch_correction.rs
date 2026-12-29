//! Live pitch correction's Pro: how far the voice is from the note and how
//! far what's played is, over the last seconds; who sings; the key and the
//! scale; and how it's brought there.

use frame::document::proto::{CornerRadii, Node, NodeId, NodeKind, Size, Stroke, StrokeCap, StrokeJoin, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Binding, ButtonMode, Control, ControlKind, PlotRange, PlotStyle, SlotRole, ValueFormat};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, DIM, FAINT, GROUND, LINE, Sheet, TEXT, WELL};

const NS: &str = "tune";
const W: f64 = 1000.0;
const H: f64 = 630.0;
const POWER: &str = "tune/on";
/// Whether each note is on, C first.
const KEY_FEEDS: [&str; 12] = [
    "pitch_key_0",
    "pitch_key_1",
    "pitch_key_2",
    "pitch_key_3",
    "pitch_key_4",
    "pitch_key_5",
    "pitch_key_6",
    "pitch_key_7",
    "pitch_key_8",
    "pitch_key_9",
    "pitch_key_10",
    "pitch_key_11",
];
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
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: [
            (format!("{NS}/sung"), "pitch_sung".into()),
            (format!("{NS}/played"), "pitch_played".into()),
            (format!("{NS}/sung-note"), "note_sung".into()),
            (format!("{NS}/aimed-note"), "note_aimed".into()),
            (format!("{NS}/pull"), "pitch_pull".into()),
            (format!("{NS}/in"), "input".into()),
            (format!("{NS}/out"), "output".into()),
        ]
        .into_iter()
        .chain(
            KEY_FEEDS
                .iter()
                .enumerate()
                .map(|(at, feed)| (format!("{NS}/key-{at}"), (*feed).to_string())),
        )
        .collect(),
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
    kit::segments(b, sheet, page, "latency", (600.0, 10.0, 220.0, 28.0), &[]);
    kit::label(b, page, "POWER", (866.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (930.0, 10.0, 58.0, 28.0));

    trace(b, page, (12.0, 48.0, 632.0, 190.0));
    let now = kit::section(b, page, "Now", (652.0, 48.0, 172.0, 190.0));
    let shown = [
        ("SUNG", "sung-note", AMBER, note()),
        ("GOES TO", "aimed-note", ACCENT, note()),
        (
            "MOVED",
            "pull",
            TEXT,
            ValueFormat {
                decimals: Some(0),
                unit: Some(" ct".into()),
                sign: true,
                ..ValueFormat::default()
            },
        ),
    ];
    for (at, (legend, stream, color, format)) in shown.into_iter().enumerate() {
        reading(b, now, legend, stream, color, format, 28.0 + 53.0 * at as f64);
    }
    let levels = kit::section(b, page, "Levels", (832.0, 48.0, 156.0, 190.0));
    kit::levels(b, levels, NS, (22.0, 30.0, 122.0));

    let key = kit::section(b, page, "Key and scale", (12.0, 246.0, 976.0, 236.0));
    kit::segments(b, sheet, key, "target", (664.0, 6.0, 300.0, 26.0), &[]);
    kit::grid(b, sheet, key, "key", (12.0, 38.0, 952.0, 32.0), 12);
    kit::grid(b, sheet, key, "scale", (12.0, 78.0, 952.0, 56.0), 7);
    keys(b, sheet, key, (12.0, 142.0, 952.0, 84.0));

    let main = kit::section(b, page, "Correction", (12.0, 490.0, 976.0, 128.0));
    let knobs = [
        ("speed", "Speed"),
        ("humanise", "Humanise"),
        ("vibrato", "Vibrato"),
        ("amount", "Amount"),
        ("formant", "Formant"),
        ("reference", "Reference"),
        ("mix", "Mix"),
        ("output", "Output"),
    ];
    let step = 976.0 / knobs.len() as f64;
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, main, id, short, (step * (at as f64 + 0.5), 56.0), 50.0);
    }
}

/// A note by its name, and a dash while there's none.
fn note() -> ValueFormat {
    ValueFormat::note().mark(-1.0, "–")
}

/// A big value read live, its legend beside it.
fn reading(b: &mut Builder<'_>, parent: NodeId, legend: &str, stream: &str, color: &str, format: ValueFormat, y: f64) {
    let root = b.add(parent, draw::frame(legend, 12.0, y, 148.0, 46.0));
    kit::label(b, root, legend, (0.0, 17.0, 56.0), 8.5, DIM, TextAlign::Left);
    let value = b.add(root, draw::text("value", "–", 56.0, 4.0, 92.0, 28.0, color, TextAlign::Right));
    let control = Control::new(ControlKind::Readout)
        .bound(Binding::stream(format!("{NS}/{stream}")))
        .formatted(format)
        .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
}

/// The twelve notes as big keys, the black ones darker: lit where the voice
/// may go, brightest where it's going; press one to put it on or off
/// whatever the key says.
fn keys(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    let row = b.add(parent, draw::frame("Notes", x, y, w, h));
    let each = w / 12.0;
    let switches = &pitch_correction::parameters()[pitch_correction::SWITCHES..];
    for (at, switch) in switches.iter().enumerate() {
        let black = matches!(at, 1 | 3 | 6 | 8 | 10);
        let mut key = draw::frame(&switch.name, at as f64 * each + 2.0, 0.0, each - 4.0, h);
        key.fills = vec![draw::solid(if black { GROUND } else { LINE })];
        key.corner_radii = CornerRadii::uniform(5.0);
        b.add(row, draw::stroked(key, LINE, 1.0));
    }
    for at in 0..switches.len() {
        let on = b.add(row, draw::frame("on", at as f64 * each + 2.0, 0.0, each - 4.0, h));
        let mut lit = draw::rect("lit", 1.0, 1.0, each - 6.0, h - 2.0, draw::solid(&format!("{ACCENT}90")));
        lit.corner_radii = CornerRadii::uniform(4.0);
        let lit = b.add(on, draw::stroked(lit, ACCENT, 1.5));
        let control = Control::new(ControlKind::Readout)
            .bound(Binding::stream(format!("{NS}/key-{at}")))
            .slot(SlotRole::Glow, lit.0);
        b.controls.insert(on, control);
    }
    for (at, switch) in switches.iter().enumerate() {
        let id = pitch_correction::SWITCH_IDS[at];
        sheet.take(id);
        let press = b.add(row, draw::frame(id, at as f64 * each + 2.0, 0.0, each - 4.0, h));
        b.add(
            press,
            draw::text("name", &switch.name, 0.0, 16.0, each - 4.0, 22.0, TEXT, TextAlign::Center),
        );
        let value = b.add(
            press,
            draw::text("value", "", 0.0, h - 24.0, each - 4.0, 10.0, DIM, TextAlign::Center),
        );
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
            .bound(Binding::param(sheet.address(id)))
            .slot(SlotRole::Value, value.0);
        b.controls.insert(press, control);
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
