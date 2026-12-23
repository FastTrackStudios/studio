//! The EQ's Pro, after Pro-Q: the model across the top, the interactive
//! graph at the centre (24 band handles over the live spectrum, frame's
//! `viz.eq_graph`), the selected band's every control below it, the
//! stage's output and phase beside that, and the selected hardware
//! model's own controls at the bottom.
//!
//! The graph's band addresses are its own (`eq/b{n}_freq`, a template over
//! the bands); each is mapped to the contract's (`freq_3`) through a law
//! where the units differ. What the graph has and the contract lacks (a
//! band's name, the analyser's layers) is the face's own.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::proto::{ControlKind, Source};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Taper, Unit};

use crate::Pro;
use crate::kit::{self, ACCENT, FAINT, GROUND, Sheet};

const NS: &str = "eq";
const W: f64 = 1200.0;
const H: f64 = 824.0;
const POWER: &str = "eq/on";
const MODEL: &str = "eq/model";
const SHOWING: &str = "eq/band_view";
/// The graph's height.
const GRAPH_H: f64 = 380.0;

/// The shapes frame's EQ graph draws, by its `b{n}_shape` index: the
/// contract's first ten, in its order (its last three it can't draw).
const GRAPH_SHAPES: usize = 10;
/// The graph's slope steps (`b{n}_slope`), the contract's slope values.
const SLOPES: &[&str] = &[
    "0 dB/oct",
    "6 dB/oct",
    "12 dB/oct",
    "18 dB/oct",
    "24 dB/oct",
    "30 dB/oct",
    "36 dB/oct",
    "48 dB/oct",
    "72 dB/oct",
    "96 dB/oct",
    "Brickwall",
];

/// The EQ's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn eq() -> Pro {
    let mut sheet = Sheet::new(NS, eq::parameters());
    let scene = plugin_faces::face::canvas("EQ Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.eq.pro");
    Pro {
        effect: "eq",
        name: "EQ",
        description: "Every part of the EQ: 24 bands on the graph over the live spectrum, each band's shape, slope, placement, dynamics, spectral and side-chain controls, the output, phase and the hardware models' own.",
        schema: effect_schemas::EQ_VERSION,
        scene,
        size: (W, H),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/spectrum"), "spectrum"),
            (format!("{NS}/spectrum_pre"), "spectrum_input"),
            (format!("{NS}/sidechain"), "spectrum_sidechain"),
        ],
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, root: NodeId, sheet: &mut Sheet) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = frame::document::proto::Size { width: W, height: H };
    }
    let mut ground = draw::frame("Pro", 0.0, 0.0, W, H);
    ground.fills = vec![draw::solid(GROUND)];
    let page = b.add(root, ground);

    header(b, sheet, page);
    graph(b, sheet, page, (12.0, 48.0, W - 24.0));
    band(b, sheet, page, (12.0, 440.0, 820.0, 214.0));
    output(b, sheet, page, (844.0, 440.0, 344.0, 214.0));
    hardware(b, sheet, page, (12.0, 666.0, 1176.0, 146.0));
}

fn header(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    kit::label(b, page, "EQ", (16.0, 15.0, 60.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "MODEL", (124.0, 17.0, 60.0), 8.5, FAINT, TextAlign::Left);
    let short = ["Parametric", "Pultec EQP-1A", "Neve 1073", "API 550A", "SSL E", "SSL G"];
    kit::segments(b, sheet, page, eq::id::MODEL, (188.0, 10.0, 860.0, 28.0), &short);
    kit::label(b, page, "POWER", (1066.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));
}

/// The graph: frame's EQ editor, its band addresses mapped to the
/// contract's bands, its display range to `db_range`.
fn graph(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, (x, y, w): (f64, f64, f64)) {
    for band in 0..eq::BANDS {
        map_band(sheet, band);
    }
    sheet.map("range", eq::id::DB_RANGE, contract(sheet, eq::id::DB_RANGE), "");
    for (layer, name, on) in [
        ("pre", "Input Analyser", true),
        ("post", "Output Analyser", true),
        ("ext", "Side-chain Analyser", false),
    ] {
        let id = format!("show_{layer}");
        sheet.local_as(&id, Parameter::toggle(ParameterId::name(id.as_str()), name, on));
    }
    let place = Place::new("Graph")
        .size(w)
        .options(&[&format!("ns={NS}"), &format!("h={GRAPH_H}"), &format!("bands={}", eq::BANDS)]);
    let id = frame::surface::kit::place(b, page, "viz.eq_graph", &place).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, x, y);
    without_names(b);
}

