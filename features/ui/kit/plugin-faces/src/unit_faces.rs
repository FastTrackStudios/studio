//! Faces for the blocks no hardware face was drawn for (saturation, the
//! limiter, pitch correction, transient shaper, drum trigger): a rack unit in the
//! Time faces' kit — its panel, a picture of what it does in its well, a
//! knob for each of its controls and its name lettered on it — one for
//! each algorithm, so each is told apart by its name and its picture, in
//! each room a face is drawn in (the desktop's lane, the phone's, and the
//! tall face).
//!
//! A unit's controls are its block's own parameters: each control's
//! address is `<ns>/<the contract's id>`, its range the contract's, so a
//! face edit is the block's value as it stands (`face_binding`'s units).

use frame::document::proto::NodeId;
use frame::surface::kit::draw;
use frame::surface::proto::{ParamInfo, Range, Unit as Units};
use frame::surface::widgets::Builder;
use serde_json::json;

use crate::face::{Face, canvas};
use crate::reverb::ui;
use crate::rig_faces::PLUGIN;
use crate::rig_time::kit::{self, Tier};

/// One control: the contract's id (its leaf), its legend, its range and
/// where it rests.
#[derive(Clone, Copy)]
pub struct Control {
    pub leaf: &'static str,
    pub legend: &'static str,
    pub range: fn() -> Range,
    pub default: f64,
}

const fn control(leaf: &'static str, legend: &'static str, range: fn() -> Range, default: f64) -> Control {
    Control {
        leaf,
        legend,
        range,
        default,
    }
}

/// What a unit's well shows: a curve across it, `y(x)` for `x` and `y`
/// in −1…1 (a transfer curve, an envelope), and the level lines drawn
/// across it (a ceiling, a threshold), each a `y`.
pub struct Picture {
    pub curve: fn(f64) -> f64,
    pub lines: &'static [f64],
}

/// A kind's units: its manifest section, its namespace and controls, its
/// finish's accent.
pub struct Kind {
    pub section: &'static str,
    pub ns: &'static str,
    pub controls: &'static [Control],
    pub accent: &'static str,
}

/// One unit: its algorithm's name (lettered on it, and what its manifest
/// entry matches), its index in its contract's list, its face's file and
/// its picture.
pub struct Unit {
    pub name: &'static str,
    pub index: usize,
    pub file: &'static str,
    pub picture: Picture,
}

const INK: &str = "#ebe9e4";
const DIM: &str = "#8f939b";
const PANEL: [(f64, &str); 3] = [(0.0, "#2b2d31"), (0.6, "#222428"), (1.0, "#1a1b1e")];
const WELL: [(f64, &str); 2] = [(0.0, "#0d1117"), (1.0, "#07090d")];
const KNOB: [&str; 6] = [
    "color=#34363b",
    "pointer=#e8e2d4",
    "index=line",
    "index_w=0.12",
    "skirt=plain",
    "skirt_color=#111214",
];

fn percent() -> Range {
    Range::linear(0.0, 1.0, Units::None)
}

fn address(ns: &str, leaf: &str) -> String {
    format!("{ns}/{leaf}")
}

/// The polyline of `picture`'s curve in a well `w × h`.
fn curve_points(picture: &Picture, (w, h): (f64, f64)) -> Vec<(f64, f64)> {
    let pad = 10.0;
    (0..=96)
        .map(|i| {
            let x = -1.0 + 2.0 * f64::from(i) / 96.0;
            let y = (picture.curve)(x).clamp(-1.0, 1.0);
            (pad + (x + 1.0) / 2.0 * (w - 2.0 * pad), h / 2.0 - y * (h / 2.0 - pad))
        })
        .collect()
}

