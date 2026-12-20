//! The hardware faces (`plugin-faces`: the 1176s, the CL 1B, the Fairchild,
//! the vari-mu, the SSL bus, the dbx 160, the Distressor, and the EQ's
//! Pultec, Neve, API and SSL) as face packages: each one's Frame document
//! with a manifest mapping its controls to the engine through the laws
//! `block-faces`' bindings used, the algorithm it shows, and its meters.
//!
//! Generated once (`cargo run -p pro-faces`) into the factory folder; the
//! packages are data from then on.

use std::fmt::Write as _;
use std::path::Path;

use frame::surface::proto::{FeedKind, ParamInfo, ParamKind, ScalarKind, Unit};
use plugin_faces::Face;

/// How a face's control becomes its parameter (the bindings' scales).
#[derive(Clone, Copy)]
pub enum Law {
    Same,
    Linear {
        slope: f64,
        at: f64,
    },
    /// The control's `face` over the engine's `engine`, as a log.
    Log {
        face: (f64, f64),
        engine: (f64, f64),
    },
    /// A switch whose positions are these engine values, in turn.
    Table(&'static [f64]),
    /// A switch of `n` positions, each the engine's index.
    Choice(usize),
    /// A switch whose positions are these engine indices, `None` one the
    /// engine has no equal of (shown as the nearest it has).
    Options(&'static [Option<f64>]),
}

/// One hardware face's package.
pub struct Hardware {
    /// The package's id after `fts.<effect>.`.
    pub name: &'static str,
    pub title: &'static str,
    pub effect: &'static str,
    pub algorithm: &'static str,
    /// The face in `plugin_faces::all()`, by its file.
    pub file: &'static str,
    pub rows: &'static [(&'static str, &'static str, Law)],
    pub description: &'static str,
}

const FET: &[(&str, &str, Law)] = &[
    ("input", "ingain", Law::Linear { slope: 1.5, at: 36.0 }),
    ("output", "makeup", Law::Linear { slope: 1.5, at: 36.0 }),
    (
        "attack",
        "attack",
        Law::Log {
            face: (1.0, 7.0),
            engine: (0.8, 0.02),
        },
    ),
    (
        "release",
        "release",
        Law::Log {
            face: (1.0, 7.0),
            engine: (1100.0, 50.0),
        },
    ),
    ("ratio", "ratio", Law::Table(&[4.0, 8.0, 12.0, 20.0, 100.0])),
];
const OPTO_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Same),
    ("attack", "attack", Law::Same),
    ("release", "release", Law::Linear { slope: 1000.0, at: 0.0 }),
    ("gain", "makeup", Law::Same),
];
const TWIN_VALVE: &[(&str, &str, Law)] = &[
    ("input_gain", "ingain", Law::Same),
    ("threshold", "threshold", Law::Linear { slope: -4.0, at: 0.0 }),
];
const VARI_MU: &[(&str, &str, Law)] = &[
    ("input", "ingain", Law::Same),
    ("threshold_l", "threshold", Law::Same),
    ("attack_l", "attack", Law::Same),
    ("output_l", "makeup", Law::Same),
];
const BUS_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Table(&[2.0, 4.0, 10.0])),
    ("attack", "attack", Law::Table(&[0.1, 0.3, 1.0, 3.0, 10.0, 30.0])),
    ("release", "release", Law::Table(&[100.0, 300.0, 600.0, 1200.0, 1200.0])),
    ("makeup", "makeup", Law::Same),
];
const VCA_COMP: &[(&str, &str, Law)] = &[
    ("threshold", "threshold", Law::Same),
    ("ratio", "ratio", Law::Same),
    ("output", "makeup", Law::Same),
];
const DISTRESSOR: &[(&str, &str, Law)] = &[
    ("input", "threshold", Law::Linear { slope: -6.0, at: 0.0 }),
    ("ratio", "ratio", Law::Table(&[1.0, 2.0, 3.0, 4.0, 6.0, 10.0, 20.0, 20.0])),
    ("attack", "attack", Law::Same),
    ("release", "release", Law::Same),
    ("level", "makeup", Law::Same),
];
const PULTEC: &[(&str, &str, Law)] = &[
    ("low_boost", "pultec_low_boost", Law::Same),
    ("low_atten", "pultec_low_atten", Law::Same),
    ("low_freq", "pultec_low_freq", Law::Choice(4)),
    ("high_boost", "pultec_high_boost", Law::Same),
    ("high_boost_freq", "pultec_high_boost_freq", Law::Choice(7)),
    ("bandwidth", "pultec_bandwidth", Law::Same),
    ("high_atten", "pultec_high_atten", Law::Same),
    ("high_atten_freq", "pultec_high_atten_freq", Law::Choice(3)),
    ("eq_in", "pultec_eq_in", Law::Same),
];
const SSL: &[(&str, &str, Law)] = &[
    ("hpf", "ssl_hpf", Law::Same),
    ("lpf", "ssl_lpf", Law::Same),
    ("lf_gain", "ssl_lf_gain", Law::Same),
    ("lf_freq", "ssl_lf_freq", Law::Same),
    ("lmf_gain", "ssl_lmf_gain", Law::Same),
    ("lmf_freq", "ssl_lmf_freq", Law::Same),
    ("hmf_gain", "ssl_hmf_gain", Law::Same),
    ("hmf_freq", "ssl_hmf_freq", Law::Same),
    ("hf_gain", "ssl_hf_gain", Law::Same),
    ("hf_freq", "ssl_hf_freq", Law::Same),
    ("eq_in", "ssl_eq_in", Law::Same),
    ("trim", "ssl_trim", Law::Same),
];
const API: &[(&str, &str, Law)] = &[
    (
        "low_freq",
        "api_low_freq",
        Law::Options(&[None, None, Some(0.0), Some(1.0), Some(2.0), None, Some(3.0)]),
    ),
    ("low_gain", "api_low_gain", Law::Same),
    (
        "mid_freq",
        "api_mid_freq",
        Law::Options(&[None, Some(0.0), None, Some(1.0), Some(2.0), Some(3.0), Some(4.0)]),
    ),
    ("mid_gain", "api_mid_gain", Law::Same),
    (
        "high_freq",
        "api_high_freq",
        Law::Options(&[None, Some(0.0), Some(1.0), Some(2.0), Some(3.0), Some(4.0), None]),
    ),
    ("high_gain", "api_high_gain", Law::Same),
    ("eq_in", "api_eq_in", Law::Same),
];
const NEVE: &[(&str, &str, Law)] = &[
    ("drive", "neve_drive", Law::Same),
    ("high_gain", "neve_high_gain", Law::Same),
    ("mid_freq", "neve_mid_freq", Law::Choice(7)),
    ("mid_gain", "neve_mid_gain", Law::Same),
    ("low_freq", "neve_low_freq", Law::Choice(5)),
    ("low_gain", "neve_low_gain", Law::Same),
    ("hpf", "neve_hpf", Law::Choice(5)),
    ("phase", "neve_phase", Law::Same),
    ("eq_in", "neve_eq_in", Law::Same),
];

