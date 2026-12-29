//! The reverb's Pro, after Pro-R: the space (the profile, the algorithm)
//! across the top with what it is for, the decay picture (frame's
//! `viz.reverb_space`) beside the levels, the mix and the width, then the
//! decay (as a share, a time or a note), the pre-delay (free or a note),
//! the tail's character, the algorithms' own controls, and the two EQs:
//! the decay rate's by frequency, and the one after the tail. Along the
//! foot, what is done to the tail as a whole: freeze, ducking and the gate.
//!
//! The picture's decay is the decay time and its pre-delay the pre-delay
//! (each its note's length at the host's tempo when synced), its beat grid
//! the host's tempo; density, mix and damping reach it through views (the
//! Pro shows them in %, the picture reads 0…1).

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use crate::Pro;
use crate::kit::{self, ACCENT, DIM, FAINT, GROUND, Input, Sheet};

const NS: &str = "reverb";
const W: f64 = 1200.0;
const H: f64 = 1024.0;
const POWER: &str = "reverb/on";
const PROFILE: &str = "reverb/profile";
const DECAY_MODE: &str = "reverb/decay_mode";
const PRE_SYNC: &str = "reverb/pre_sync";
const EQ_PAGE: &str = "reverb/eq_page";
const GATE_SYNC: &str = "reverb/gate_sync";

/// The reverb's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn reverb() -> Pro {
    let mut sheet = Sheet::new(NS, reverb::parameters());
    let scene = plugin_faces::face::canvas("Reverb Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.reverb.pro");
    Pro {
        effect: "reverb",
        name: "Reverb",
        description: "Every part of the reverb: its 23 spaces, the decay as a share, a time or a note, the pre-delay, size, damping, tone, diffusion, modulation and bass, each algorithm's own controls, the decay rate over everything and its eight-band EQ, the six-band EQ after the tail, freeze, ducking and the gate.",
        schema: effect_schemas::REVERB_VERSION,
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

    kit::label(b, page, "REVERB", (16.0, 15.0, 120.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));

    let space = kit::section(b, page, "Space", (12.0, 48.0, 1176.0, 128.0));
    kit::grid(b, sheet, space, reverb::id::PROFILE, (10.0, 22.0, 1156.0, 78.0), 8);
    let voices: Vec<&str> = reverb::profiles::PROFILES.iter().map(|p| p.voice).collect();
    kit::line_per_option(b, space, PROFILE, &voices, (12.0, 108.0, 1150.0), 9.0, DIM);

    picture(b, sheet, page, (12.0, 184.0, 860.0, 200.0));
    let out = kit::section(b, page, "Output", (884.0, 184.0, 304.0, 200.0));
    kit::levels(b, out, NS, (18.0, 28.0, 140.0));
    kit::knob(b, sheet, out, reverb::id::MIX, "Mix", (180.0, 58.0), 46.0);
    let width = Parameter::new(
        ParameterId::name(reverb::id::WIDTH),
        "Width",
        Unit::Other("%".into()),
        0.0,
        200.0,
        100.0,
    );
    sheet.map(reverb::id::WIDTH, reverb::id::WIDTH, width, "@linear{slope 0.01, at 0}");
    kit::knob_again(b, sheet, out, reverb::id::WIDTH, "Width", (260.0, 58.0), 46.0);
    kit::knob(b, sheet, out, reverb::id::WET_GAIN, "Wet Level", (220.0, 144.0), 46.0);

    decay(b, sheet, page, (12.0, 392.0, 560.0, 170.0));
    character(b, sheet, page, (580.0, 392.0, 608.0, 170.0));
    algorithm(b, sheet, page, (12.0, 570.0, 372.0, 328.0));
    eq(b, sheet, page, (392.0, 570.0, 796.0, 328.0));
    tail(b, sheet, page, (12.0, 906.0, 1176.0, 106.0));
}