/// The well at `(x, y, w, h)` on `panel`, with the picture in it.
fn well(b: &mut Builder<'_>, panel: NodeId, (x, y, w, h): (f64, f64, f64, f64), picture: &Picture, accent: &str) {
    let mut frame = draw::frame("Picture", x, y, w, h);
    frame.fills = vec![draw::linear(180.0, &WELL)];
    frame.clips_content = true;
    frame.corner_radii = frame::document::proto::CornerRadii::uniform(7.0);
    frame.effects = vec![draw::inner_shadow("#000000b0", 0.0, 2.0, 7.0)];
    let well = b.add(panel, frame);
    let grid: Vec<Vec<(f64, f64)>> = (1..4)
        .map(|i| f64::from(i) * w / 4.0)
        .map(|gx| vec![(gx, 0.0), (gx, h)])
        .chain([vec![(0.0, h / 2.0), (w, h / 2.0)]])
        .collect();
    b.add(well, ui::strokes("grid", &grid, 1.0, draw::solid("#ffffff14")));
    let lines: Vec<Vec<(f64, f64)>> = picture
        .lines
        .iter()
        .map(|ly| h / 2.0 - ly * (h / 2.0 - 10.0))
        .map(|ly| vec![(0.0, ly), (w, ly)])
        .collect();
    if !lines.is_empty() {
        b.add(well, ui::strokes("levels", &lines, 1.5, draw::solid(&ui::alpha(accent, 0.55))));
    }
    b.add(
        well,
        ui::strokes("curve", &[curve_points(picture, (w, h))], 2.5, draw::solid(accent)),
    );
}

/// The panel `w × h`.
fn ground(b: &mut Builder<'_>, root: NodeId, (w, h): (f64, f64)) -> NodeId {
    let mut panel = draw::frame("Panel", 0.0, 0.0, w, h);
    panel.fills = vec![draw::linear(180.0, &PANEL)];
    panel.corner_radii = frame::document::proto::CornerRadii::uniform(9.0);
    b.add(
        root,
        draw::with_effects(
            draw::stroked(panel, "#3b3e44", 1.0),
            vec![
                draw::inner_shadow("#ffffff1c", 0.0, 1.0, 0.0),
                draw::inner_shadow("#00000050", 0.0, -2.0, 3.0),
            ],
        ),
    )
}

/// The unit's name, its kind's under it.
fn title(b: &mut Builder<'_>, panel: NodeId, (cx, cy): (f64, f64), name: &str, kind: &str, size: f64, accent: &str) {
    let l = draw::Lettering::family(draw::family::MICHROMA).weight(400.0);
    crate::suite_studio_blues::parts::set(b, panel, &name.to_uppercase(), cx, cy, size, INK, &l, 0.1);
    let small = draw::Lettering::family(draw::family::MICHROMA).weight(400.0);
    crate::suite_studio_blues::parts::set(
        b,
        panel,
        &kind.to_uppercase(),
        cx,
        cy + size + 4.0,
        size * 0.55,
        accent,
        &small,
        0.2,
    );
}

fn params(kind: &Kind) -> Vec<ParamInfo> {
    kind.controls
        .iter()
        .map(|c| ui::param(&address(kind.ns, c.leaf), c.legend, (c.range)(), c.default))
        .chain([ui::toggle(&address(kind.ns, "on"), "Bypass", true)])
        .collect()
}

/// The lane at `tier` (the desktop's, or the phone's: narrower, fewer
/// knobs at a finger's size).
fn lane(kind: &Kind, unit: &Unit, tier: Tier) -> Face {
    let w = tier.lane_w();
    let phone = matches!(tier, Tier::Phone | Tier::Strip);
    let scene = kit::tier_lane(unit.name, tier, |b, root| {
        let panel = ground(b, root, (w, kit::H));
        let ww = if phone { 230.0 } else { 380.0 };
        well(b, panel, (14.0, 14.0, ww, kit::H - 28.0), &unit.picture, kind.accent);
        let x0 = 14.0 + ww + 24.0;
        let right = w - 70.0;
        title(
            b,
            panel,
            ((x0 + right) / 2.0, 26.0),
            unit.name,
            kind.section,
            if phone { 13.0 } else { 12.0 },
            kind.accent,
        );
        let shown: Vec<&Control> = kind.controls.iter().take(if phone { 4 } else { 6 }).collect();
        let step = (right - x0) / shown.len() as f64;
        let d = if phone { 44.0 } else { 36.0 };
        for (i, c) in shown.iter().enumerate() {
            let at = (x0 + step * (i as f64 + 0.5), 100.0);
            kit::knob3d(b, panel, &address(kind.ns, c.leaf), c.legend, d, at, &KNOB, INK, DIM);
        }
        kit::bypass(
            b,
            panel,
            kind.ns,
            w - 36.0,
            kit::H * 0.56,
            if phone { 40.0 } else { 30.0 },
            "blue",
            "On",
        );
    });
    let file = if phone {
        Box::leak(format!("{}-phone", unit.file).into_boxed_str())
    } else {
        unit.file
    };
    Face {
        file,
        plugin: PLUGIN,
        scene,
        params: params(kind),
        streams: Vec::new(),
    }
}

