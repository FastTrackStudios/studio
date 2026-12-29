//! The modulation effect's Pro, after a modern chorus, flanger, phaser and
//! tremolo: the circuit (the profile, the algorithm) across the top with
//! what it is for, the motion picture (frame's `viz.mod_lfo`, one per
//! family: the chorus's sweep, the flanger's comb, the vibrato's pitch,
//! the tremolo's level, the wah's moving band) beside the levels, then
//! the rate (in Hz, or a note when synced) and depth, and the circuit's
//! four knobs, named for what each does on the chosen circuit.
//!
//! The picture moves at the rate; its depth is fixed (the Pro shows
//! depth in %, the picture reads 0…1).

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::widgets::Builder;
use modulation::profiles::{CATEGORIES, PROFILES};
use parameters::{Parameter, ParameterId, Taper, Unit};

use crate::Pro;
use crate::kit::{self, ACCENT, DIM, FAINT, GROUND, Input, Sheet};

const NS: &str = "modulation";
const W: f64 = 1200.0;
const H: f64 = 610.0;
const POWER: &str = "modulation/on";
const PROFILE: &str = "modulation/profile";
/// The rate's range in Hz (`modulation_dsp::profiles::rate_hz_from`).
const RATE_HZ: (f64, f64) = (0.05, 20.0);

/// The modulation effect's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn modulation() -> Pro {
    let mut sheet = Sheet::new(NS, modulation::parameters());
    let scene = plugin_faces::face::canvas("Modulation Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.modulation.pro");
    Pro {
        effect: "modulation",
        name: "Modulation",
        description: "Every part of the modulation effect: its 22 circuits (chorus, flanger, vibrato, tremolo, wah), the rate in Hz or synced to a note, depth, mix, output, and each circuit's four knobs by what they do.",
        schema: effect_schemas::MODULATION_VERSION,
        scene,
        size: (W, H),
        sizes: Vec::new(),
        controls: sheet.controls,
        views: sheet.views,
        meters: vec![(format!("{NS}/in"), "input".into()), (format!("{NS}/out"), "output".into())],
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

    kit::label(b, page, "MODULATION", (16.0, 15.0, 160.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));

    let circuit = kit::section(b, page, "Circuit", (12.0, 48.0, 1176.0, 104.0));
    kit::grid(b, sheet, circuit, modulation::id::PROFILE, (10.0, 22.0, 1156.0, 56.0), 11);
    let voices: Vec<&str> = PROFILES.iter().map(|p| p.voice).collect();
    kit::line_per_option(b, circuit, PROFILE, &voices, (12.0, 84.0, 1150.0), 9.0, DIM);

    // The rate in Hz, which the contract's 0…1 knob is as a log.
    let rate = Parameter::new(
        ParameterId::name(modulation::id::RATE),
        "Rate",
        Unit::Hertz,
        RATE_HZ.0,
        RATE_HZ.1,
        1.0,
    )
    .with_taper(Taper::Logarithmic);
    sheet.map(
        modulation::id::RATE,
        modulation::id::RATE,
        rate,
        &crate::hardware::exponential(RATE_HZ.0, RATE_HZ.1),
    );
    pictures(b, sheet, page, (12.0, 160.0, 860.0, 220.0));

    let out = kit::section(b, page, "Output", (884.0, 160.0, 304.0, 220.0));
    kit::levels(b, out, NS, (18.0, 28.0, 160.0));
    kit::knob(b, sheet, out, modulation::id::MIX, "Mix", (170.0, 92.0), 52.0);
    kit::knob(b, sheet, out, modulation::id::OUTPUT, "Output", (254.0, 92.0), 52.0);

    motion(b, sheet, page, (12.0, 388.0, 470.0, 210.0));
    knobs(b, sheet, page, (490.0, 388.0, 698.0, 210.0));
}