/// Frame's decay picture, its decay the decay time.
fn picture(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    // What the picture reads in its own units (0…1), from the parameters
    // the knobs show in %; and the space's family, which it draws by.
    let density = sheet.view("density_picture", reverb::id::DIFFUSION, "@same", (0.0, 1.0));
    let mix = sheet.view("mix_picture", reverb::id::MIX, "@same", (0.0, 1.0));
    let damp = sheet.view("damp_picture", reverb::id::DAMPING, "@same", (0.0, 1.0));
    // Sync is the decay mode's third choice (`DECAY_MODE_LABELS`).
    let sync = reverb::DECAY_MODE_LABELS
        .iter()
        .position(|l| *l == "Sync")
        .expect("the decay has a Sync mode") as f64;
    let decay = sheet.synced_view(
        "decay_picture",
        reverb::id::DECAY_TIME,
        (0.0, reverb::MAX_DECAY_S),
        (reverb::id::DECAY_MODE, sync, reverb::id::DECAY_NOTE),
    );
    let predelay = sheet.synced_view(
        "predelay_picture",
        reverb::id::PREDELAY,
        (0.0, 10_000.0),
        (reverb::id::PREDELAY_SYNC, 1.0, reverb::id::PREDELAY_NOTE),
    );
    let bpm = sheet.tempo_view();
    let categories: Vec<(&str, &[&str])> = reverb::profiles::CATEGORIES.iter().map(|c| (c.id, c.profiles)).collect();
    let families = ["room", "hall", "plate", "spring", "ambient", "random", "special", "ir"];
    let law = crate::family_law(reverb::profiles::PROFILES.iter().map(|p| p.id), &categories, &families);
    let of = crate::marks::family_of(reverb::profiles::PROFILES.iter().map(|p| p.id), &categories, &families);
    let family = sheet.view("family_picture", reverb::id::PROFILE, &law, (0.0, 7.0));
    let place = Place::new("Space").size(w).options(&[&format!("ns={NS}"), &format!("h={h}")]);
    let id = frame::surface::kit::place(b, page, "viz.reverb_space", &place).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, x, y);
    kit::rebind(b, id, |name| match name {
        "decay" => Some(Input::At(decay.clone())),
        "predelay" => Some(Input::At(predelay.clone())),
        "on" => Some(Input::At(POWER.into())),
        "density" => Some(Input::At(density.clone())),
        "mix" => Some(Input::At(mix.clone())),
        "damp" => Some(Input::At(damp.clone())),
        "bpm" => Some(Input::At(bpm.clone())),
        "family" => Some(Input::At(family.clone())),
        _ => None,
    });
    // The space's family where the shader can't draw it.
    use crate::marks::{Family, Mark};
    let marks = [
        Family {
            name: "room",
            mark: Mark::Flutter,
            color: "#90e0ef",
        },
        Family {
            name: "hall",
            mark: Mark::Swell,
            color: "#4cc9f0",
        },
        Family {
            name: "plate",
            mark: Mark::Ring,
            color: "#e9c46a",
        },
        Family {
            name: "spring",
            mark: Mark::Coil,
            color: "#f4a261",
        },
        Family {
            name: "ambient",
            mark: Mark::Haze,
            color: "#b388ff",
        },
        Family {
            name: "random",
            mark: Mark::Scatter,
            color: "#80ed99",
        },
        Family {
            name: "special",
            mark: Mark::Cliff,
            color: "#ff8fab",
        },
        Family {
            name: "convolution",
            mark: Mark::Spikes,
            color: "#ffd166",
        },
    ];
    crate::marks::family_marks(b, id, (w, h), PROFILE, &marks, &of);
}