/// The tall face: the picture across the top, every control under it.
fn tall(kind: &Kind, unit: &Unit) -> Face {
    let (w, h) = (kit::TALL_W, kit::TALL_H);
    let scene = canvas(unit.name, |b, root| {
        ui::fit_root(b, root, w, h);
        let panel = ground(b, root, (w, h));
        well(b, panel, (12.0, 12.0, w - 24.0, 150.0), &unit.picture, kind.accent);
        title(b, panel, (130.0, 190.0), unit.name, kind.section, 15.0, kind.accent);
        let (x0, right) = (250.0, w - 90.0);
        let step = (right - x0) / kind.controls.len() as f64;
        for (i, c) in kind.controls.iter().enumerate() {
            let at = (x0 + step * (i as f64 + 0.5), 250.0);
            kit::knob3d(b, panel, &address(kind.ns, c.leaf), c.legend, 50.0, at, &KNOB, INK, DIM);
        }
        kit::bypass(b, panel, kind.ns, w - 46.0, 250.0, 44.0, "blue", "On");
        ui::flush(b, root, w, h);
    });
    Face {
        file: Box::leak(format!("{}-tall", unit.file).into_boxed_str()),
        plugin: PLUGIN,
        scene,
        params: params(kind),
        streams: Vec::new(),
    }
}

// ── The kinds ───────────────────────────────────────────────────────────

fn db(lo: f64, hi: f64) -> Range {
    Range::linear(lo, hi, Units::Db)
}

pub const SATURATION: Kind = Kind {
    section: "saturation",
    ns: "sat",
    controls: &[
        control("drive", "Drive", percent, 0.25),
        control("q_point", "Bias", percent, 0.5),
        control("sag", "Sag", percent, 0.5),
        control("tilt", "Tone", percent, 0.5),
        control("mix", "Mix", percent, 1.0),
        control("output", "Output", || db(-24.0, 12.0), 0.0),
    ],
    accent: "#f59e0b",
};

pub const LIMITER: Kind = Kind {
    section: "limiter",
    ns: "lim",
    controls: &[
        control("in_gain", "Input", || db(-12.0, 24.0), 0.0),
        control("ceiling", "Ceiling", || db(-20.0, 0.0), -0.3),
        control("release", "Release", || Range::log(5.0, 500.0, Units::Milliseconds), 100.0),
        control("character", "Character", percent, 0.5),
    ],
    accent: "#f87171",
};

pub const PITCH_CORRECTION: Kind = Kind {
    section: "pitch-correction",
    ns: "tune",
    controls: &[
        control("speed", "Speed", || Range::linear(0.0, 400.0, Units::Milliseconds), 25.0),
        control("humanise", "Humanise", percent, 0.0),
        control("vibrato", "Keep Vib", percent, 1.0),
        control("amount", "Amount", percent, 1.0),
        control("mix", "Mix", percent, 1.0),
        control("output", "Output", || db(-24.0, 24.0), 0.0),
    ],
    accent: "#facc15",
};

pub const TRANSIENT: Kind = Kind {
    section: "transient",
    ns: "trans",
    controls: &[
        control("attack", "Attack", || db(-24.0, 24.0), 0.0),
        control("sustain", "Sustain", || db(-24.0, 24.0), 0.0),
        control("attack_time", "Att Time", || Range::log(1.0, 50.0, Units::Milliseconds), 10.0),
        control("sustain_time", "Sus Time", || Range::log(20.0, 1000.0, Units::Milliseconds), 150.0),
        control("key_window", "Window", || Range::log(10.0, 2000.0, Units::Milliseconds), 250.0),
        control("output", "Output", || db(-24.0, 24.0), 0.0),
    ],
    accent: "#34d399",
};

