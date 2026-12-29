//! The pitch shifter's Pro, after a modern pitch shifter: the engine across
//! the top with what each is for (its latency, whether it takes chords,
//! whether it shifts by octaves only), the shift as a ruler of the
//! intervals from two octaves down to two up with the coarse and fine
//! knobs under it, and the mix and output beside the levels.

use frame::document::proto::{CornerRadii, NodeId, Size, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Binding, Control, ControlKind, Orientation, SlotRole};
use frame::surface::widgets::Builder;

use crate::Pro;
use crate::kit::{self, ACCENT, AMBER, DIM, FAINT, GROUND, LINE, Sheet, TEXT, WELL};

const NS: &str = "pitch";
const W: f64 = 1200.0;
const H: f64 = 500.0;
const POWER: &str = "pitch/on";
const ENGINE: &str = "pitch/algo";

/// What each engine is for, in `pitch::ENGINES`' order (latencies at 48 kHz).
const ENGINE_LINES: [&str; 7] = [
    "Pitch-synchronous: the cleanest shift of one voice (a melody, a bass line) · about 43 ms late",
    "Waveform-similarity overlap-add: any source, without pitch detection · about 21 ms late",
    "Fixed-ratio grains: a natural tone with a little grain warble · about 21 ms late",
    "Phase-locked vocoder: chords and whole mixes, no grain warble · about 43 ms late",
    "Filter-bank octaves: polyphonic, no latency · octaves only",
    "An analog divider's sub: synthy, no latency · octaves down only, one note at a time",
    "A tracking oscillator's sub: warmer, no latency · octaves down only, one note at a time",
];

/// The pitch shifter's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn pitch() -> Pro {
    let mut sheet = Sheet::new(NS, pitch::parameters());
    let scene = plugin_faces::face::canvas("Pitch Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.pitch.pro");
    Pro {
        effect: "pitch",
        name: "Pitch",
        description: "Every part of the pitch shifter: its seven engines (four that shift by any interval, three octave-only subs with no latency), the coarse shift in semitones and the fine in cents, the mix and the output.",
        schema: effect_schemas::PITCH_VERSION,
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

    kit::label(b, page, "PITCH", (16.0, 15.0, 160.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));

    let engine = kit::section(b, page, "Engine", (12.0, 48.0, 1176.0, 92.0));
    kit::grid(b, sheet, engine, pitch::id::ENGINE, (10.0, 22.0, 1156.0, 36.0), 7);
    kit::line_per_option(b, engine, ENGINE, &ENGINE_LINES, (12.0, 68.0, 1150.0), 9.5, DIM);

    shift(b, sheet, page, (12.0, 148.0, 864.0, 340.0));

    let out = kit::section(b, page, "Output", (884.0, 148.0, 304.0, 340.0));
    kit::levels(b, out, NS, (22.0, 30.0, 270.0));
    kit::knob(b, sheet, out, pitch::id::MIX, "Mix", (210.0, 100.0), 64.0);
    kit::knob(b, sheet, out, pitch::id::OUTPUT, "Output", (210.0, 240.0), 64.0);
}

/// The interval ruler, the coarse and fine knobs, and what an octave-only
/// engine does with the shift.
fn shift(b: &mut Builder<'_>, sheet: &mut Sheet, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Shift", rect);
    kit::knob(b, sheet, s, pitch::id::SEMITONES, "Semitones", (150.0, 218.0), 84.0);
    ruler(b, sheet, s, (20.0, 30.0, rect.2 - 40.0, 112.0));
    kit::knob(b, sheet, s, pitch::id::CENTS, "Fine", (330.0, 218.0), 72.0);
    kit::label(
        b,
        s,
        "Coarse in semitones, ±2 octaves; fine in cents, ±100. Drag the ruler or turn the knob.",
        (440.0, 196.0, 400.0),
        9.5,
        DIM,
        TextAlign::Left,
    );
    let octaves = [
        (4.0, "OCTAVES ONLY: the shift goes to the nearest octave (±12, ±24)"),
        (5.0, "OCTAVES DOWN ONLY: the shift goes to −12 or −24, one note at a time"),
        (6.0, "OCTAVES DOWN ONLY: the shift goes to −12 or −24, one note at a time"),
    ];
    for (engine, text) in octaves {
        let shown = kit::shown_when(b, s, text, (440.0, 228.0, 400.0, 40.0), ENGINE, &[engine]);
        kit::label(b, shown, text, (0.0, 0.0, 400.0), 10.0, AMBER, TextAlign::Left);
    }
}

/// The semitones as a ruler from −24 to +24, a tick a semitone, the
/// octaves and fifths named, and a line at the shift: a sideways fader on
/// the knob's parameter.
fn ruler(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, (x, y, w, h): (f64, f64, f64, f64)) {
    const PAD: f64 = 24.0;
    const MARK: f64 = 4.0;
    let mut root = draw::frame("Interval ruler", x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let span = w - 2.0 * PAD;
    let at = |semitones: i32| PAD + f64::from(semitones + 24) / 48.0 * span;
    let base = 64.0;
    for semitones in -24_i32..=24 {
        let (tall, tint) = match semitones.rem_euclid(12) {
            0 => (34.0, TEXT),
            5 | 7 => (20.0, DIM),
            _ => (11.0, FAINT),
        };
        let x = at(semitones);
        b.add(root, draw::rect("tick", x - 0.5, base - tall, 1.0, tall, draw::solid(tint)));
    }
    let names = [
        (-24, "−2 oct"),
        (-19, "−5th"),
        (-12, "−1 oct"),
        (-7, "−5th"),
        (-5, "−4th"),
        (0, "0"),
        (5, "+4th"),
        (7, "+5th"),
        (12, "+1 oct"),
        (19, "+5th"),
        (24, "+2 oct"),
    ];
    for (semitones, name) in names {
        let major = semitones % 12 == 0;
        let (size, tint) = if major { (10.0, TEXT) } else { (8.5, DIM) };
        kit::label(
            b,
            root,
            name,
            (at(semitones) - 30.0, base + 8.0, 60.0),
            size,
            tint,
            TextAlign::Center,
        );
    }
    kit::label(b, root, "SEMITONES", (PAD, h - 20.0, 120.0), 8.0, FAINT, TextAlign::Left);
    let value = b.add(
        root,
        draw::text("value", "", w - PAD - 160.0, h - 22.0, 160.0, 10.0, ACCENT, TextAlign::Right),
    );
    // The marker travels its lane's width less its own: its centre is on
    // the ruler's −24 at the left and +24 at the right.
    let lane = b.add(root, draw::frame("lane", PAD - MARK / 2.0, 6.0, span + MARK, base - 2.0));
    let mut mark = draw::rect("mark", 0.0, 0.0, MARK, base - 2.0, draw::solid(ACCENT));
    mark.corner_radii = CornerRadii::uniform(2.0);
    let mark = b.add(lane, mark);
    let control = Control::new(ControlKind::Fader {
        orientation: Orientation::Horizontal,
    })
    .bound(Binding::param(sheet.address(pitch::id::SEMITONES)))
    .slot(SlotRole::Thumb, mark.0)
    .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
}
