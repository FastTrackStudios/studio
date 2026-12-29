//! The delay's Pro, after Timeless 3: the machine (the "Space", the
//! algorithm) across the top with what it is for, the echo picture
//! (frame's `viz.delay_taps`) beside the levels and the mix, and below
//! them the two times (free, or as note values when synced), the
//! feedback loop and the machine's character, then where the repeats sit
//! between the sides, how they're held and coloured, and (a page each) the
//! filters in the loop and the placed taps.
//!
//! The picture's taps follow Time L (its note's length at the host's tempo
//! when synced) and its beat grid the host's tempo; feedback and mix reach
//! it through views (the Pro shows them in %, the picture reads 0…1).

use frame::document::proto::{NodeId, Size, TextAlign};
use frame::surface::kit::{Place, draw};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, DIM, FAINT, GROUND, Input, Sheet};

const NS: &str = "delay";
const W: f64 = 1200.0;
const H: f64 = 1056.0;
const POWER: &str = "delay/on";
const PROFILE: &str = "delay/profile";
const PAGE: &str = "delay/loop_page";

/// The delay's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn delay() -> Pro {
    let mut sheet = Sheet::new(NS, delay::parameters());
    let scene = plugin_faces::face::canvas("Delay Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.delay.pro");
    Pro {
        effect: "delay",
        name: "Delay",
        description: "Every part of the delay: its fourteen machines, both times free or synced to a note, the link, the feedback loop's tone, duck and six filters, ping-pong, cross feedback, freeze, diffusion and pitch, sixteen placed taps, and the machine's drive, wow, flutter and character.",
        schema: effect_schemas::DELAY_VERSION,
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

    kit::label(b, page, "DELAY", (16.0, 15.0, 120.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));

    let machine = kit::section(b, page, "Machine", (12.0, 48.0, 1176.0, 104.0));
    kit::grid(b, sheet, machine, delay::id::PROFILE, (10.0, 22.0, 1156.0, 56.0), 7);
    let voices: Vec<&str> = delay::profiles::PROFILES.iter().map(|p| p.voice).collect();
    kit::line_per_option(b, machine, PROFILE, &voices, (12.0, 84.0, 1150.0), 9.0, DIM);

    // Time L is the picture's time, so its address is the picture's.
    let time_l = contract(sheet, delay::id::TIME_LEFT);
    sheet.map("time", delay::id::TIME_LEFT, time_l, "");
    picture(b, sheet, page, (12.0, 160.0, 860.0, 220.0));

    let levels = kit::section(b, page, "Output", (884.0, 160.0, 304.0, 220.0));
    kit::levels(b, levels, NS, (18.0, 28.0, 160.0));
    kit::knob(b, sheet, levels, delay::id::MIX, "Mix", (210.0, 92.0), 64.0);
    kit::toggle(
        b,
        sheet,
        levels,
        delay::id::UNITY_CENTER,
        "UNITY AT CENTER",
        (144.0, 176.0, 132.0, 26.0),
    );

    time(b, sheet, page, (12.0, 388.0, 470.0, 240.0));
    feedback(b, sheet, page, (490.0, 388.0, 300.0, 240.0));
    character(b, sheet, page, (798.0, 388.0, 390.0, 240.0));
    sides(b, sheet, page, (12.0, 636.0, 580.0, 128.0));
    colour(b, sheet, page, (600.0, 636.0, 588.0, 128.0));
    pages(b, sheet, page, (12.0, 772.0, 1176.0, 274.0));
}

/// Where the repeats sit: ping-pong, what crosses, which side is turned
/// over, and the wet's pan and width.
fn sides(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Sides", rect);
    kit::segments(
        b,
        sheet,
        s,
        delay::id::STEREO,
        (14.0, 30.0, 250.0, 26.0),
        &["Stereo", "Ping-Pong L", "Ping-Pong R"],
    );
    kit::toggle(b, sheet, s, delay::id::INVERT_LEFT, "INVERT L", (14.0, 70.0, 120.0, 28.0));
    kit::toggle(b, sheet, s, delay::id::INVERT_RIGHT, "INVERT R", (144.0, 70.0, 120.0, 28.0));
    let knobs = [
        (delay::id::BOOST, "Boost"),
        (delay::id::CROSS, "Cross"),
        (delay::id::PAN, "Pan"),
        (delay::id::WIDTH, "Width"),
    ];
    for (at, (id, short)) in knobs.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (310.0 + at as f64 * 74.0, 64.0), 40.0);
    }
}

