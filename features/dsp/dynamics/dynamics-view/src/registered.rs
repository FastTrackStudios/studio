//! The compressor's faces: a rack unit, a strip in the FX lane, a grid
//! block and a pedal, one design drawn by the kit (`face::hardware`) from
//! the `comp` contract's parameters, with the curve its threshold, ratio
//! and knee set ([`curve`]) as its picture.

use comp::id;
use dioxus::prelude::*;
use face::hardware::{self, Design};
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;

/// The compressor's processor id.
pub const PROCESSOR: &str = "fts:comp";

/// How it looks: threshold, ratio, attack, release, knee, makeup and mix as
/// knobs; its style as a switch; its curve as its picture.
pub static DESIGN: Design = Design {
    label: "Comp",
    finish: "#2a2b30",
    ink: "#ece9e2",
    accent: "#f7b955",
    knobs: &[id::THRESHOLD, id::RATIO, id::ATTACK, id::RELEASE, id::KNEE, id::MAKEUP, id::MIX],
    switches: &[id::STYLE],
    display: Some(picture),
};

/// The level out (dB) for a steady level in (dB), by the textbook soft-knee
/// rule its threshold, ratio and knee (dB wide) describe, plus `makeup`:
/// the curve its settings set, not a measurement of the engine.
pub fn curve(input_db: f64, threshold_db: f64, ratio: f64, knee_db: f64, makeup_db: f64) -> f64 {
    let ratio = ratio.max(1.0);
    let over = input_db - threshold_db;
    let out = if knee_db > 0.0 && over.abs() <= knee_db / 2.0 {
        input_db + (1.0 / ratio - 1.0) * (over + knee_db / 2.0).powi(2) / (2.0 * knee_db)
    } else if over > 0.0 {
        threshold_db + over / ratio
    } else {
        input_db
    };
    out + makeup_db
}

/// The range the picture spans, dB.
const FLOOR_DB: f64 = -60.0;

fn picture(face: &FaceProps, width: f64, height: f64) -> Element {
    let controls = crate::pro_c_panel::controls_from_face(face);
    let curve = controls.effective_curve();
    let makeup = crate::pro_c_panel::effective_makeup_db(&controls, &curve);
    let threshold = controls.threshold_db;
    let to_x = |db: f64| 2.0 + (db - FLOOR_DB) / -FLOOR_DB * (width - 4.0);
    let to_y = |db: f64| height - 2.0 - ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * (height - 4.0);
    let points: String = (0..=48)
        .map(|n| {
            let input = FLOOR_DB + f64::from(n) / 48.0 * -FLOOR_DB;
            let output = curve.static_output_db(input) + makeup;
            format!("{:.1},{:.1} ", to_x(input), to_y(output))
        })
        .collect();
    rsx! {
        svg { width: "{width}", height: "{height}", view_box: "0 0 {width} {height}",
            line { x1: "{to_x(FLOOR_DB)}", y1: "{to_y(FLOOR_DB)}", x2: "{to_x(0.0)}", y2: "{to_y(0.0)}", stroke: "#3a3d45", stroke_width: "1" }
            line { x1: "{to_x(threshold)}", y1: "2", x2: "{to_x(threshold)}", y2: "{height - 2.0}", stroke: "#4a4d55", stroke_width: "1" }
            polyline { points: "{points}", fill: "none", stroke: "{DESIGN.accent}", stroke_width: "2" }
        }
    }
}

fn comp(props: FaceProps) -> Element {
    // The compact face edits the same note divisions as the full panel.
    static ATTACK_SYNC: Design = Design {
        knobs: &[
            id::THRESHOLD,
            id::RATIO,
            id::ATTACK_NOTE,
            id::RELEASE,
            id::KNEE,
            id::MAKEUP,
            id::MIX,
        ],
        ..DESIGN
    };
    static RELEASE_SYNC: Design = Design {
        knobs: &[
            id::THRESHOLD,
            id::RATIO,
            id::ATTACK,
            id::RELEASE_NOTE,
            id::KNEE,
            id::MAKEUP,
            id::MIX,
        ],
        ..DESIGN
    };
    static BOTH_SYNC: Design = Design {
        knobs: &[
            id::THRESHOLD,
            id::RATIO,
            id::ATTACK_NOTE,
            id::RELEASE_NOTE,
            id::KNEE,
            id::MAKEUP,
            id::MIX,
        ],
        ..DESIGN
    };
    let synced = |key| hardware::plain_of(&props, key, 0.0) >= 0.5;
    let design = match (synced(id::ATTACK_SYNC), synced(id::RELEASE_SYNC)) {
        (false, false) => &DESIGN,
        (true, false) => &ATTACK_SYNC,
        (false, true) => &RELEASE_SYNC,
        (true, true) => &BOTH_SYNC,
    };
    hardware::draw(props, design)
}

fn panel(props: FaceProps) -> Element {
    crate::pro_c_panel::draw_panel(props)
}

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: PROCESSOR,
    faces: &[
        (FormFactor::Rack { units: 2 }, comp),
        (FormFactor::Lane, comp),
        (FormFactor::LaneTall, comp),
        (FormFactor::Block, comp),
        (FormFactor::Pedal, comp),
        (FormFactor::Panel, panel),
    ],
    named: &[],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_the_threshold_it_passes_over_it_it_divides_by_the_ratio() {
        assert_eq!(curve(-40.0, -20.0, 4.0, 0.0, 0.0), -40.0);
        assert_eq!(curve(0.0, -20.0, 4.0, 0.0, 0.0), -15.0);
        assert_eq!(curve(0.0, -20.0, 4.0, 0.0, 5.0), -10.0, "makeup lifts it all");
        // The knee meets both lines at its edges.
        assert!((curve(-23.0, -20.0, 4.0, 6.0, 0.0) - -23.0).abs() < 1e-9);
        assert!((curve(-17.0, -20.0, 4.0, 6.0, 0.0) - curve(-17.0, -20.0, 4.0, 0.0, 0.0)).abs() < 1e-9);
    }
}
