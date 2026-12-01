//! The delay's faces: a stomp box, a rack unit, a strip in the FX lane and
//! a grid block, one design drawn by the kit (`face::hardware`) from the
//! `delay` contract's parameters, with its repeats drawn from its time and
//! feedback ([`repeats`]).

use dioxus::prelude::*;
use face::hardware::{self, Design};
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;
use delay::id;

/// The delay's processor id.
pub const PROCESSOR: &str = "fts:delay";

/// How it looks: time, feedback, mix, tone, wow and flutter as knobs; sync
/// and its profile as switches; its repeats as its picture.
pub static DESIGN: Design = Design {
    label: "Echo",
    finish: "#25627e",
    ink: "#eaf6ff",
    accent: "#7fe0ff",
    knobs: &[id::TIME_LEFT, id::FEEDBACK, id::MIX, id::TONE, id::WOW, id::FLUTTER],
    switches: &[id::TIME_SYNC, id::PROFILE],
    display: Some(picture),
};

/// The first repeats its settings make in `window_ms`: each one's time
/// (ms) and level (the first at `mix`, each next `feedback` times the
/// last), until one is under a thousandth. What's drawn of the delay is its
/// parameters' doing, not a measurement.
pub fn repeats(time_ms: f64, feedback: f64, mix: f64, window_ms: f64) -> Vec<(f64, f64)> {
    let (time_ms, feedback) = (time_ms.max(1.0), feedback.clamp(0.0, 1.1));
    let mut level = mix.clamp(0.0, 1.0);
    let mut out = Vec::new();
    let mut at = time_ms;
    while at <= window_ms && level >= 0.001 && out.len() < 64 {
        out.push((at, level));
        level *= feedback;
        at += time_ms;
    }
    out
}

/// The window the picture spans.
const WINDOW_MS: f64 = 2_000.0;

fn picture(face: &FaceProps, width: f64, height: f64) -> Element {
    let time = hardware::plain_of(face, id::TIME_LEFT, 375.0);
    let feedback = hardware::plain_of(face, id::FEEDBACK, 0.35);
    let mix = hardware::plain_of(face, id::MIX, 0.3).max(0.25);
    let bars = repeats(time, feedback, mix, WINDOW_MS);
    rsx! {
        svg { width: "{width}", height: "{height}", view_box: "0 0 {width} {height}",
            line { x1: "2", y1: "{height - 2.0}", x2: "{width - 2.0}", y2: "{height - 2.0}", stroke: "#2c3a42", stroke_width: "1" }
            for (n, (at, level)) in bars.into_iter().enumerate() {
                line {
                    key: "{n}",
                    x1: "{2.0 + at / WINDOW_MS * (width - 4.0)}",
                    y1: "{height - 2.0}",
                    x2: "{2.0 + at / WINDOW_MS * (width - 4.0)}",
                    y2: "{height - 2.0 - level * (height - 6.0)}",
                    stroke: "{DESIGN.accent}",
                    stroke_width: "3",
                    stroke_linecap: "round",
                }
            }
        }
    }
}

fn echo(props: FaceProps) -> Element {
    hardware::draw(props, &DESIGN)
}

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: PROCESSOR,
    faces: &[
        (FormFactor::Pedal, echo),
        (FormFactor::Rack { units: 2 }, echo),
        (FormFactor::Lane, echo),
        (FormFactor::LaneTall, echo),
        (FormFactor::Block, echo),
        (FormFactor::Panel, echo),
    ],
    named: &[],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_fall_by_the_feedback_and_stop_at_the_window() {
        let echoes = repeats(500.0, 0.5, 1.0, 2_000.0);
        assert_eq!(echoes, vec![(500.0, 1.0), (1_000.0, 0.5), (1_500.0, 0.25), (2_000.0, 0.125)]);
        assert_eq!(repeats(500.0, 0.0, 1.0, 2_000.0).len(), 1, "no feedback: one repeat");
        assert!(repeats(100.0, 1.0, 1.0, 2_000.0).len() <= 64, "never more than it draws");
    }
}