/// Band `band`'s graph addresses (`b{n}_*`), each writing its contract
/// parameter.
fn map_band(sheet: &mut Sheet, band: usize) {
    let n = band + 1;
    let id = |field: &str| eq::band_id(field, band);
    let (on, shape, _, _) = eq::band_default(band);
    let used = Parameter::toggle(ParameterId::name("used"), "Used", on);
    sheet.map(&format!("b{n}_used"), &id(eq::id::BAND_ON), used, "");
    for (field, own) in [
        (eq::id::BAND_FREQ, "freq"),
        (eq::id::BAND_GAIN, "gain"),
        (eq::id::BAND_PLACEMENT, "placement"),
        (eq::id::BAND_FOCUS, "focus"),
        (eq::id::BAND_DYN_RANGE, "dyn_range"),
    ] {
        let shown = contract(sheet, &id(field));
        sheet.map(&format!("b{n}_{own}"), &id(field), shown, "");
    }
    // The graph shows Pro-Q's Q; the contract holds √2 times it.
    let q = contract(sheet, &id(eq::id::BAND_Q));
    let shown_q = Parameter::new(
        ParameterId::name("q"),
        "Q",
        Unit::Number { decimals: 2 },
        q.min / eq::Q_SCALE,
        q.max / eq::Q_SCALE,
        q.default / eq::Q_SCALE,
    )
    .with_taper(Taper::Logarithmic);
    let q_law = format!("@linear{{slope {}, at 0}}", eq::Q_SCALE);
    sheet.map(&format!("b{n}_q"), &id(eq::id::BAND_Q), shown_q, &q_law);
    let graph_shapes = &eq::SHAPES[..GRAPH_SHAPES];
    let shape_choice = Parameter {
        default: shape as f64,
        ..Parameter::choice(ParameterId::name("shape"), "Shape", graph_shapes)
    };
    sheet.map(&format!("b{n}_shape"), &id(eq::id::BAND_SHAPE), shape_choice, &table(GRAPH_SHAPES));
    let slope = contract(sheet, &id(eq::id::BAND_SLOPE));
    let slope_choice = Parameter {
        default: slope.default,
        ..Parameter::choice(ParameterId::name("slope"), "Slope", SLOPES)
    };
    sheet.map(&format!("b{n}_slope"), &id(eq::id::BAND_SLOPE), slope_choice, &table(SLOPES.len()));
    // The graph's switch is on while the band sounds, the contract's while
    // it's bypassed.
    let sounds = Parameter::toggle(ParameterId::name("on"), "On", true);
    sheet.map(&format!("b{n}_on"), &id(eq::id::BAND_BYPASS), sounds, "@linear{slope -1, at 1}");
}

/// The contract's parameter `id`, as it is.
fn contract(sheet: &Sheet, id: &str) -> Parameter {
    sheet
        .parameters
        .iter()
        .find(|p| matches!(&p.id, ParameterId::Name(name) if name == id))
        .unwrap_or_else(|| panic!("no parameter {id}"))
        .clone()
}

/// `@table` from a choice's positions to the same numbers, `0…count-1`.
fn table(count: usize) -> String {
    let values: Vec<String> = (0..count).map(|v| v.to_string()).collect();
    format!("@table{{values ({})}}", values.join(" "))
}