/// The decay (a share, a time or a note, by its mode), the size, and the
/// pre-delay (free, or a note when synced).
fn decay(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Decay", rect);
    kit::segments(b, sheet, s, reverb::id::DECAY_MODE, (16.0, 26.0, 200.0, 24.0), &[]);
    let share = kit::knob(b, sheet, s, reverb::id::DECAY, "Decay", (70.0, 100.0), 52.0);
    kit::only_when(b, share, DECAY_MODE, 0.0);
    let time = kit::knob(b, sheet, s, reverb::id::DECAY_TIME, "Decay Time", (70.0, 100.0), 52.0);
    kit::only_when(b, time, DECAY_MODE, 1.0);
    kit::note(sheet, reverb::id::DECAY_NOTE);
    let note = kit::strip_again(b, sheet, s, reverb::id::DECAY_NOTE, "NOTE", (16.0, 86.0, 112.0, 30.0));
    kit::only_when(b, note, DECAY_MODE, 2.0);
    kit::knob(b, sheet, s, reverb::id::SIZE, "Size", (190.0, 100.0), 52.0);

    b.add(s, draw::rect("rule", 270.0, 26.0, 1.0, 128.0, draw::solid(kit::LINE)));
    kit::label(b, s, "PRE-DELAY", (290.0, 32.0, 90.0), 8.0, FAINT, TextAlign::Left);
    kit::toggle(b, sheet, s, reverb::id::PREDELAY_SYNC, "SYNC", (380.0, 26.0, 70.0, 24.0));
    let free = kit::knob(b, sheet, s, reverb::id::PREDELAY, "Pre-Delay", (340.0, 100.0), 52.0);
    kit::only_when(b, free, PRE_SYNC, 0.0);
    kit::note(sheet, reverb::id::PREDELAY_NOTE);
    let note = kit::strip_again(b, sheet, s, reverb::id::PREDELAY_NOTE, "NOTE", (290.0, 86.0, 112.0, 30.0));
    kit::only_when(b, note, PRE_SYNC, 1.0);

    b.add(s, draw::rect("rule", 466.0, 26.0, 1.0, 128.0, draw::solid(kit::LINE)));
    kit::knob(b, sheet, s, reverb::id::DECAY_RATE_ALL, "Rate", (513.0, 100.0), 52.0);
}

/// What is done to the tail as a whole: held, ducked under what plays, and
/// gated a hold after it stops.
fn tail(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Tail", rect);
    kit::toggle(b, sheet, s, reverb::id::FREEZE, "FREEZE", (24.0, 42.0, 120.0, 32.0));
    b.add(s, draw::rect("rule", 176.0, 20.0, 1.0, 72.0, draw::solid(kit::LINE)));
    kit::knob(b, sheet, s, reverb::id::DUCK, "Ducking", (246.0, 52.0), 40.0);
    b.add(s, draw::rect("rule", 316.0, 20.0, 1.0, 72.0, draw::solid(kit::LINE)));
    kit::toggle(b, sheet, s, reverb::id::GATE, "GATE", (344.0, 42.0, 120.0, 32.0));
    kit::toggle(b, sheet, s, reverb::id::GATE_SYNC, "SYNC", (484.0, 46.0, 70.0, 24.0));
    let free = kit::knob(b, sheet, s, reverb::id::GATE_HOLD, "Hold", (636.0, 52.0), 40.0);
    kit::only_when(b, free, GATE_SYNC, 0.0);
    kit::note(sheet, reverb::id::GATE_NOTE);
    let note = kit::strip_again(b, sheet, s, reverb::id::GATE_NOTE, "HOLD", (580.0, 42.0, 112.0, 30.0));
    kit::only_when(b, note, GATE_SYNC, 1.0);
}

/// The tail's character.
fn character(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Character", rect);
    let knobs: [(&str, &str); 5] = [
        (reverb::id::DAMPING, "Damping"),
        (reverb::id::TONE, "Tone"),
        (reverb::id::DIFFUSION, "Diffusion"),
        (reverb::id::MODULATION, "Modulation"),
        (reverb::id::BASS, "Bass"),
    ];
    let step = rect.2 / knobs.len() as f64;
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (step * (at as f64 + 0.5), 92.0), 48.0);
    }
}