const fn hw(
    name: &'static str,
    title: &'static str,
    effect: &'static str,
    algorithm: &'static str,
    file: &'static str,
    rows: &'static [(&'static str, &'static str, Law)],
    description: &'static str,
) -> Hardware {
    Hardware {
        name,
        title,
        effect,
        algorithm,
        file,
        rows,
        description,
    }
}

/// Every hardware face that becomes a package.
pub const HARDWARE: &[Hardware] = &[
    hw(
        "1176",
        "1176",
        "comp",
        "urei_1176",
        "01-fet-black",
        FET,
        "The black-face FET limiter: input, output, attack, release and the ratio buttons.",
    ),
    hw(
        "1176-silver",
        "1176 Silver",
        "comp",
        "urei_1176_silver",
        "02-fet-silver",
        FET,
        "The silver-face FET limiter.",
    ),
    hw(
        "1176-ln",
        "1176 LN",
        "comp",
        "urei_1176_ln",
        "03-fet-late",
        FET,
        "The late low-noise FET limiter.",
    ),
    hw(
        "cl1b",
        "CL 1B",
        "comp",
        "cl1b",
        "05-opto-comp",
        OPTO_COMP,
        "The opto compressor: threshold, ratio, attack, release and gain.",
    ),
    hw(
        "fairchild670",
        "Fairchild 670",
        "comp",
        "fairchild670",
        "06-twin-valve",
        TWIN_VALVE,
        "The twin-valve limiter: input gain and the threshold dial.",
    ),
    hw(
        "vari-mu",
        "Vari-Mu",
        "comp",
        "manley_vari_mu",
        "07-vari-mu",
        VARI_MU,
        "The variable-mu compressor; its left channel is the block's.",
    ),
    hw(
        "ssl-bus",
        "SSL Bus",
        "comp",
        "ssl_bus",
        "08-bus-comp",
        BUS_COMP,
        "The console bus compressor: threshold, the ratio, attack and release switches, makeup.",
    ),
    hw(
        "dbx160",
        "dbx 160",
        "comp",
        "dbx160",
        "09-vca-comp",
        VCA_COMP,
        "The VCA compressor: threshold, compression and output.",
    ),
    hw(
        "distressor",
        "Distressor",
        "comp",
        "distressor",
        "55-post-comp-distressor",
        DISTRESSOR,
        "The hybrid compressor: input as the threshold, the ratio buttons, attack, release, output.",
    ),
    hw(
        "pultec",
        "Pultec EQP-1A",
        "eq",
        "pultec",
        "01-program-eq",
        PULTEC,
        "The program equalizer: its boost and cut, their switches.",
    ),
    hw(
        "neve-1073",
        "Neve 1073",
        "eq",
        "neve_1073",
        "04-classa-eq",
        NEVE,
        "The class-A preamp EQ: drive, its three bands, the high-pass, phase.",
    ),
    hw(
        "api-550a",
        "API 550A",
        "eq",
        "api_550a",
        "03-proportional-eq",
        API,
        "The proportional-Q EQ. Some switch positions have no equal in the model: they show as the nearest it has.",
    ),
    hw(
        "ssl-e",
        "SSL E",
        "eq",
        "ssl_e",
        "02-console-eq",
        SSL,
        "The console EQ, E-series curves.",
    ),
    hw(
        "ssl-g",
        "SSL G",
        "eq",
        "ssl_g",
        "02-console-eq",
        SSL,
        "The console EQ, G-series curves.",
    ),
];