/// Holding the loop, how a time changes, and the smear and the shift.
fn colour(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Repeats", rect);
    kit::toggle(b, sheet, s, delay::id::FREEZE, "FREEZE", (14.0, 30.0, 96.0, 28.0));
    kit::toggle(b, sheet, s, delay::id::DUCK_LOOP, "DUCK LOOP", (118.0, 30.0, 96.0, 28.0));
    kit::cycle(b, sheet, s, delay::id::TIME_CHANGE, "TIME", (14.0, 70.0, 200.0, 28.0));
    kit::knob(b, sheet, s, delay::id::DIFFUSION, "Diffusion", (262.0, 64.0), 40.0);
    kit::knob(b, sheet, s, delay::id::DIFFUSION_SIZE, "Size", (334.0, 64.0), 40.0);
    kit::knob(b, sheet, s, delay::id::PITCH, "Pitch", (406.0, 64.0), 40.0);
    kit::cycle(b, sheet, s, delay::id::DIFFUSION_PLACE, "SMEAR", (450.0, 30.0, 126.0, 28.0));
    kit::cycle(b, sheet, s, delay::id::PITCH_PLACE, "SHIFT", (450.0, 70.0, 126.0, 28.0));
}

/// The loop's filters and the placed taps, a page each.
fn pages(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Loop", rect);
    kit::local_segments(b, sheet, s, "loop_page", "Loop", &["Filters", "Taps"], (60.0, 4.0, 220.0, 22.0));
    let inner = (0.0, 30.0, rect.2, rect.3 - 30.0);

    let filters = kit::shown_when(b, s, "Filters", inner, PAGE, &[0.0]);
    kit::cycle(b, sheet, filters, delay::id::FILTER_ROUTING, "JOINED", (852.0, 0.0, 170.0, 22.0));
    kit::toggle(
        b,
        sheet,
        filters,
        delay::id::FILTER_AUTO_MUTE,
        "AUTO MUTE",
        (1030.0, 0.0, 136.0, 22.0),
    );
    let each = (rect.2 - 20.0) / delay::filters::BANDS as f64;
    for band in 1..=delay::filters::BANDS {
        let id = |id: &str| delay::numbered(id, band);
        let w = each - 6.0;
        let column = kit::section(b, filters, "", (((band - 1) as f64).mul_add(each, 10.0), 28.0, w, 208.0));
        kit::toggle(
            b,
            sheet,
            column,
            &id(delay::id::FILTER_ON),
            &format!("FILTER {band}"),
            (6.0, 6.0, 82.0, 22.0),
        );
        kit::step_chip(b, sheet, column, &id(delay::id::FILTER_SHAPE), (94.0, 6.0, w - 100.0, 22.0));
        kit::knob(b, sheet, column, &id(delay::id::FILTER_FREQUENCY), "Freq", (w * 0.27, 74.0), 40.0);
        kit::knob(b, sheet, column, &id(delay::id::FILTER_GAIN), "Gain", (w * 0.73, 74.0), 40.0);
        kit::knob(b, sheet, column, &id(delay::id::FILTER_Q), "Q", (w * 0.2, 164.0), 28.0);
        kit::knob(b, sheet, column, &id(delay::id::FILTER_PAN), "Pan", (w * 0.5, 164.0), 28.0);
        kit::step_chip(
            b,
            sheet,
            column,
            &id(delay::id::FILTER_SLOPE),
            (w * 0.67, 152.0, w * 0.33 - 6.0, 22.0),
        );
    }

    let taps = kit::shown_when(b, s, "Taps", inner, PAGE, &[1.0]);
    kit::toggle(b, sheet, taps, delay::id::TAPS, "TAPS", (12.0, 8.0, 84.0, 26.0));
    kit::label(b, taps, "MAIN", (12.0, 50.0, 84.0), 8.5, DIM, TextAlign::Center);
    kit::knob(b, sheet, taps, delay::id::MAIN_LEVEL, "Level", (54.0, 96.0), 40.0);
    kit::knob(b, sheet, taps, delay::id::MAIN_PAN, "Pan", (54.0, 186.0), 40.0);
    let each = (rect.2 - 116.0) / delay::PLACED_TAPS as f64;
    for tap in 1..=delay::PLACED_TAPS {
        let id = |id: &str| delay::numbered(id, tap);
        let x = ((tap - 1) as f64).mul_add(each, 108.0);
        kit::toggle(b, sheet, taps, &id(delay::id::TAP_ON), &tap.to_string(), (x, 8.0, each - 6.0, 26.0));
        for (at, (which, name, centre)) in [
            (delay::id::TAP_TIME, "time", false),
            (delay::id::TAP_LEVEL, "level", false),
            (delay::id::TAP_PAN, "pan", true),
        ]
        .into_iter()
        .enumerate()
        {
            kit::lane(
                b,
                sheet,
                taps,
                &id(which),
                ((each - 26.0) / 2.0 + x, 52.0 + at as f64 * 64.0, 20.0, 42.0),
                centre,
            );
            if tap == 1 {
                kit::label(
                    b,
                    taps,
                    name,
                    (x - 6.0, 42.0 + at as f64 * 64.0, each + 6.0),
                    7.5,
                    FAINT,
                    TextAlign::Center,
                );
            }
        }
    }
}

