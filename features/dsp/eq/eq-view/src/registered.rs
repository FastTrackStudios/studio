//! The EQ's faces: a rack unit, a strip in the FX lane, a grid block and a
//! pedal, one design drawn by the kit (`face::hardware`) from the `eq`
//! contract's parameters, with its bands' response as its picture
//! ([`response`]: each band that's on, through the EQ's own filters,
//! `eq_dsp::Filter`, as the engine designs them).

mod fitting;
mod history;
mod panel;
mod tools;
use dioxus::prelude::*;
use eq_dsp::{PhaseMode, Placement, ProportionalQ, host, stage};
use face::hardware::{self, Design};
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;

/// The EQ's processor id.
pub const PROCESSOR: &str = "fts:eq";

/// How it looks: the low shelf, the high shelf and a bell (gain and
/// frequency; the bell's Q), and the output as knobs; the bell's on and the
/// model as switches; the response as its picture.
pub static DESIGN: Design = Design {
    label: "EQ",
    finish: "#cfc9ba",
    ink: "#1d1d1f",
    accent: "#2f6fd0",
    knobs: &["gain_1", "freq_1", "gain_3", "freq_3", "q_3", "gain_2", "freq_2", "output_gain"],
    switches: &["on_3", eq::id::MODEL],
    display: Some(picture),
};

/// The rate the response is worked out at.
const RATE: f64 = 48_000.0;

/// The bands' summed response, dB, at each of `hz`: every band that's on
/// (`on_n`), by its shape (`type_n`, [`eq::SHAPES`]), frequency, gain, Q and
/// slope, designed by `eq_dsp` as the engine designs it. A shape the face
/// doesn't draw counts as flat.
pub fn response(value: &dyn Fn(&str, f64) -> f64, hz: &[f64]) -> Vec<f64> {
    let bands = (0..eq::BANDS)
        .filter_map(|band| {
            let of = |id: &str, fallback: f64| value(&eq::band_id(id, band), fallback);
            let (on, shape, freq, _) = eq::band_default(band);
            if of(eq::id::BAND_ON, f64::from(u8::from(on))) < 0.5 || of(eq::id::BAND_BYPASS, 0.0) > 0.5 {
                return None;
            }
            Some(host::CanonicalBandConfig {
                used: true,
                enabled: true,
                freq_hz: of(eq::id::BAND_FREQ, freq).min(RATE * 0.49),
                gain_db: of(eq::id::BAND_GAIN, 0.0),
                q: stage::band_q(of(eq::id::BAND_Q, 1.0)),
                shape: of(eq::id::BAND_SHAPE, shape as f64).round() as u32,
                slope: of(eq::id::BAND_SLOPE, 2.0),
                placement: Placement::from_index(of(eq::id::BAND_PLACEMENT, 0.).round() as u32),
                stream: 0,
            })
        })
        .collect::<Vec<_>>();
    let mode = PhaseMode::from_params(
        value(eq::id::PHASE_MODE, 0.).round() as usize,
        value(eq::id::LINEAR_PHASE_RES, 1.).round() as usize,
    );
    let interaction = ProportionalQ::from_index(value(eq::id::PROPORTIONAL_Q, 0.).round() as usize);
    host::response_db(
        &bands,
        RATE,
        mode,
        interaction,
        stage::gain_scale(value(eq::id::GAIN_SCALE, 100.)),
        hz,
    )
}

/// The response's frequencies: 20 Hz to 20 kHz, evenly in octaves.
fn grid(points: usize) -> Vec<f64> {
    (0..points).map(|n| 20.0 * 1_000f64.powf(n as f64 / (points - 1) as f64)).collect()
}

/// The dB the picture spans either way.
const RANGE_DB: f64 = 18.0;

fn picture(face: &FaceProps, width: f64, height: f64) -> Element {
    let hz = grid(64);
    let value = |id: &str, fallback: f64| hardware::plain_of(face, id, fallback);
    let db = response(&value, &hz);
    let points: String = db
        .iter()
        .enumerate()
        .map(|(n, db)| {
            let x = 2.0 + n as f64 / (hz.len() - 1) as f64 * (width - 4.0);
            let y = height / 2.0 - (db / RANGE_DB).clamp(-1.0, 1.0) * (height / 2.0 - 3.0);
            format!("{x:.1},{y:.1} ")
        })
        .collect();
    rsx! {
        svg { width: "{width}", height: "{height}", view_box: "0 0 {width} {height}",
            line { x1: "2", y1: "{height / 2.0}", x2: "{width - 2.0}", y2: "{height / 2.0}", stroke: "#3a3d45", stroke_width: "1" }
            polyline { points: "{points}", fill: "none", stroke: "#7fb0ff", stroke_width: "2" }
        }
    }
}

fn eq_face(props: FaceProps) -> Element {
    hardware::draw(props, &DESIGN)
}

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: PROCESSOR,
    faces: &[
        (FormFactor::Rack { units: 2 }, eq_face),
        (FormFactor::Lane, eq_face),
        (FormFactor::LaneTall, eq_face),
        (FormFactor::Block, eq_face),
        (FormFactor::Pedal, eq_face),
        (FormFactor::Panel, panel::draw),
    ],
    named: &[],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_eq_is_flat_and_a_shelf_lifts_its_end() {
        let hz = [30.0, 1_000.0, 15_000.0];
        let defaults = |_: &str, fallback: f64| fallback;
        let flat = response(&defaults, &hz);
        assert!(flat.iter().all(|db| db.abs() < 0.01), "both shelves on and flat: {flat:?}");
        let lifted = |id: &str, fallback: f64| if id == "gain_1" { 6.0 } else { fallback };
        let low = response(&lifted, &hz);
        assert!(low[0] > 5.0 && low[2].abs() < 0.5, "the low shelf lifts the lows only: {low:?}");
        let bell = |id: &str, fallback: f64| match id {
            "on_3" => 1.0,
            "gain_3" => -9.0,
            "freq_3" => 1_000.0,
            _ => fallback,
        };
        assert!(response(&bell, &hz)[1] < -8.5, "a bell cut at its frequency");
    }
}
