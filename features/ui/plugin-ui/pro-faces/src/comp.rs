//! The compressor's Pro: the algorithm (profile) across the top, the
//! picture (input and gain-reduction history, the transfer curve, the
//! signal riding it) with its meters, the style and mode, the main
//! dynamics, then every other part of the engine in its section.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, DIM, FAINT, GROUND, RED, Sheet};

const NS: &str = "comp";
const W: f64 = 1200.0;
const H: f64 = 1062.0;
const POWER: &str = "comp/on";

/// The compressor's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn comp() -> Pro {
    let mut sheet = Sheet::new(NS, comp::parameters());
    let scene = plugin_faces::face::canvas("Compressor Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.comp.pro");
    Pro {
        effect: "comp",
        name: "Compressor",
        description: "Every part of the compressor: its algorithm, styles and modes, the detector, timing, character, side-chain and its EQ, with the transfer curve and gain-reduction history live.",
        schema: effect_schemas::COMP_VERSION,
        scene,
        size: (W, H),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![
            (format!("{NS}/in"), "input"),
            (format!("{NS}/out"), "output"),
            (format!("{NS}/gr"), "gain_reduction"),
            (format!("{NS}/in_history"), "input_history"),
            (format!("{NS}/gr_history"), "gain_reduction_history"),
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
    picture(b, page);
    levels(b, sheet, page, (884.0, 52.0, 304.0, 280.0));
    kit::segments(b, sheet, page, comp::id::STYLE, (12.0, 340.0, 860.0, 26.0), &[]);
    kit::segments(
        b,
        sheet,
        page,
        comp::id::MODE,
        (884.0, 340.0, 304.0, 26.0),
        &["Down", "Up", "Down Exp", "Up Exp"],
    );
    dynamics(b, sheet, page, (12.0, 374.0, 1176.0, 118.0));
    multiband(b, sheet, page, (12.0, 500.0, 1176.0, 152.0));
    detector(b, sheet, page, (12.0, 660.0, 392.0, 136.0));
    character(b, sheet, page, (412.0, 660.0, 248.0, 136.0));
    timing(b, sheet, page, (668.0, 660.0, 250.0, 136.0));
    expansion(b, sheet, page, (926.0, 660.0, 262.0, 136.0));
    sidechain(b, sheet, page, (12.0, 804.0, 918.0, 136.0));
    model(b, sheet, page, (938.0, 804.0, 250.0, 136.0));
    parallel(b, sheet, page, (12.0, 948.0, 700.0, 104.0));
    sidechain_bands(b, sheet, page, (720.0, 948.0, 468.0, 104.0));
    inert(b, page);
}

fn header(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    kit::label(b, page, "COMPRESSOR", (16.0, 15.0, 120.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "ALGORITHM", (122.0, 17.0, 70.0), 8.5, FAINT, TextAlign::Left);
    let short: Vec<&str> = comp::profiles::PROFILES.iter().map(|p| kit::short_name(p.label)).collect();
    kit::segments(b, sheet, page, comp::id::PROFILE, (188.0, 10.0, 860.0, 28.0), &short);
    kit::label(b, page, "POWER", (1066.0, 17.0, 56.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));
}

/// The picture: frame's compressor viz over the transfer curve's own
/// parameters, which the Pro's knobs write too.
fn picture(b: &mut Builder<'_>, page: NodeId) {
    let place = Place::new("Picture")
        .size(860.0)
        .options(&[&format!("ns={NS}"), "h=280", "gr_range=30", "len=300"]);
    let id = frame::surface::kit::place(b, page, "viz.comp", &place).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, 12.0, 52.0);
}

fn levels(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Levels", rect);
    let (top, tall) = (26.0, 200.0);
    let bars: [(&str, &str, Option<u8>, &str); 5] = [
        ("IN", "comp/in", Some(0), ACCENT),
        ("", "comp/in", Some(1), ACCENT),
        ("GR", "comp/gr", None, RED),
        ("OUT", "comp/out", Some(0), AMBER),
        ("", "comp/out", Some(1), AMBER),
    ];
    let mut x = 14.0;
    for (name, stream, channel, color) in bars {
        kit::meter(b, s, stream, channel, (x, top, 9.0, tall), color, name == "GR");
        if !name.is_empty() {
            kit::label(b, s, name, (x - 6.0, top + tall + 4.0, 34.0), 8.0, DIM, TextAlign::Left);
        }
        x += if channel == Some(0) { 12.0 } else { 22.0 };
    }
    kit::knob(b, sheet, s, comp::id::INPUT, "Input", (166.0, 60.0), 36.0);
    kit::knob(b, sheet, s, comp::id::MAKEUP, "Output", (246.0, 60.0), 36.0);
    kit::knob(b, sheet, s, comp::id::MIX, "Dry/Wet", (166.0, 160.0), 36.0);
    kit::toggle(b, sheet, s, comp::id::AUTO_MAKEUP, "AUTO GAIN", (212.0, 150.0, 76.0, 22.0));
}

fn dynamics(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Dynamics", rect);
    let knobs: [(&str, &str); 9] = [
        (comp::id::THRESHOLD, "Threshold"),
        (comp::id::RATIO, "Ratio"),
        (comp::id::KNEE, "Knee"),
        (comp::id::RANGE, "Range"),
        (comp::id::ATTACK, "Attack"),
        (comp::id::RELEASE, "Release"),
        (comp::id::HOLD, "Hold"),
        (comp::id::LOOKAHEAD, "Lookahead"),
        (comp::id::LINK, "Stereo Link"),
    ];
    let step = rect.2 / knobs.len() as f64;
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (step * (at as f64 + 0.5), 46.0), 46.0);
    }
}