/// The algorithms' own controls, each read by the spaces that have it.
fn algorithm(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Algorithm", rect);
    kit::label(
        b,
        s,
        "Each space reads the ones it has",
        (150.0, 6.0, 212.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    let knobs: [(&str, &str); 8] = [
        (reverb::id::CHARACTER_A, "Character A"),
        (reverb::id::CHARACTER_B, "Character B"),
        (reverb::id::SHIMMER_INTERVAL, "Interval"),
        (reverb::id::SPRINGS, "Springs"),
        (reverb::id::HARMONICS, "Harmonics"),
        (reverb::id::SINGERS, "Singers"),
        (reverb::id::REGEN, "Regen"),
        (reverb::id::CHOP, "Chop"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        let (col, row) = ((at % 4) as f64, (at / 4) as f64);
        kit::knob(b, sheet, s, id, short, (48.0 + col * 92.0, 86.0 + row * 140.0), 40.0);
    }
}

/// The two EQs, one at a time: the decay rate's (how much faster or
/// slower each band dies) and the one after the tail.
fn eq(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "EQ", rect);
    kit::local_segments(
        b,
        sheet,
        s,
        "eq_page",
        "EQ",
        &["Decay Rate", "After the Tail"],
        (60.0, 4.0, 260.0, 22.0),
    );
    let inner = (0.0, 34.0, rect.2, rect.3 - 34.0);
    let rate = kit::shown_when(b, s, "Decay Rate", inner, EQ_PAGE, &[0.0]);
    bands(
        b,
        sheet,
        rate,
        reverb::DECAY_BANDS,
        rect.2,
        Band {
            shape: reverb::id::DECAY_SHAPE,
            freq: reverb::id::DECAY_FREQ,
            gain: (reverb::id::DECAY_RATE, "Rate"),
            q: reverb::id::DECAY_Q,
            shapes: &["Bell", "LS", "HS"],
            on: reverb::id::DECAY_ON,
            more: More::Notch,
        },
    );
    // A space with no loop has no decay for the bands to change.
    let without: Vec<f64> = (0_u32..)
        .zip(reverb::profiles::PROFILES)
        .filter(|(_, p)| !p.decay_bands())
        .map(|(at, _)| f64::from(at))
        .collect();
    kit::veil(
        b,
        rate,
        (4.0, 0.0, rect.2 - 8.0, 284.0),
        PROFILE,
        &without,
        false,
        "This space takes no decay bands",
    );
    let post = kit::shown_when(b, s, "After the Tail", inner, EQ_PAGE, &[1.0]);
    bands(
        b,
        sheet,
        post,
        reverb::POST_EQ_BANDS,
        rect.2,
        Band {
            shape: reverb::id::POST_SHAPE,
            freq: reverb::id::POST_FREQ,
            gain: (reverb::id::POST_GAIN, "Gain"),
            q: reverb::id::POST_Q,
            shapes: &["Bell", "LS", "HS", "LC", "HC"],
            on: reverb::id::POST_ON,
            more: More::SlopeAndPlace,
        },
    );
}

/// One EQ's band parameters.
struct Band {
    shape: &'static str,
    freq: &'static str,
    gain: (&'static str, &'static str),
    q: &'static str,
    shapes: &'static [&'static str],
    on: &'static str,
    more: More,
}

/// What a band has under its knobs.
enum More {
    /// A decay band's notch.
    Notch,
    /// A post band's cut's slope, and what it is on.
    SlopeAndPlace,
}

/// `count` band columns across `w`.
fn bands(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, count: usize, w: f64, band: Band) {
    let each = (w - 20.0) / count as f64;
    for at in 0..count {
        let id = |base: &str| reverb::band_id(base, at);
        let column = kit::section(b, parent, "", (10.0 + at as f64 * each, 0.0, each - 6.0, 284.0));
        let cw = each - 6.0;
        kit::label(b, column, &format!("BAND {}", at + 1), (8.0, 8.0, 50.0), 8.5, DIM, TextAlign::Left);
        kit::toggle(b, sheet, column, &id(band.on), "ON", (cw - 37.0, 4.0, 32.0, 18.0));
        kit::segments(b, sheet, column, &id(band.shape), (5.0, 26.0, cw - 10.0, 22.0), band.shapes);
        kit::knob(b, sheet, column, &id(band.freq), "Freq", (cw / 2.0, 96.0), 40.0);
        kit::knob(b, sheet, column, &id(band.gain.0), band.gain.1, (cw * 0.27, 200.0), 28.0);
        kit::knob(b, sheet, column, &id(band.q), "Q", (cw * 0.73, 200.0), 28.0);
        match band.more {
            More::Notch => {
                kit::toggle(
                    b,
                    sheet,
                    column,
                    &id(reverb::id::DECAY_NOTCH),
                    "NOTCH",
                    (5.0, 254.0, cw - 10.0, 22.0),
                );
            }
            More::SlopeAndPlace => {
                let half = (cw - 14.0) / 2.0;
                kit::step_chip(b, sheet, column, &id(reverb::id::POST_SLOPE), (5.0, 254.0, half, 22.0));
                kit::step_chip(b, sheet, column, &id(reverb::id::POST_PLACE), (9.0 + half, 254.0, half, 22.0));
            }
        }
    }
}