/// The contract's parameter `id`, as it is.
fn contract(sheet: &Sheet, id: &str) -> parameters::Parameter {
    sheet
        .parameters
        .iter()
        .find(|p| matches!(&p.id, parameters::ParameterId::Name(name) if name == id))
        .unwrap_or_else(|| panic!("no parameter {id}"))
        .clone()
}

/// Frame's echo picture, its taps at Time L.
fn picture(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    // What the picture reads in its own units, from the parameters the
    // knobs show in theirs.
    let feedback = sheet.view("feedback_picture", delay::id::FEEDBACK, "@same", (0.0, 1.1));
    let mix = sheet.view("mix_picture", delay::id::MIX, "@same", (0.0, 1.0));
    let time = sheet.synced_view(
        "time_picture",
        delay::id::TIME_LEFT,
        (0.0, 10_000.0),
        (delay::id::TIME_SYNC, 1.0, delay::id::NOTE_LEFT),
    );
    let bpm = sheet.tempo_view();
    let categories: Vec<(&str, &[&str])> = delay::profiles::CATEGORIES.iter().map(|c| (c.id, c.profiles)).collect();
    let families = ["digital", "tape", "analog", "pitch", "rhythmic", "special"];
    let law = crate::family_law(delay::profiles::PROFILES.iter().map(|p| p.id), &categories, &families);
    let of = crate::marks::family_of(delay::profiles::PROFILES.iter().map(|p| p.id), &categories, &families);
    let family = sheet.view("family_picture", delay::id::PROFILE, &law, (0.0, 5.0));
    let place = Place::new("Echoes").size(w).options(&[&format!("ns={NS}"), &format!("h={h}")]);
    let id = frame::surface::kit::place(b, page, "viz.delay_taps", &place).unwrap_or_else(|e| panic!("{e}"));
    kit::move_to(b, id, x, y);
    kit::rebind(b, id, |name| match name {
        "delay_ms" => Some(Input::At(time.clone())),
        "on" => Some(Input::At(POWER.into())),
        "feedback" => Some(Input::At(feedback.clone())),
        "mix" => Some(Input::At(mix.clone())),
        // Free: the taps at the time the view gives (a synced note's
        // length already).
        "tap_div_l" | "tap_div_r" => Some(Input::Fixed(7.0)),
        "bpm" => Some(Input::At(bpm.clone())),
        // The machine's family, which the shader colours by.
        "family" => Some(Input::At(family.clone())),
        _ => None,
    });
    // The machine's family where the shader can't draw it.
    use crate::marks::{Family, Mark};
    let marks = [
        Family {
            name: "digital",
            mark: Mark::Ticks,
            color: "#4cc9f0",
        },
        Family {
            name: "tape",
            mark: Mark::Wow,
            color: "#f4a261",
        },
        Family {
            name: "analog",
            mark: Mark::Hiss,
            color: "#e76f51",
        },
        Family {
            name: "pitch",
            mark: Mark::Ladder,
            color: "#b388ff",
        },
        Family {
            name: "rhythmic",
            mark: Mark::Beats,
            color: "#80ed99",
        },
        Family {
            name: "special",
            mark: Mark::Sparks,
            color: "#ffd166",
        },
    ];
    crate::marks::family_marks(b, id, (w, h), PROFILE, &marks, &of);
}