pub const DRUM_TRIGGER: Kind = Kind {
    section: "drum-trigger",
    ns: "trig",
    controls: &[
        control("threshold", "Threshold", || db(-60.0, 0.0), -30.0),
        control("sensitivity", "Sensitivity", || Range::linear(0.0, 10.0, Units::Milliseconds), 1.0),
        control("retrigger", "Retrigger", || Range::log(5.0, 200.0, Units::Milliseconds), 40.0),
        control("dynamics", "Dynamics", percent, 0.5),
        control("vel_min", "Vel Min", percent, 0.0),
        control("vel_max", "Vel Max", percent, 1.0),
    ],
    accent: "#a78bfa",
};

/// A soft curve, `tanh(k·x)` normalised to reach ±1.
fn soft(x: f64, k: f64) -> f64 {
    (k * x).tanh() / k.tanh()
}

const fn unit(name: &'static str, index: usize, file: &'static str, curve: fn(f64) -> f64, lines: &'static [f64]) -> Unit {
    Unit {
        name,
        index,
        file,
        picture: Picture { curve, lines },
    }
}

/// The saturation contract's profiles, in its order, each its transfer
/// curve: the tubes' soft asymmetric knee, tape's gentle one, the
/// transformer's slight one, the transistor's and the clip's hard ones,
/// the fuzz's square, the crusher's steps, the Bluebox's octave fold, and
/// the parallel Deluxe's crushed sound beside the dry one.
pub const SATURATIONS: &[Unit] = &[
    unit("Triode", 0, "110-sat-triode", |x| soft(x + 0.15 * x * x, 2.2), &[]),
    unit("Pentode", 1, "111-sat-pentode", |x| soft(x + 0.25 * x * x, 3.2), &[]),
    unit("Tape", 2, "112-sat-tape", |x| soft(x, 1.6), &[]),
    unit("Hot Tape", 3, "113-sat-hot-tape", |x| soft(x, 2.8), &[]),
    unit("Transformer", 4, "114-sat-transformer", |x| x - 0.18 * x * x * x, &[]),
    unit("Transistor", 5, "115-sat-transistor", |x| soft(x, 5.0), &[]),
    unit(
        "Fuzz",
        6,
        "116-sat-fuzz",
        |x| x.signum() * (1.0 - (-9.0 * x.abs()).exp()) * if x < 0.0 { 0.8 } else { 1.0 },
        &[],
    ),
    unit("Clip", 7, "117-sat-clip", |x| (x * 1.6).clamp(-0.8, 0.8), &[0.8, -0.8]),
    unit("Bitcrush", 8, "118-sat-bitcrush", |x| (x * 6.0).round() / 6.0, &[]),
    unit("Deluxe", 9, "119-sat-deluxe", |x| soft(x + 0.1 * x * x, 2.6), &[]),
    unit("Bluebox", 10, "120-sat-bluebox", |x| 2.0 * x.abs() - 1.0, &[]),
    unit("Bluebox Low", 11, "121-sat-bluebox-low", |x| soft(2.0 * x.abs() - 1.0, 1.5), &[]),
    unit(
        "Bluebox High",
        12,
        "122-sat-bluebox-high",
        |x| (2.0 * x.abs() - 1.0) * 0.7 + 0.3 * x,
        &[],
    ),
    unit("Bluebox Alt", 13, "123-sat-bluebox-alt", |x| -(std::f64::consts::PI * x).cos(), &[]),
    unit(
        "Bluebox Alt Low",
        14,
        "124-sat-bluebox-alt-low",
        |x| soft(-(std::f64::consts::PI * x).cos(), 1.5),
        &[],
    ),
    unit(
        "Bluebox Alt High",
        15,
        "125-sat-bluebox-alt-high",
        |x| -(std::f64::consts::PI * x).cos() * 0.7 + 0.3 * x,
        &[],
    ),
    unit(
        "Deluxe Parallel",
        16,
        "136-sat-deluxe-parallel",
        |x| 0.45 * x + 0.55 * soft(x + 0.1 * x * x, 6.0),
        &[],
    ),
];

/// The limiter: a wave held under its ceiling.
pub const LIMITERS: &[Unit] = &[unit(
    "Limiter",
    0,
    "126-lim",
    |x| ((x * 9.0).sin() * (1.0 - x * x) * 1.4).clamp(-0.7, 0.7),
    &[0.7, -0.7],
)];