/// The graph's band name fields: the contract keeps no band names, so
/// the field and its label are taken out.
fn without_names(b: &mut Builder<'_>) {
    let named: Vec<NodeId> = b
        .controls
        .iter()
        .filter(|(_, c)| {
            matches!(c.kind, ControlKind::TextField { .. })
                || c.binding
                    .as_ref()
                    .is_some_and(|binding| matches!(&binding.source, Source::Param { addr } if addr.0.ends_with("_name")))
        })
        .map(|(id, _)| *id)
        .collect();
    for id in named {
        b.controls.remove(&id);
        if let Some(n) = b.scene.node_mut(id) {
            n.visible = false;
        }
    }
}

/// The selected band's controls: every one of its fields, one band at a
/// time (the face's own selector picks which).
fn band(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Band", rect);
    let names: Vec<String> = (1..=eq::BANDS).map(|n| n.to_string()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    kit::local_segments(b, sheet, s, "band_view", "Band", &names, (10.0, 22.0, 800.0, 22.0));
    for band in 0..eq::BANDS {
        let n = band + 1;
        let mut shown = Vec::new();
        let own = |field: &str| format!("b{n}_{field}");
        let id = |field: &str| eq::band_id(field, band);
        let chips_y = 54.0;
        shown.push(kit::toggle_again(b, sheet, s, &own("used"), "ON", (10.0, chips_y, 50.0, 24.0)));
        shown.push(kit::cycle_again(b, sheet, s, &own("shape"), "SHAPE", (66.0, chips_y, 176.0, 24.0)));
        shown.push(kit::cycle_again(b, sheet, s, &own("slope"), "SLOPE", (248.0, chips_y, 152.0, 24.0)));
        let placement = kit::segments_again(
            b,
            sheet,
            s,
            &own("placement"),
            (406.0, chips_y, 220.0, 24.0),
            &["ST", "L", "R", "M", "S"],
        );
        // One well under every band's segments: a later band's would
        // cover the shown band's cells.
        if band > 0
            && let Some(row) = b.scene.node_mut(placement)
        {
            row.fills.clear();
            row.stroke.paints.clear();
        }
        shown.push(placement);
        shown.push(kit::toggle_again(b, sheet, s, &own("focus"), "FOCUS", (632.0, chips_y, 86.0, 24.0)));
        shown.push(kit::toggle(
            b,
            sheet,
            s,
            &id(eq::id::BAND_SPECTRAL),
            "SPECTRAL",
            (724.0, chips_y, 86.0, 24.0),
        ));

        let knob_y = 122.0;
        let size = 34.0;
        let step = 62.0;
        let at = |i: f64| (36.0 + i * step, knob_y);
        shown.push(kit::knob_again(b, sheet, s, &own("freq"), "Freq", at(0.0), size));
        shown.push(kit::knob_again(b, sheet, s, &own("gain"), "Gain", at(1.0), size));
        shown.push(kit::knob_again(b, sheet, s, &own("q"), "Q", at(2.0), size));
        shown.push(kit::knob_again(b, sheet, s, &own("dyn_range"), "Dyn Range", at(3.0), size));
        let rest: [(&str, &str); 6] = [
            (eq::id::BAND_DYN_THRESHOLD, "Threshold"),
            (eq::id::BAND_DYN_ATTACK, "Attack"),
            (eq::id::BAND_DYN_RELEASE, "Release"),
            (eq::id::BAND_SPECTRAL_DENSITY, "Density"),
            (eq::id::BAND_SIDE_LOW, "SC Low"),
            (eq::id::BAND_SIDE_HIGH, "SC High"),
        ];
        for (i, (field, short)) in rest.iter().enumerate() {
            shown.push(kit::knob(b, sheet, s, &id(field), short, at(4.0 + i as f64), size));
        }
        let toggles: [(&str, &str); 5] = [
            (eq::id::BAND_DYN_AUTO, "DYN AUTO"),
            (eq::id::BAND_DYN_RELATIVE, "RELATIVE"),
            (eq::id::BAND_DYN_KEY, "EXT KEY"),
            (eq::id::BAND_SIDE_FILTERED, "SC FILTER"),
            (eq::id::BAND_SPECTRAL_TILT, "SPEC TILT"),
        ];
        for (i, (field, text)) in toggles.iter().enumerate() {
            let (col, row) = ((i % 2) as f64, (i / 2) as f64);
            let rect = (632.0 + col * 92.0, 96.0 + row * 32.0, 86.0, 24.0);
            shown.push(kit::toggle(b, sheet, s, &id(field), text, rect));
        }
        shown.push(kit::toggle_again(b, sheet, s, &own("on"), "ACTIVE", (724.0, 160.0, 86.0, 24.0)));
        for root in shown {
            kit::only_when(b, root, SHOWING, band as f64);
        }
    }
}

/// The stage's own: output, pan, scale, character and phase.
fn output(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Output · Phase", rect);
    let knobs: [(&str, &str); 4] = [
        (eq::id::OUTPUT, "Output"),
        (eq::id::OUTPUT_PAN, "Pan"),
        (eq::id::GAIN_SCALE, "Scale"),
        (eq::id::TUNE_PEAK_Q, "Peak Q"),
    ];
    for (i, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (46.0 + i as f64 * 84.0, 52.0), 34.0);
    }
    let chips: [(&str, &str, f64, f64); 4] = [
        (eq::id::AUTO_GAIN, "AUTO GAIN", 10.0, 78.0),
        (eq::id::DELTA, "DELTA", 94.0, 70.0),
        (eq::id::AUTO_RANGE, "AUTO RANGE", 170.0, 84.0),
        (eq::id::PHASE_INVERT, "INVERT", 260.0, 74.0),
    ];
    for (id, text, x, w) in chips {
        kit::toggle(b, sheet, s, id, text, (x, 100.0, w, 24.0));
    }
    kit::segments(
        b,
        sheet,
        s,
        eq::id::OUTPUT_PAN_MID_SIDE,
        (10.0, 130.0, 128.0, 24.0),
        &["L/R", "M/S"],
    );
    kit::segments(b, sheet, s, eq::id::CHARACTER, (144.0, 130.0, 190.0, 24.0), &[]);
    kit::segments(
        b,
        sheet,
        s,
        eq::id::PHASE_MODE,
        (10.0, 160.0, 324.0, 24.0),
        &["Zero Latency", "Natural", "Linear"],
    );
    kit::cycle(b, sheet, s, eq::id::LINEAR_PHASE_RES, "RES", (10.0, 188.0, 160.0, 20.0));
    kit::cycle(b, sheet, s, eq::id::PROPORTIONAL_Q, "PROP Q", (176.0, 188.0, 158.0, 20.0));
}