/// The face `file` among `faces`.
fn face<'a>(faces: &'a [Face], file: &str) -> Option<&'a Face> {
    faces.iter().find(|f| f.file == file)
}

/// `hardware`'s package in `folder`: its document and its manifest.
///
/// # Errors
/// The face isn't among `faces`, or a file can't be written.
pub fn write(hardware: &Hardware, faces: &[Face], folder: &Path) -> Result<(), String> {
    let face = face(faces, hardware.file).ok_or_else(|| format!("no face {}", hardware.file))?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    frame::document::io::save_surface(folder.join("face.frame"), &face.scene).map_err(|e| format!("face.frame: {e}"))?;
    std::fs::write(folder.join("face.styx"), manifest(hardware, face)?).map_err(|e| format!("face.styx: {e}"))
}

/// The face's designed size: its root frame's.
fn size(face: &Face) -> (f64, f64) {
    let scene = &face.scene;
    scene
        .pages()
        .first()
        .and_then(|page| scene.node(*page))
        .and_then(|page| page.children.first())
        .and_then(|root| scene.node(*root))
        .map_or((800.0, 300.0), |n| (n.size.width, n.size.height))
}

/// `hardware`'s manifest for `face`.
///
/// # Errors
/// A stream of a kind no feed is.
pub fn manifest(hardware: &Hardware, face: &Face) -> Result<String, String> {
    let (w, h) = size(face);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by `cargo run -p pro-faces` from the {} face: its controls",
        hardware.title
    );
    let _ = writeln!(
        out,
        "// through the laws its block bindings used. Edit freely; regenerating rewrites it."
    );
    let _ = writeln!(
        out,
        "format 1\nid fts.{}.{}\nname {}\nversion 1.0.0\nauthor FastTrackStudios\nlicense CC-BY-4.0",
        hardware.effect,
        hardware.name,
        quoted(hardware.title)
    );
    let _ = writeln!(
        out,
        "description {}\nkind face\neffect {}\nalgorithm {}\nschema 1\ndocument face.frame\nsize ({} {})",
        quoted(hardware.description),
        hardware.effect,
        hardware.algorithm,
        number(w),
        number(h)
    );
    let _ = writeln!(out, "\ncontrols {{");
    for info in &face.params {
        control(&mut out, hardware, info);
    }
    let _ = writeln!(out, "}}\n\nmeters {{");
    for stream in &face.streams {
        let feed = match &stream.kind {
            FeedKind::GainReduction => "gain_reduction",
            FeedKind::Level { .. } if stream.id.0.contains("in") => "input",
            FeedKind::Level { .. } => "output",
            FeedKind::History {
                of: ScalarKind::GainReduction,
                ..
            } => "gain_reduction_history",
            FeedKind::History { .. } => "input_history",
            other => return Err(format!("{}: a stream of kind {other:?} is no feed", stream.id.0)),
        };
        let _ = writeln!(out, "    {} {feed}", quoted(&stream.id.0));
    }
    let _ = writeln!(out, "}}");
    Ok(out)
}

