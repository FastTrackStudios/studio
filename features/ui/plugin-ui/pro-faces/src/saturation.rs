//! The saturator's Pro, after Saturn 2: a page selector across the top
//! (Main, Multiband, Modulation, Matrix, XY Pads), the global input,
//! output and quality along the bottom on every page.
//!
//! - **Main**: the profile (the "Space", the algorithm), the circuit's
//!   drive and trims, the output, and the six-band emphasis EQ around it.
//! - **Multiband**: the band count, crossover mode and slopes, a band strip
//!   with each split's frequency and slope, and the selected band's style,
//!   drive, dynamics, tone, feedback, mix, level, switches and colour.
//! - **Modulation**: the selected source (XLFO, envelope generator,
//!   envelope follower or MIDI): its kind, rate, envelope and 16 steps.
//! - **Matrix**: the 50 routes, ten at a time: source, target, depth,
//!   bypass, invert.
//! - **XY Pads**: the six pads.
//!
//! Each page is a container that is a control of no value, shown while
//! the page selector is on it (Frame hides everything under a control
//! whose `show_if` fails, and stops it taking the hand); inside a page, a
//! band's, a source's and a group of routes' controls sit in containers of
//! their own selector the same way. The selectors are the face's own.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::widgets::Builder;
use saturation::multiband::{self as mb, indexed_id};

use crate::Pro;
use crate::kit::{self, ACCENT, DIM, FAINT, GROUND, Sheet};

const NS: &str = "sat";
const W: f64 = 1200.0;
const H: f64 = 820.0;
const POWER: &str = "sat/on";
/// The page selector, and each page's position on it.
const PAGE: &str = "sat/page";
const PAGES: &[&str] = &["Main", "Multiband", "Modulation", "Matrix", "XY Pads"];
/// The selected band, source and group of routes.
const BAND: &str = "sat/band";
const SOURCE: &str = "sat/source";
const ROUTES: &str = "sat/routes";
/// Routes shown at a time on the Matrix page.
const ROUTES_SHOWN: usize = 10;
/// Where the pages are: under the header, over the global strip.
const PAGE_RECT: (f64, f64, f64, f64) = (0.0, 48.0, W, 668.0);

/// The saturator's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn saturation() -> Pro {
    let mut sheet = Sheet::new(NS, saturation::parameters());
    let scene = plugin_faces::face::canvas("Saturation Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.saturation.pro");
    Pro {
        effect: "saturation",
        name: "Saturation",
        description: "Every part of the saturator: the profile and its circuit, the emphasis EQ, up to six bands with their styles and colour, eight modulation sources with 16 steps each, the 50-route matrix and six XY pads.",
        schema: effect_schemas::SATURATION_VERSION,
        scene,
        size: (W, H),
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: Vec::new(),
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
    global(b, sheet, page, (12.0, 724.0, 1176.0, 86.0));
    let pages: [fn(&mut Builder<'_>, &mut Sheet, NodeId); 5] = [main, multiband, modulation, matrix, pads];
    for (at, draw_page) in pages.iter().enumerate() {
        let container = kit::shown_when(b, page, PAGES[at], PAGE_RECT, PAGE, &[at as f64]);
        draw_page(b, sheet, container);
    }
}

fn header(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    kit::label(b, page, "SATURATION", (16.0, 15.0, 120.0), 12.0, ACCENT, TextAlign::Left);
    kit::local_segments(b, sheet, page, "page", "Page", PAGES, (132.0, 10.0, 520.0, 28.0));
    kit::toggle(b, sheet, page, mb::id::MB_ENABLED, "MULTIBAND", (668.0, 10.0, 100.0, 28.0));
    kit::toggle(b, sheet, page, "mb_bypass", "BYPASS ALL", (774.0, 10.0, 100.0, 28.0));
    kit::segments(b, sheet, page, "mb_channels", (880.0, 10.0, 170.0, 28.0), &["L / R", "M / S"]);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));
}