/// The models' own controls, the selected model's shown.
fn hardware(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Model", rect);
    kit::label(
        b,
        s,
        "The selected model's own controls (Parametric: its bands are above, its analyser's here)",
        (rect.2 - 470.0, 6.0, 460.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    use eq::id;
    let parametric = Model {
        values: &[0.0],
        toggles: &[(id::ANALYZER_FREEZE, "FREEZE")],
        cycles: &[(id::ANALYZER_RESOLUTION, "WINDOW"), (id::ANALYZER_SPEED, "SPEED")],
        knobs: &[(id::ANALYZER_TILT, "Tilt")],
    };
    let pultec = Model {
        values: &[1.0],
        toggles: &[(id::PULTEC_EQ_IN, "EQ IN")],
        cycles: &[
            (id::PULTEC_LOW_FREQ, "LOW CPS"),
            (id::PULTEC_HIGH_BOOST_FREQ, "HIGH KCS"),
            (id::PULTEC_HIGH_ATTEN_FREQ, "ATTEN SEL"),
        ],
        knobs: &[
            (id::PULTEC_LOW_BOOST, "Low Boost"),
            (id::PULTEC_LOW_ATTEN, "Low Atten"),
            (id::PULTEC_HIGH_BOOST, "High Boost"),
            (id::PULTEC_BANDWIDTH, "Bandwidth"),
            (id::PULTEC_HIGH_ATTEN, "High Atten"),
            (id::PULTEC_DRIVE, "Drive"),
            (id::PULTEC_TRIM, "Trim"),
        ],
    };
    let neve = Model {
        values: &[2.0],
        toggles: &[(id::NEVE_EQ_IN, "EQ IN"), (id::NEVE_PHASE, "PHASE")],
        cycles: &[(id::NEVE_HPF, "HPF"), (id::NEVE_LOW_FREQ, "LOW"), (id::NEVE_MID_FREQ, "MID")],
        knobs: &[
            (id::NEVE_LOW_GAIN, "Low"),
            (id::NEVE_MID_GAIN, "Mid"),
            (id::NEVE_HIGH_GAIN, "High 12k"),
            (id::NEVE_DRIVE, "Drive"),
            (id::NEVE_TRIM, "Trim"),
        ],
    };
    let api = Model {
        values: &[3.0],
        toggles: &[(id::API_EQ_IN, "EQ IN")],
        cycles: &[(id::API_LOW_FREQ, "LOW"), (id::API_MID_FREQ, "MID"), (id::API_HIGH_FREQ, "HIGH")],
        knobs: &[
            (id::API_LOW_GAIN, "Low"),
            (id::API_MID_GAIN, "Mid"),
            (id::API_HIGH_GAIN, "High"),
            (id::API_DRIVE, "Drive"),
            (id::API_TRIM, "Trim"),
        ],
    };
    let ssl = Model {
        values: &[4.0, 5.0],
        toggles: &[(id::SSL_EQ_IN, "EQ IN")],
        cycles: &[],
        knobs: &[
            (id::SSL_HPF, "HPF"),
            (id::SSL_LPF, "LPF"),
            (id::SSL_LF_FREQ, "LF Freq"),
            (id::SSL_LF_GAIN, "LF"),
            (id::SSL_LMF_FREQ, "LMF Freq"),
            (id::SSL_LMF_GAIN, "LMF"),
            (id::SSL_HMF_FREQ, "HMF Freq"),
            (id::SSL_HMF_GAIN, "HMF"),
            (id::SSL_HF_FREQ, "HF Freq"),
            (id::SSL_HF_GAIN, "HF"),
            (id::SSL_DRIVE, "Drive"),
            (id::SSL_TRIM, "Trim"),
        ],
    };
    for model in [parametric, pultec, neve, api, ssl] {
        model.draw(b, sheet, s);
    }
}

/// One hardware model's controls and the `model` values that show them.
struct Model {
    values: &'static [f64],
    toggles: &'static [(&'static str, &'static str)],
    cycles: &'static [(&'static str, &'static str)],
    knobs: &'static [(&'static str, &'static str)],
}

impl Model {
    fn draw(&self, b: &mut Builder<'_>, sheet: &mut Sheet, s: NodeId) {
        let mut shown = Vec::new();
        for (i, (id, text)) in self.toggles.iter().enumerate() {
            shown.push(kit::toggle(b, sheet, s, id, text, (10.0, 26.0 + i as f64 * 32.0, 86.0, 24.0)));
        }
        for (i, (id, legend)) in self.cycles.iter().enumerate() {
            shown.push(kit::cycle(b, sheet, s, id, legend, (106.0, 26.0 + i as f64 * 32.0, 200.0, 24.0)));
        }
        let (first, step) = if self.cycles.is_empty() { (150.0, 85.0) } else { (362.0, 90.0) };
        for (i, (id, short)) in self.knobs.iter().enumerate() {
            shown.push(kit::knob(b, sheet, s, id, short, (first + i as f64 * step, 64.0), 36.0));
        }
        for root in shown {
            kit::only_when_any(b, root, MODEL, self.values);
        }
    }
}