/// Up to six bands: their count, the crossovers' phase and frequencies,
/// and one band's controls at a time (the face's own band selector picks
/// which: every band is drawn in the same place, shown while selected).
fn multiband(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Multiband", rect);
    kit::label(b, s, "BANDS", (10.0, 20.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, "bands", (10.0, 32.0, 250.0, 22.0), &[]);
    kit::label(b, s, "PHASE", (272.0, 20.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, "phase", (272.0, 32.0, 210.0, 22.0), &[]);
    for split in 0..comp::CROSSOVERS.len() {
        let id = comp::band_id("split", split);
        kit::knob(
            b,
            sheet,
            s,
            &id,
            &format!("X{}", split + 1),
            (34.0 + split as f64 * 54.0, 92.0),
            26.0,
        );
    }
    let view = format!("{NS}/mb_view");
    kit::label(b, s, "SHOWING", (500.0, 20.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::local_segments(
        b,
        sheet,
        s,
        "mb_view",
        "Band",
        &["Band 1", "Band 2", "Band 3", "Band 4", "Band 5", "Band 6"],
        (500.0, 32.0, 660.0, 22.0),
    );
    let knobs: [(&str, &str); 9] = [
        ("threshold", "Threshold"),
        ("ratio", "Ratio"),
        ("attack", "Attack"),
        ("release", "Release"),
        ("knee", "Knee"),
        ("range", "Range"),
        ("mix", "Mix"),
        ("schp", "SC HP"),
        ("sclp", "SC LP"),
    ];
    for band in 0..6 {
        let shown = band as f64;
        let keep = |b: &mut Builder<'_>, root: NodeId| kit::only_when(b, root, &view, shown);
        for (at, (name, short)) in knobs.iter().enumerate() {
            let id = comp::band_id(&format!("mb_{name}"), band);
            let root = kit::knob(b, sheet, s, &id, short, (318.0 + at as f64 * 58.0, 96.0), 26.0);
            keep(b, root);
        }
        let cycles: [(&str, &str); 3] = [("style", "STYLE"), ("mode", "MODE"), ("scsrc", "KEY")];
        for (at, (name, legend)) in cycles.iter().enumerate() {
            let id = comp::band_id(&format!("mb_{name}"), band);
            let root = kit::cycle(b, sheet, s, &id, legend, (850.0, 62.0 + at as f64 * 28.0, 160.0, 24.0));
            keep(b, root);
        }
        let toggles: [(&str, &str); 3] = [("solo", "SOLO"), ("mute", "MUTE"), ("bypass", "BYPASS")];
        for (at, (name, legend)) in toggles.iter().enumerate() {
            let id = comp::band_id(&format!("mb_{name}"), band);
            let root = kit::toggle(b, sheet, s, &id, legend, (1020.0, 62.0 + at as f64 * 28.0, 140.0, 24.0));
            keep(b, root);
        }
    }
}

fn detector(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Detector", rect);
    kit::segments(
        b,
        sheet,
        s,
        comp::id::LINK_MODE,
        (10.0, 22.0, 168.0, 22.0),
        &["Stereo", "Mid", "Side"],
    );
    kit::toggle(b, sheet, s, comp::id::MS_MODE, "M/S", (184.0, 22.0, 44.0, 22.0));
    kit::toggle(b, sheet, s, comp::id::AUTO_RELEASE, "AUTO REL", (234.0, 22.0, 70.0, 22.0));
    kit::toggle(b, sheet, s, comp::id::DUCKING, "DUCK", (310.0, 22.0, 72.0, 22.0));
    let knobs: [(&str, &str); 4] = [
        (comp::id::RMS_MIX, "Peak/RMS"),
        (comp::id::FEEDBACK, "Feedback"),
        (comp::id::INERTIA, "Inertia"),
        (comp::id::INERTIA_DECAY, "In. Decay"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (50.0 + at as f64 * 96.0, 76.0), 32.0);
    }
}

fn character(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Character", rect);
    kit::segments(b, sheet, s, comp::id::CHARACTER, (10.0, 22.0, 228.0, 22.0), &[]);
    kit::knob(b, sheet, s, comp::id::DRIVE, "Drive", (44.0, 82.0), 32.0);
    kit::label(b, s, "OVERSAMPLING", (96.0, 58.0, 140.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, comp::id::OVERSAMPLING, (96.0, 72.0, 142.0, 22.0), &[]);
}

fn timing(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Tempo sync", rect);
    let rows: [(&str, &str, &str); 3] = [
        (comp::id::ATTACK_SYNC, comp::id::ATTACK_NOTE, "ATTACK"),
        (comp::id::RELEASE_SYNC, comp::id::RELEASE_NOTE, "RELEASE"),
        (comp::id::HOLD_SYNC, comp::id::HOLD_NOTE, "HOLD"),
    ];
    for (at, (sync, note, name)) in rows.iter().enumerate() {
        let y = 24.0 + at as f64 * 36.0;
        kit::toggle(b, sheet, s, sync, name, (10.0, y, 86.0, 26.0));
        kit::cycle(b, sheet, s, note, "NOTE", (104.0, y, 136.0, 26.0));
    }
}

fn expansion(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Expand · Upward · Ceiling", rect);
    let knobs: [(&str, &str); 5] = [
        (comp::id::EXPANDER_THRESHOLD, "Exp Thr"),
        (comp::id::EXPANDER_RATIO, "Exp Ratio"),
        (comp::id::UPWARD_THRESHOLD, "Up Thr"),
        (comp::id::UPWARD_RATIO, "Up Ratio"),
        (comp::id::CEILING, "Ceiling"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (28.0 + at as f64 * 51.5, 60.0), 28.0);
    }
}

fn sidechain(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Side-chain", rect);
    kit::segments(
        b,
        sheet,
        s,
        comp::id::SC_SOURCE,
        (10.0, 22.0, 130.0, 22.0),
        &["Internal", "External"],
    );
    kit::toggle(b, sheet, s, comp::id::SC_AUDITION, "LISTEN", (10.0, 50.0, 62.0, 22.0));
    kit::knob(b, sheet, s, comp::id::SIDECHAIN_HIGH_PASS, "HP", (30.0, 98.0), 26.0);
    kit::knob(b, sheet, s, comp::id::SIDECHAIN_LOW_PASS, "LP", (100.0, 98.0), 26.0);
    for band in 0..comp::SC_EQ_BANDS {
        let x = 146.0 + band as f64 * 127.0;
        let column = kit::section(b, s, "", (x, 22.0, 121.0, 106.0));
        let shape = comp::band_id(comp::id::SC_SHAPE, band);
        kit::cycle(b, sheet, column, &shape, &format!("B{}", band + 1), (4.0, 4.0, 113.0, 20.0));
        let parts: [(&str, &str); 3] = [(comp::id::SC_FREQ, "Freq"), (comp::id::SC_GAIN, "Gain"), (comp::id::SC_Q, "Q")];
        for (at, (base, short)) in parts.iter().enumerate() {
            let id = comp::band_id(base, band);
            kit::knob(b, sheet, column, &id, short, (21.0 + at as f64 * 40.0, 52.0), 22.0);
        }
    }
}

fn model(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Algorithm's own", rect);
    kit::label(b, s, "LA-2A model", (12.0, 24.0, 150.0), 8.5, DIM, TextAlign::Left);
    kit::label(b, s, "Profile macros", (132.0, 24.0, 110.0), 8.5, DIM, TextAlign::Left);
    kit::knob(b, sheet, s, comp::id::LA2A_PEAK_REDUCTION, "Peak Red.", (34.0, 72.0), 28.0);
    kit::knob(b, sheet, s, comp::id::LA2A_GAIN, "Gain", (90.0, 72.0), 28.0);
    kit::knob(b, sheet, s, comp::id::MACRO_1, "Macro 1", (158.0, 72.0), 28.0);
    kit::knob(b, sheet, s, comp::id::MACRO_2, "Macro 2", (214.0, 72.0), 28.0);
}

/// The automatic threshold, where the drive sits, and every level and
/// balance around the gain stage.
fn parallel(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Threshold · Drive · Balance", rect);
    kit::toggle(b, sheet, s, comp::id::AUTO_THRESHOLD, "AUTO THR", (10.0, 24.0, 104.0, 22.0));
    kit::label(b, s, "DRIVE", (10.0, 54.0, 60.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, comp::id::CHARACTER_PLACE, (10.0, 68.0, 104.0, 22.0), &[]);
    kit::label(b, s, "PANS", (124.0, 54.0, 60.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, comp::id::PAN_MODE, (124.0, 68.0, 90.0, 22.0), &["L/R", "M/S"]);
    let knobs: [(&str, &str); 8] = [
        (comp::id::SC_LEVEL, "SC Level"),
        (comp::id::INPUT_PAN, "In Pan"),
        (comp::id::WET_PAN, "Wet Pan"),
        (comp::id::DRY_GAIN, "Dry"),
        (comp::id::DRY_PAN, "Dry Pan"),
        (comp::id::MIX_OVER, "Mix +"),
        (comp::id::OUTPUT_LEVEL, "Out"),
        (comp::id::OUTPUT_PAN, "Out Pan"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (252.0 + at as f64 * 58.0, 50.0), 28.0);
    }
}

/// Each side-chain band on or off, and what its cut falls at (dB/oct).
fn sidechain_bands(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Side-chain bands · Cut slope", rect);
    for band in 0..comp::SC_EQ_BANDS {
        let x = 10.0 + band as f64 * 75.0;
        let on = comp::band_id(comp::id::SC_ON, band);
        let slope = comp::band_id(comp::id::SC_SLOPE, band);
        kit::toggle(b, sheet, s, &on, &format!("B{}", band + 1), (x, 28.0, 69.0, 24.0));
        kit::cycle(b, sheet, s, &slope, "", (x, 62.0, 69.0, 24.0));
    }
}

/// What the selected profile doesn't read, veiled: the measured LA-2A model
/// reads only its own Peak Reduction and Gain, the mix and the stereo link;
/// every other profile runs the extended core, which doesn't read the
/// LA-2A's two.
fn inert(b: &mut Builder<'_>, page: NodeId) {
    let profile = format!("{NS}/{}", comp::id::PROFILE);
    let la2a = comp::profiles::profile_index(comp::profiles::LA2A).map_or(2.0, |at| at as f64);
    let why = "Not used by the LA-2A model";
    for rect in [
        (12.0, 52.0, 860.0, 280.0),
        (12.0, 340.0, 1176.0, 26.0),
        (12.0, 374.0, 1176.0 * 8.0 / 9.0, 118.0),
        (12.0, 500.0, 1176.0, 152.0),
        (12.0, 660.0, 1176.0, 136.0),
        (12.0, 804.0, 918.0, 136.0),
        (1014.0, 72.0, 160.0, 90.0),
        (1089.0, 197.0, 92.0, 32.0),
        (18.0, 968.0, 114.0, 78.0),
    ] {
        kit::veil(b, page, rect, &profile, &[la2a], false, why);
    }
    kit::veil(
        b,
        page,
        (944.0, 828.0, 112.0, 104.0),
        &profile,
        &[la2a],
        true,
        "The LA-2A model's own",
    );
}