/// The picture of each family (frame's engine index for it), shown while
/// one of its circuits is chosen. The wah's is the phaser's moving band.
fn pictures(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    // What the pictures read in 0…1, from the parameters the knobs show in %.
    let depth = sheet.view("depth_picture", modulation::id::DEPTH, "@same", (0.0, 1.0));
    let mix = sheet.view("mix_picture", modulation::id::MIX, "@same", (0.0, 1.0));
    let engines = [("chorus", 0.0), ("flanger", 1.0), ("vibrato", 4.0), ("tremolo", 3.0), ("wah", 2.0)];
    for (family, engine) in engines {
        let members: Vec<f64> = CATEGORIES
            .iter()
            .find(|c| c.id == family)
            .map(|c| {
                c.profiles
                    .iter()
                    .filter_map(|id| modulation::profiles::profile_index(id))
                    .map(|at| at as f64)
                    .collect()
            })
            .unwrap_or_default();
        let shown = kit::shown_when(b, page, family, (x, y, w, h), PROFILE, &members);
        let place = Place::new("Motion").size(w).options(&[&format!("ns={NS}"), &format!("h={h}")]);
        let id = frame::surface::kit::place(b, shown, "viz.mod_lfo", &place).unwrap_or_else(|e| panic!("{e}"));
        kit::move_to(b, id, 0.0, 0.0);
        let (depth, mix) = (depth.clone(), mix.clone());
        kit::rebind(b, id, move |name| match name {
            "rate" => Some(Input::At(format!("{NS}/{}", modulation::id::RATE))),
            "on" => Some(Input::At(POWER.into())),
            "depth" => Some(Input::At(depth.clone())),
            "mix" => Some(Input::At(mix.clone())),
            "engine" => Some(Input::Fixed(engine)),
            _ => None,
        });
    }
}

/// The rate, free or synced to a note, and the depth.
fn motion(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Motion", rect);
    kit::knob_again(b, sheet, s, modulation::id::RATE, "Rate", (80.0, 96.0), 72.0);
    kit::knob(b, sheet, s, modulation::id::DEPTH, "Depth", (230.0, 96.0), 72.0);
    kit::toggle(b, sheet, s, modulation::id::RATE_SYNC, "SYNC", (330.0, 56.0, 120.0, 30.0));
    kit::note(sheet, modulation::id::RATE_NOTE);
    kit::strip_again(b, sheet, s, modulation::id::RATE_NOTE, "NOTE", (330.0, 100.0, 120.0, 30.0));
    kit::label(
        b,
        s,
        "Synced, one cycle is the note",
        (330.0, 140.0, 130.0),
        8.0,
        FAINT,
        TextAlign::Left,
    );
}

/// The circuit's four knobs, each named (above it) for what it does on
/// the chosen circuit.
fn knobs(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Circuit Knobs", rect);
    kit::label(
        b,
        s,
        "Noon is the circuit as designed",
        (400.0, 6.0, 288.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    let ids = [
        modulation::id::KNOB_A,
        modulation::id::KNOB_B,
        modulation::id::KNOB_C,
        modulation::id::KNOB_D,
    ];
    let step = rect.2 / ids.len() as f64;
    for (at, id) in ids.iter().enumerate() {
        let legend = format!("Knob {}", ["A", "B", "C", "D"][at]);
        kit::knob(b, sheet, s, id, &legend, (step * (at as f64 + 0.5), 124.0), 60.0);
    }
    for (at, profile) in PROFILES.iter().enumerate() {
        let shown = kit::shown_when(b, s, profile.id, (0.0, 34.0, rect.2, 18.0), PROFILE, &[at as f64]);
        for (slot, knob) in profile.voicing.knobs.iter().enumerate() {
            let role = match format!("{:?}", knob.role).as_str() {
                "None" => "not used".to_string(),
                "Colour" => "COLOUR".to_string(),
                other => other.to_uppercase(),
            };
            kit::label(b, shown, &role, (step * slot as f64, 0.0, step), 10.0, ACCENT, TextAlign::Center);
        }
    }
}
