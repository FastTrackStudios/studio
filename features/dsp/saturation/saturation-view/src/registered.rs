//! The drive's faces: a stomp box, a rack unit, a strip in the FX lane and
//! a grid block, each the same design drawn by the kit (`face::hardware`)
//! from the `saturation` contract's parameters.

use dioxus::prelude::*;
use face::hardware::{self, Design};
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;
use saturation::id;
mod panel;
pub use panel::saved_program;

/// The drive's processor id.
pub const PROCESSOR: &str = "fts:saturation";

/// How it looks: its drive, tone (the tilt), level, blend, bias and sag as
/// knobs, its profile as a switch.
pub static DESIGN: Design = Design {
    label: "Drive",
    finish: "#b8432a",
    ink: "#fff3e6",
    accent: "#ffd27a",
    knobs: &[id::DRIVE, id::TILT, id::OUTPUT, id::MIX, id::BIAS, id::SAG],
    switches: &[id::PROFILE],
    display: None,
};

fn drive(props: FaceProps) -> Element {
    hardware::draw(props, &DESIGN)
}

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: PROCESSOR,
    faces: &[
        (FormFactor::Pedal, drive),
        (FormFactor::Rack { units: 2 }, drive),
        (FormFactor::Lane, drive),
        (FormFactor::LaneTall, drive),
        (FormFactor::Block, drive),
        (FormFactor::Panel, panel::draw),
    ],
    named: &[],
};