/// The transient shaper: a hit's envelope, its attack lifted.
pub const TRANSIENTS: &[Unit] = &[unit(
    "Transient",
    0,
    "127-trans",
    |x| {
        if x < -0.8 {
            (x + 1.0) * 5.0 - 1.0
        } else {
            0.95 * (-(x + 0.8) * 2.2).exp() * 2.0 - 1.0
        }
    },
    &[],
)];

/// The drum trigger's detectors, in its order: hits crossing the threshold.
pub const TRIGGERS: &[Unit] = &[
    unit("Peak Env", 0, "128-trig-peak", hits, &[0.1]),
    unit("Spectral Flux", 1, "129-trig-flux", hits, &[0.1]),
    unit("SuperFlux", 2, "130-trig-superflux", hits, &[0.1]),
    unit("HFC", 3, "131-trig-hfc", hits, &[0.1]),
    unit("Complex", 4, "132-trig-complex", hits, &[0.1]),
    unit("Rect Complex", 5, "133-trig-rect-complex", hits, &[0.1]),
    unit("Mod KL", 6, "134-trig-mod-kl", hits, &[0.1]),
];

/// A rising pitch settling on each note.
pub const CORRECTION: &[Unit] = &[unit(
    "Pitch Correction",
    0,
    "135-pitch-correction",
    |x| (x * 3.0).round() / 3.0,
    &[],
)];

/// Three hits decaying, crossing a threshold line.
fn hits(x: f64) -> f64 {
    let t = (x + 1.0) * 1.5;
    let phase = t - t.floor();
    -1.0 + 1.8 * (-phase * 6.0).exp()
}

/// Every kind and its units.
pub const ALL: &[(&Kind, &[Unit])] = &[
    (&SATURATION, SATURATIONS),
    (&LIMITER, LIMITERS),
    (&PITCH_CORRECTION, CORRECTION),
    (&TRANSIENT, TRANSIENTS),
    (&DRUM_TRIGGER, TRIGGERS),
];

/// Every unit's faces: its desktop lane, its phone lane and its tall face.
#[must_use]
pub fn faces() -> Vec<Face> {
    ALL.iter()
        .flat_map(|(kind, units)| {
            units
                .iter()
                .flat_map(move |u| [lane(kind, u, Tier::Desktop), lane(kind, u, Tier::Phone), tall(kind, u)])
        })
        .collect()
}

/// `faces.json`'s `units`: each kind's units, by the algorithm's index in
/// its contract's list (`match`) and its name.
#[must_use]
pub fn manifest() -> serde_json::Value {
    let mut sections = serde_json::Map::new();
    for (kind, units) in ALL {
        let entries: Vec<serde_json::Value> = units
            .iter()
            .map(|u| {
                json!({
                    "match": [u.index.to_string()],
                    "name": u.name,
                    "face": u.file,
                    "ns": kind.ns,
                    "size": [kit::W, kit::H],
                    "tall": format!("{}-tall", u.file),
                    "tall_size": [kit::TALL_W, kit::TALL_H],
                    "tiers": { "phone": { "face": format!("{}-phone", u.file), "size": [Tier::Phone.lane_w(), kit::H] } },
                })
            })
            .collect();
        sections.insert(kind.section.to_string(), serde_json::Value::Array(entries));
    }
    serde_json::Value::Object(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_unit_has_a_desktop_phone_and_tall_face_of_its_own() {
        let faces = faces();
        let units: usize = ALL.iter().map(|(_, u)| u.len()).sum();
        assert_eq!(faces.len(), units * 3);
        let mut files: Vec<&str> = faces.iter().map(|f| f.file).collect();
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), faces.len(), "every file its own");
    }

    #[test]
    fn a_units_controls_are_on_its_face() {
        for face in faces() {
            assert!(face.params.iter().any(|p| p.addr.0.ends_with("/on")), "{}", face.file);
        }
        let entries = manifest();
        assert_eq!(entries["saturation"].as_array().map(Vec::len), Some(17));
        assert_eq!(entries["drum-trigger"][2]["match"][0], "2");
    }

    #[test]
    fn every_curve_stays_in_its_well() {
        for (_, units) in ALL {
            for u in *units {
                for i in 0..=40 {
                    let x = -1.0 + f64::from(i) / 20.0;
                    assert!((u.picture.curve)(x).is_finite(), "{} at {x}", u.name);
                }
            }
        }
    }
}