/// The two times, free or synced, and the link between them.
fn time(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Time", rect);
    kit::knob_again(b, sheet, s, "time", "Time L", (80.0, 84.0), 72.0);
    kit::knob(b, sheet, s, delay::id::TIME_RIGHT, "Time R", (230.0, 84.0), 72.0);
    kit::note(sheet, delay::id::NOTE_LEFT);
    kit::note(sheet, delay::id::NOTE_RIGHT);
    kit::strip_again(b, sheet, s, delay::id::NOTE_LEFT, "NOTE L", (16.0, 170.0, 128.0, 30.0));
    kit::strip_again(b, sheet, s, delay::id::NOTE_RIGHT, "NOTE R", (166.0, 170.0, 128.0, 30.0));
    kit::label(
        b,
        s,
        "When synced, each side is its note",
        (16.0, 210.0, 280.0),
        8.0,
        FAINT,
        TextAlign::Left,
    );
    kit::toggle(b, sheet, s, delay::id::TIME_SYNC, "SYNC", (330.0, 56.0, 120.0, 30.0));
    kit::toggle(b, sheet, s, delay::id::LINK, "LINK L · R", (330.0, 100.0, 120.0, 30.0));
}

/// The loop: how much comes back, its tone, and the duck under the dry.
fn feedback(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Feedback", rect);
    // 0…1.1 in the contract, shown as 0…110 %.
    let shown = parameters::Parameter::new(
        delay::id::FEEDBACK,
        "Feedback",
        parameters::Unit::Other("%".into()),
        0.0,
        110.0,
        35.0,
    );
    sheet.map(delay::id::FEEDBACK, delay::id::FEEDBACK, shown, "@linear{slope 0.01, at 0}");
    kit::knob_again(b, sheet, s, delay::id::FEEDBACK, "Feedback", (80.0, 96.0), 72.0);
    kit::knob(b, sheet, s, delay::id::TONE, "Tone", (220.0, 62.0), 48.0);
    kit::knob(b, sheet, s, delay::id::DUCK, "Duck", (220.0, 170.0), 48.0);
}

/// What the machine does to the repeat.
fn character(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Character", rect);
    kit::label(
        b,
        s,
        "Each machine reads the ones it has",
        (150.0, 6.0, 230.0),
        8.0,
        FAINT,
        TextAlign::Right,
    );
    let top: [(&str, &str); 3] = [
        (delay::id::DRIVE, "Drive"),
        (delay::id::WOW, "Wow"),
        (delay::id::FLUTTER, "Flutter"),
    ];
    for (at, (id, short)) in top.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (70.0 + at as f64 * 125.0, 70.0), 48.0);
    }
    let bottom: [(&str, &str); 2] = [(delay::id::CHARACTER_A, "Character A"), (delay::id::CHARACTER_B, "Character B")];
    for (at, (id, short)) in bottom.iter().enumerate() {
        kit::knob(b, sheet, s, id, short, (132.0 + at as f64 * 125.0, 172.0), 48.0);
    }
}
