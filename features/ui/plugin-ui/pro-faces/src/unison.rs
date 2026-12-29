//! The unison's Pro, after a modern doubler: the engine the voices shift
//! with across the top, a map of the voices (where each sits in the
//! stereo field and in pitch, and how late it is) for the number chosen,
//! the voices' knobs, and the dry, the voices' mix and the output beside
//! the levels.
//!
//! The map follows the engine's layout (`pitch-dsp`'s `unison`): voice
//! `k` of `n` sits at `p = 2k/(n−1) − 1`, detuned `p × Detune` cents,
//! panned `p × Spread`, delayed `Delay × (1 + k/2)`. It is drawn at full
//! spread; Spread draws the voices towards the centre.

use frame::document::proto::{CornerRadii, NodeId, Size, TextAlign};
use frame::surface::kit::draw;
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use crate::Pro;
use crate::kit::{self, ACCENT, DIM, FAINT, GROUND, LINE, Sheet, TEXT, WELL};

const NS: &str = "unison";
const W: f64 = 1200.0;
const H: f64 = 540.0;
const POWER: &str = "unison/on";
const ENGINE: &str = "unison/algo";
const VOICES: &str = "unison/voices";

/// What each engine is for, in `unison::ENGINES`' order.
const ENGINE_LINES: [&str; 3] = [
    "Pitch-synchronous voices: the cleanest double of one voice (a vocal, a lead line)",
    "Waveform-similarity voices: any source, chords too, without pitch detection",
    "Grain voices: the loosest, most chorus-like spread",
];

/// The unison's Pro.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn unison() -> Pro {
    let mut sheet = Sheet::new(NS, unison::parameters());
    let scene = plugin_faces::face::canvas("Unison Pro", |b, root| build(b, root, &mut sheet));
    let scene = plugin_faces::face::stable_ids(scene, "fts.unison.pro");
    Pro {
        effect: "unison",
        name: "Unison",
        description: "Every part of the unison: two to eight voices detuned across ±Detune cents, spread across the stereo field and each a little later than the last, the engine they shift with, the dry, the voices' mix and the output.",
        schema: effect_schemas::UNISON_VERSION,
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

    kit::label(b, page, "UNISON", (16.0, 15.0, 160.0), 12.0, ACCENT, TextAlign::Left);
    kit::label(b, page, "POWER", (1060.0, 17.0, 62.0), 8.5, FAINT, TextAlign::Right);
    kit::power(b, page, POWER, (1130.0, 10.0, 58.0, 28.0));

    let engine = kit::section(b, page, "Engine", (12.0, 48.0, 1176.0, 70.0));
    kit::segments(b, sheet, engine, unison::id::ENGINE, (10.0, 24.0, 420.0, 34.0), &[]);
    kit::line_per_option(b, engine, ENGINE, &ENGINE_LINES, (450.0, 34.0, 716.0), 10.0, DIM);

    map(b, page, (12.0, 126.0, 560.0, 402.0));

    let voices = kit::section(b, page, "Voices", (580.0, 126.0, 300.0, 402.0));
    kit::knob(b, sheet, voices, unison::id::VOICES, "Voices", (80.0, 110.0), 64.0);
    // The detune in cents, which the contract counts as a plain number.
    let cents = Parameter::new(
        ParameterId::name(unison::id::DETUNE),
        "Detune",
        Unit::Other("ct".into()),
        0.0,
        50.0,
        12.0,
    );
    sheet.map(unison::id::DETUNE, unison::id::DETUNE, cents, "");
    kit::knob_again(b, sheet, voices, unison::id::DETUNE, "Detune", (220.0, 110.0), 64.0);
    kit::knob(b, sheet, voices, unison::id::SPREAD, "Spread", (80.0, 270.0), 64.0);
    kit::knob(b, sheet, voices, unison::id::DELAY, "Delay", (220.0, 270.0), 64.0);
    kit::label(
        b,
        voices,
        "Delay is the first voice's; each next is half a Delay later",
        (16.0, 360.0, 268.0),
        8.5,
        FAINT,
        TextAlign::Center,
    );

    let out = kit::section(b, page, "Output", (888.0, 126.0, 300.0, 402.0));
    kit::levels(b, out, NS, (22.0, 30.0, 330.0));
    kit::knob(b, sheet, out, unison::id::DRY, "Dry", (206.0, 84.0), 56.0);
    kit::knob(b, sheet, out, unison::id::WET, "Mix", (206.0, 204.0), 56.0);
    kit::knob(b, sheet, out, unison::id::OUTPUT, "Output", (206.0, 324.0), 56.0);
}

/// The voices' map: the stereo field across, the detune up, one picture
/// per number of voices, shown while that many are chosen.
fn map(b: &mut Builder<'_>, page: NodeId, rect: (f64, f64, f64, f64)) {
    let s = kit::section(b, page, "Voice Map", rect);
    let (w, h) = (rect.2 - 20.0, rect.3 - 64.0);
    let mut well = draw::frame("field", 10.0, 26.0, w, h);
    well.fills = vec![draw::solid(WELL)];
    well.corner_radii = CornerRadii::uniform(4.0);
    let well = b.add(s, draw::stroked(well, LINE, 1.0));
    const INSET: f64 = 40.0;
    let (fw, fh) = (w - 2.0 * INSET, h - 2.0 * INSET);
    // The centre lines: no pan, no detune.
    b.add(well, draw::rect("centre", w / 2.0 - 0.5, 10.0, 1.0, h - 20.0, draw::solid(LINE)));
    b.add(well, draw::rect("in tune", 10.0, h / 2.0 - 0.5, w - 20.0, 1.0, draw::solid(LINE)));
    kit::label(b, well, "L", (10.0, h / 2.0 + 6.0, 20.0), 9.0, DIM, TextAlign::Left);
    kit::label(b, well, "R", (w - 30.0, h / 2.0 + 6.0, 20.0), 9.0, DIM, TextAlign::Right);
    kit::label(b, well, "+ DETUNE", (w / 2.0 + 8.0, 10.0, 100.0), 8.5, DIM, TextAlign::Left);
    kit::label(b, well, "− DETUNE", (w / 2.0 + 8.0, h - 22.0, 100.0), 8.5, DIM, TextAlign::Left);
    for n in unison::MIN_VOICES..=unison::MAX_VOICES {
        let shown = kit::shown_when(b, well, &format!("{n} voices"), (INSET, INSET, fw, fh), VOICES, &[f64::from(n)]);
        for k in 0..n {
            let p = 2.0 * f64::from(k) / f64::from(n - 1) - 1.0;
            let (cx, cy) = ((p + 1.0) / 2.0 * fw, (1.0 - p) / 2.0 * fh);
            let dot = draw::stroked(draw::circle("voice", cx, cy, 9.0, draw::solid(&format!("{ACCENT}55"))), ACCENT, 2.0);
            b.add(shown, dot);
            let late = 1.0 + f64::from(k) * 0.5;
            let below = if p > 0.5 { -26.0 } else { 14.0 };
            kit::label(
                b,
                shown,
                &format!("{late}×"),
                (cx - 30.0, cy + below, 60.0),
                9.0,
                TEXT,
                TextAlign::Center,
            );
        }
    }
    kit::label(
        b,
        s,
        "Each voice at full spread; its figure is how late it is, in Delays. Spread draws them to the centre.",
        (12.0, rect.3 - 30.0, rect.2 - 24.0),
        8.5,
        FAINT,
        TextAlign::Left,
    );
}