/// The multiband engine's global input, output, balance, mix and quality:
/// on every page.
fn global(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Global", rect);
    let knobs: [(&str, &str); 5] = [
        (mb::id::MB_INPUT, "Input"),
        ("mb_input_pan", "In Balance"),
        (mb::id::MB_OUTPUT, "Output"),
        ("mb_output_pan", "Out Balance"),
        (mb::id::MB_MIX, "Mix"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (46.0 + at as f64 * 72.0, 36.0), 28.0);
    }
    kit::toggle(b, sheet, s, mb::id::MB_AUTO_GAIN, "AUTO GAIN", (378.0, 22.0, 96.0, 24.0));
    kit::toggle(b, sheet, s, "mb_unrestricted", "FREE FEEDBACK", (378.0, 52.0, 96.0, 24.0));
    kit::label(b, s, "OVERSAMPLING", (490.0, 22.0, 120.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(
        b,
        sheet,
        s,
        mb::id::MB_OVERSAMPLE,
        (490.0, 36.0, 330.0, 26.0),
        &["Off", "2×", "4×", "8×", "16×", "32×"],
    );
    kit::label(b, s, "OFFLINE", (834.0, 22.0, 120.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(
        b,
        sheet,
        s,
        mb::id::MB_OFFLINE_OS,
        (834.0, 36.0, 330.0, 26.0),
        &["As live", "4× HQ", "8× HQ", "16× HQ", "32× HQ"],
    );
}

/// The profile, the circuit, the output and the emphasis EQ.
fn main(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    let s = kit::section(b, page, "Space", (12.0, 0.0, 1176.0, 96.0));
    kit::grid(b, sheet, s, saturation::id::PROFILE, (10.0, 22.0, 1156.0, 64.0), 9);

    let s = kit::section(b, page, "Circuit", (12.0, 104.0, 860.0, 220.0));
    kit::label(
        b,
        s,
        "Noon is the circuit as designed",
        (500.0, 6.0, 350.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    kit::knob(b, sheet, s, saturation::id::DRIVE, "Drive", (100.0, 96.0), 84.0);
    let trims: [(&str, &str); 5] = [
        (saturation::id::BIAS, "Bias"),
        (saturation::id::SAG, "Sag"),
        (saturation::id::TILT, "Tilt"),
        (saturation::id::CHARACTER_A, "Character A"),
        (saturation::id::CHARACTER_B, "Character B"),
    ];
    for (at, (id, short)) in trims.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (250.0 + at as f64 * 128.0, 92.0), 56.0);
    }

    let s = kit::section(b, page, "Output", (884.0, 104.0, 304.0, 220.0));
    kit::knob(b, sheet, s, saturation::id::OUTPUT, "Output", (80.0, 92.0), 56.0);
    kit::knob(b, sheet, s, saturation::id::MIX, "Mix", (224.0, 92.0), 56.0);

    let s = kit::section(b, page, "Emphasis", (12.0, 332.0, 1176.0, 336.0));
    kit::label(
        b,
        s,
        "Boost a band before the circuit and it drives harder; the same cut after puts the balance back",
        (400.0, 6.0, 766.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    for band in 0..saturation::EMPHASIS_BANDS {
        let id = |base: &str| saturation::band_id(base, band);
        let column = kit::section(b, s, "", (10.0 + band as f64 * 193.0, 24.0, 186.0, 300.0));
        kit::label(
            b,
            column,
            &format!("BAND {}", band + 1),
            (10.0, 8.0, 100.0),
            8.5,
            DIM,
            TextAlign::Left,
        );
        kit::segments(
            b,
            sheet,
            column,
            &id(saturation::id::EMPHASIS_SHAPE),
            (8.0, 26.0, 170.0, 24.0),
            &["Bell", "Lo Shelf", "Hi Shelf"],
        );
        kit::knob(b, sheet, column, &id(saturation::id::EMPHASIS_FREQ), "Freq", (93.0, 102.0), 56.0);
        kit::knob(b, sheet, column, &id(saturation::id::EMPHASIS_GAIN), "Gain", (50.0, 206.0), 44.0);
        kit::knob(b, sheet, column, &id(saturation::id::EMPHASIS_Q), "Q", (136.0, 206.0), 44.0);
    }
}

/// The bands: their count, the crossovers, and the selected band's every
/// control.
fn multiband(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    let s = kit::section(b, page, "Bands", (12.0, 0.0, 1176.0, 200.0));
    kit::label(b, s, "COUNT", (10.0, 28.0, 60.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, mb::id::MB_BAND_COUNT, (56.0, 22.0, 270.0, 24.0), &[]);
    kit::label(b, s, "CROSSOVER", (352.0, 28.0, 80.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(
        b,
        sheet,
        s,
        mb::id::MB_XOVER_MODE,
        (424.0, 22.0, 250.0, 24.0),
        &["Minimum Phase", "Linear Phase"],
    );
    kit::label(b, s, "SLOPE", (700.0, 28.0, 60.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(
        b,
        sheet,
        s,
        mb::id::MB_XOVER_SLOPE,
        (746.0, 22.0, 420.0, 24.0),
        &["6 dB", "12 dB", "24 dB", "36 dB", "48 dB"],
    );

    // The strip: one tab per band (the face's own selector of the band
    // below), each split between two tabs, shown while there are bands
    // either side of it.
    let count = format!("{NS}/{}", mb::id::MB_BAND_COUNT);
    let names: Vec<String> = (1..=mb::MAX_BANDS).map(|n| format!("Band {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let strip = (10.0, 58.0, 1156.0, 30.0);
    let tabs = kit::local_segments(b, sheet, s, "band", "Band", &names, strip);
    let cells: Vec<NodeId> = b.scene.node(tabs).map(|n| n.children.clone()).unwrap_or_default();
    for (at, cell) in cells.into_iter().enumerate().skip(1) {
        let at_least: Vec<f64> = (at..mb::MAX_BANDS).map(|v| v as f64).collect();
        kit::only_when_any(b, cell, &count, &at_least);
    }
    let each = strip.2 / mb::MAX_BANDS as f64;
    for split in 0..mb::MAX_CROSSOVERS {
        let x = strip.0 + each * (split + 1) as f64;
        let shown: Vec<f64> = (split + 1..mb::MAX_BANDS).map(|v| v as f64).collect();
        let freq = indexed_id(mb::id::MB_XOVER_FREQ, split);
        let knob = kit::knob(b, sheet, s, &freq, &format!("Split {}", split + 1), (x, 116.0), 36.0);
        kit::only_when_any(b, knob, &count, &shown);
        let slope = indexed_id("mb_slope", split);
        let chip = kit::cycle(b, sheet, s, &slope, "SLOPE", (x - 66.0, 166.0, 132.0, 24.0));
        kit::only_when_any(b, chip, &count, &shown);
    }

    let rect = (12.0, 208.0, 1176.0, 452.0);
    for band in 0..mb::MAX_BANDS {
        let area = kit::shown_when(b, page, &format!("Band {}", band + 1), rect, BAND, &[band as f64]);
        selected_band(b, sheet, area, band);
    }
}

/// Band `band`'s controls, in its container.
fn selected_band(b: &mut Builder<'_>, sheet: &mut Sheet, area: NodeId, band: usize) {
    let id = |base: &str| indexed_id(base, band);
    let s = kit::section(b, area, &format!("Band {}", band + 1), (0.0, 0.0, 1176.0, 452.0));
    kit::label(b, s, "STYLE", (10.0, 22.0, 60.0), 8.0, FAINT, TextAlign::Left);
    kit::grid(b, sheet, s, &id(mb::id::BAND_STYLE), (10.0, 36.0, 610.0, 232.0), 5);

    kit::knob(b, sheet, s, &id(mb::id::BAND_DRIVE), "Drive", (700.0, 78.0), 64.0);
    let row: [(&str, &str); 4] = [
        (mb::id::BAND_DYNAMICS, "Dynamics"),
        (mb::id::BAND_TONE, "Tone"),
        (mb::id::BAND_FEEDBACK, "Feedback"),
        (mb::id::BAND_FB_FREQ, "FB Freq"),
    ];
    for (at, (base, short)) in row.iter().enumerate() {
        kit::knob(b, sheet, s, &id(base), short, (810.0 + at as f64 * 90.0, 74.0), 48.0);
    }
    kit::knob(b, sheet, s, &id(mb::id::BAND_MIX), "Mix", (700.0, 198.0), 48.0);
    kit::knob(b, sheet, s, &id(mb::id::BAND_LEVEL), "Level", (810.0, 198.0), 48.0);
    let switches: [(&str, &str); 4] = [
        (mb::id::BAND_AUTO_GAIN, "AUTO GAIN"),
        (mb::id::BAND_SOLO, "SOLO"),
        (mb::id::BAND_MUTE, "MUTE"),
        (mb::id::BAND_BYPASS, "BYPASS"),
    ];
    for (at, (base, text)) in switches.iter().enumerate() {
        let (col, line) = ((at % 2) as f64, (at / 2) as f64);
        kit::toggle(
            b,
            sheet,
            s,
            &id(base),
            text,
            (880.0 + col * 146.0, 176.0 + line * 34.0, 138.0, 26.0),
        );
    }

    let c = kit::section(b, s, "Colour", (10.0, 280.0, 1156.0, 160.0));
    let colour: [(&str, &str); 6] = [
        ("mb_drive_pan", "Drive Pan"),
        ("mb_level_pan", "Level Pan"),
        ("mb_bass", "Bass"),
        ("mb_mid", "Mid"),
        ("mb_treble", "Treble"),
        ("mb_presence", "Presence"),
    ];
    let step = 1156.0 / colour.len() as f64;
    for (at, (base, short)) in colour.iter().enumerate() {
        kit::knob(b, sheet, c, &id(base), short, (step * (at as f64 + 0.5), 60.0), 48.0);
    }
}

/// The modulation sources, one at a time.
fn modulation(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    let names: Vec<String> = (1..=mb::MAX_MOD_SOURCES).map(|n| format!("Source {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    kit::local_segments(b, sheet, page, "source", "Source", &names, (12.0, 0.0, 1176.0, 28.0));
    for source in 0..mb::MAX_MOD_SOURCES {
        let area = kit::shown_when(
            b,
            page,
            &format!("Source {}", source + 1),
            (0.0, 36.0, W, 632.0),
            SOURCE,
            &[source as f64],
        );
        mod_source(b, sheet, area, source);
    }
}

/// Source `source`'s controls, in its container.
fn mod_source(b: &mut Builder<'_>, sheet: &mut Sheet, area: NodeId, source: usize) {
    let id = |base: &str| indexed_id(base, source);

    let s = kit::section(b, area, "Source", (12.0, 0.0, 300.0, 224.0));
    kit::segments(
        b,
        sheet,
        s,
        &id(mb::id::MOD_KIND),
        (10.0, 22.0, 280.0, 24.0),
        &["XLFO", "Env Gen", "Follower", "MIDI"],
    );
    kit::cycle(b, sheet, s, &id(mb::id::MOD_MODE), "MODE", (10.0, 54.0, 280.0, 24.0));
    kit::label(b, s, "MIDI TRIGGER", (10.0, 86.0, 120.0), 8.0, FAINT, TextAlign::Left);
    kit::segments(b, sheet, s, &id("mod_trigger"), (10.0, 98.0, 280.0, 24.0), &[]);
    kit::knob(b, sheet, s, &id("mod_cc"), "Controller", (44.0, 160.0), 36.0);
    kit::knob(b, sheet, s, &id("mod_random"), "Random", (116.0, 160.0), 36.0);
    kit::cycle(b, sheet, s, &id("mod_curve"), "CURVE", (160.0, 134.0, 130.0, 24.0));
    kit::toggle(b, sheet, s, &id("mod_transients"), "TRANSIENTS", (160.0, 166.0, 130.0, 24.0));

    let s = kit::section(b, area, "Rate", (320.0, 0.0, 430.0, 224.0));
    kit::toggle(b, sheet, s, &id(mb::id::MOD_SYNC), "SYNC", (10.0, 22.0, 64.0, 24.0));
    kit::cycle(b, sheet, s, &id(mb::id::MOD_NOTE), "NOTE", (80.0, 22.0, 140.0, 24.0));
    kit::segments(
        b,
        sheet,
        s,
        &id("mod_period"),
        (226.0, 22.0, 194.0, 24.0),
        &["×1", "×2", "×4", "×8", "×16"],
    );
    let rate: [(&str, &str); 5] = [
        (mb::id::MOD_RATE, "Rate"),
        ("mod_offset", "Rate Offset"),
        ("mod_balance", "Balance"),
        (mb::id::MOD_ATTACK, "Attack · Phase"),
        (mb::id::MOD_RELEASE, "Release · Glide"),
    ];
    for (at, (base, short)) in rate.iter().enumerate() {
        kit::knob(b, sheet, s, &id(base), short, (46.0 + at as f64 * 84.0, 96.0), 44.0);
    }
    kit::label(
        b,
        s,
        "Sync picks the note; free, the rate. Attack and release are the envelopes', phase and glide the XLFO's",
        (10.0, 196.0, 410.0),
        7.5,
        FAINT,
        TextAlign::Left,
    );

    let s = kit::section(b, area, "Envelope", (758.0, 0.0, 430.0, 224.0));
    let envelope: [(&str, &str); 5] = [
        ("mod_delay", "Delay"),
        ("mod_hold", "Hold"),
        ("mod_decay", "Decay"),
        ("mod_sustain", "Sustain"),
        ("mod_threshold", "Threshold"),
    ];
    for (at, (base, short)) in envelope.iter().enumerate() {
        kit::knob(b, sheet, s, &id(base), short, (46.0 + at as f64 * 84.0, 58.0), 40.0);
    }
    let slopes: [(&str, &str); 3] = [
        ("mod_attack_shape", "Attack Slope"),
        ("mod_decay_shape", "Decay Slope"),
        ("mod_release_shape", "Release Slope"),
    ];
    for (at, (base, short)) in slopes.iter().enumerate() {
        kit::knob(b, sheet, s, &id(base), short, (46.0 + at as f64 * 84.0, 150.0), 40.0);
    }
    kit::toggle(b, sheet, s, &id("mod_neutral"), "NEUTRAL SUSTAIN", (276.0, 140.0, 144.0, 26.0));

    steps(b, sheet, area, source, (12.0, 232.0, 1176.0, 400.0));
}

/// Source `source`'s 16 steps: each one's value, shape, glide and
/// variation in a column, the pattern's length and snap beside them.
fn steps(b: &mut Builder<'_>, sheet: &mut Sheet, area: NodeId, source: usize, rect: (f64, f64, f64, f64)) {
    let id = |base: &str| indexed_id(base, source);
    let s = kit::section(b, area, "16 Steps", rect);
    kit::knob(b, sheet, s, &id("mod_length"), "Steps", (42.0, 60.0), 40.0);
    kit::toggle(b, sheet, s, &id("mod_snap"), "SNAP", (12.0, 120.0, 60.0, 24.0));
    kit::label(b, s, "VALUE", (10.0, 184.0, 64.0), 8.0, FAINT, TextAlign::Left);
    kit::label(b, s, "SHAPE", (10.0, 246.0, 64.0), 8.0, FAINT, TextAlign::Left);
    kit::label(b, s, "GLIDE", (10.0, 292.0, 64.0), 8.0, FAINT, TextAlign::Left);
    kit::label(b, s, "VARIATION", (10.0, 352.0, 64.0), 8.0, FAINT, TextAlign::Left);
    let (first, each) = (84.0, (rect.2 - 84.0 - 8.0) / 16.0);
    for step in 0..16 {
        let n = step + 1;
        let x = first + step as f64 * each;
        let cx = x + each / 2.0;
        kit::label(b, s, &n.to_string(), (x, 22.0, each), 8.5, DIM, TextAlign::Center);
        kit::lane(b, sheet, s, &id(&format!("mod_step_{n}")), (cx - 13.0, 38.0, 26.0, 176.0), true);
        kit::step_chip(b, sheet, s, &id(&format!("mod_shape_{n}")), (x + 3.0, 238.0, each - 6.0, 24.0));
        kit::knob(b, sheet, s, &id(&format!("mod_glide_{n}")), " ", (cx, 290.0), 28.0);
        kit::knob(b, sheet, s, &id(&format!("mod_variation_{n}")), " ", (cx, 348.0), 28.0);
    }
}

/// The routes, ten at a time.
fn matrix(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    let groups: Vec<String> = (0..mb::MAX_MOD_SLOTS / ROUTES_SHOWN)
        .map(|g| format!("Routes {}–{}", g * ROUTES_SHOWN + 1, (g + 1) * ROUTES_SHOWN))
        .collect();
    let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
    kit::local_segments(b, sheet, page, "routes", "Routes", &groups, (12.0, 0.0, 1176.0, 28.0));
    let heads: [(&str, f64); 6] = [
        ("ROUTE", 22.0),
        ("SOURCE", 72.0),
        ("TARGET (DRAG, OR ALT+DOUBLE-CLICK TO TYPE)", 302.0),
        ("DEPTH", 874.0),
        ("BYPASS", 1062.0),
        ("INVERT", 1130.0),
    ];
    for (text, x) in heads {
        kit::label(b, page, text, (x, 38.0, 300.0), 8.0, FAINT, TextAlign::Left);
    }
    for (group, name) in groups.iter().enumerate() {
        let area = kit::shown_when(b, page, name, (0.0, 54.0, W, 610.0), ROUTES, &[group as f64]);
        for row in 0..ROUTES_SHOWN {
            route(b, sheet, area, group * ROUTES_SHOWN + row, row as f64 * 61.0);
        }
    }
}

/// Route `slot`'s row at `y` in its group's container.
fn route(b: &mut Builder<'_>, sheet: &mut Sheet, area: NodeId, slot: usize, y: f64) {
    let id = |base: &str| indexed_id(base, slot);
    let s = kit::section(b, area, "", (12.0, y, 1176.0, 54.0));
    kit::label(b, s, &(slot + 1).to_string(), (10.0, 19.0, 40.0), 12.0, DIM, TextAlign::Left);
    kit::strip(b, sheet, s, &id(mb::id::MOD_SRC), "", (48.0, 14.0, 220.0, 28.0));
    kit::strip(b, sheet, s, &id(mb::id::MOD_TARGET), "", (278.0, 14.0, 560.0, 28.0));
    kit::strip(b, sheet, s, &id(mb::id::MOD_DEPTH), "", (848.0, 14.0, 188.0, 28.0));
    kit::toggle(b, sheet, s, &id("mod_bypass"), "BYPASS", (1046.0, 14.0, 58.0, 28.0));
    kit::toggle(b, sheet, s, &id("mod_invert"), "INVERT", (1110.0, 14.0, 58.0, 28.0));
}

/// The six XY pads: each one's X and Y (sources for the matrix, `Pad n X`)
/// and whether it swings both ways.
fn pads(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId) {
    for pad in 0..mb::PADS {
        let (col, row) = ((pad % 3) as f64, (pad / 3) as f64);
        let s = kit::section(
            b,
            page,
            &format!("Pad {}", pad + 1),
            (12.0 + col * 396.0, row * 336.0, 384.0, 328.0),
        );
        let x = indexed_id("pad_X", pad);
        let y = indexed_id("pad_Y", pad);
        kit::pad(b, sheet, s, &x, &y, (12.0, 30.0, 270.0));
        kit::knob_again(b, sheet, s, &x, "X", (334.0, 66.0), 40.0);
        kit::knob_again(b, sheet, s, &y, "Y", (334.0, 160.0), 40.0);
        kit::toggle(b, sheet, s, &indexed_id("pad_bipolar", pad), "BIPOLAR", (292.0, 260.0, 82.0, 26.0));
        kit::label(
            b,
            s,
            &format!("Routes: Pad {} X · Y", pad + 1),
            (220.0, 6.0, 154.0),
            8.0,
            FAINT,
            TextAlign::Right,
        );
    }
}