/// One control: written through its row's law, or the bypass, or the face's own.
fn control(out: &mut String, hardware: &Hardware, info: &ParamInfo) {
    let leaf = info.addr.0.rsplit_once('/').map_or(info.addr.0.as_str(), |(_, leaf)| leaf);
    let row = hardware.rows.iter().find(|(l, _, _)| *l == leaf);
    let options: Vec<String> = match &info.kind {
        ParamKind::Choice { options } => options.clone(),
        _ => Vec::new(),
    };
    let switch_of = |n: usize| -> Vec<String> { if options.len() == n { options.clone() } else { Vec::new() } };
    let (range, labels, law): ((f64, f64), Vec<String>, Option<String>) = match row.map(|r| r.2) {
        Some(Law::Table(values)) => (
            (0.0, (values.len() - 1) as f64),
            switch_of(values.len()),
            Some(table(values.iter().copied())),
        ),
        Some(Law::Choice(n)) => ((0.0, (n - 1) as f64), switch_of(n), Some(table((0..n).map(|i| i as f64)))),
        Some(Law::Options(options)) => (
            (0.0, (options.len() - 1) as f64),
            switch_of(options.len()),
            Some(table(nearest(options))),
        ),
        Some(law) => ((info.range.min, info.range.max), Vec::new(), Some(continuous(law))),
        None if !options.is_empty() => ((0.0, (options.len() - 1) as f64), options.clone(), None),
        None => ((info.range.min, info.range.max), Vec::new(), None),
    };
    // A switch holds its position's index; anything else its real value.
    let switch =
        matches!(row.map(|r| r.2), Some(Law::Table(_) | Law::Choice(_) | Law::Options(_))) || (row.is_none() && !options.is_empty());
    let default = if switch {
        (info.default * range.1).round()
    } else {
        info.range.to_real(info.default)
    };
    let _ = writeln!(out, "    {} {{", quoted(&info.addr.0));
    let _ = writeln!(out, "        label {}", quoted(&info.name));
    let _ = writeln!(out, "        range ({} {})", number(range.0), number(range.1));
    let _ = writeln!(
        out,
        "        default {}",
        number(default.clamp(range.0.min(range.1), range.0.max(range.1)))
    );
    if !labels.is_empty() {
        let names: Vec<String> = labels.iter().map(|l| quoted(l)).collect();
        let _ = writeln!(out, "        labels ({})", names.join(" "));
    }
    if let Some(unit) = unit(&info.range.unit) {
        let _ = writeln!(out, "        unit {}", quoted(unit));
    }
    match (row, law) {
        (Some((_, param, _)), Some(law)) => {
            let _ = writeln!(out, "        writes ({{param {param}, law {law}}})");
        }
        _ if matches!(leaf, "on" | "power") => {
            let _ = writeln!(out, "        bypass true");
        }
        _ => {
            let _ = writeln!(out, "        local true");
        }
    }
    let _ = writeln!(out, "    }}");
}

/// A switch's positions with none given the nearest position the engine has.
fn nearest(options: &[Option<f64>]) -> impl Iterator<Item = f64> + '_ {
    (0..options.len()).map(move |at| {
        (0..options.len())
            .filter_map(|other| options[other].map(|value| (at.abs_diff(other), value)))
            .min_by_key(|(distance, _)| *distance)
            .map_or(0.0, |(_, value)| value)
    })
}

fn table(values: impl Iterator<Item = f64>) -> String {
    let values: Vec<String> = values.map(number).collect();
    format!("@table{{values ({})}}", values.join(" "))
}

fn continuous(law: Law) -> String {
    match law {
        Law::Same => "@same".into(),
        Law::Linear { slope, at } => format!("@linear{{slope {}, at {}}}", number(slope), number(at)),
        Law::Log { face, engine } => format!(
            "@log{{face ({} {}), engine ({} {})}}",
            number(face.0),
            number(face.1),
            number(engine.0),
            number(engine.1)
        ),
        Law::Table(_) | Law::Choice(_) | Law::Options(_) => unreachable!("a switch's law is a table"),
    }
}

fn unit(unit: &Unit) -> Option<&str> {
    Some(match unit {
        Unit::Db => "dB",
        Unit::Hz => "Hz",
        Unit::Milliseconds => "ms",
        Unit::Seconds => "s",
        Unit::Percent => "%",
        Unit::Ratio => ":1",
        Unit::Custom { suffix } => suffix.as_str(),
        _ => return None,
    })
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}
