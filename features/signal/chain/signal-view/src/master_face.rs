//! The final stereo stage. Reuse the strip editor's gestures and typed entry.
use crate::gate_face::Control;
use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces, hardware};
use face_form::FormFactor;

pub(crate) static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:master-limiter",
    faces: &[
        (FormFactor::Rack { units: 2 }, draw),
        (FormFactor::Lane, draw),
        (FormFactor::LaneTall, draw),
        (FormFactor::Panel, draw),
    ],
    named: &[],
};

fn draw(face: FaceProps) -> Element {
    rsx! { MasterFace {face} }
}

#[component]
fn MasterFace(face: FaceProps) -> Element {
    let grab = use_signal(|| None::<hardware::Grab>);
    let status = if face.bypassed {
        "BYPASS"
    } else if hardware::plain_of(&face, "match", 0.0) >= 0.5 {
        "MATCHED"
    } else {
        "4×"
    };
    rsx! {
        div {style:"display:flex;flex-direction:column;gap:14px;padding:16px;width:100%;box-sizing:border-box;background:#1a1d23;color:#eceef3;font-family:sans-serif;",
            div {style:"display:flex;justify-content:space-between;font-size:13px;font-weight:600;",
                "True peak limiter"
                span {style:"color:#78adff;", "{status}"}
            }
            hardware::KnobSurface { grab, on_change: face.on_change, style:"display:flex;gap:6px;flex-wrap:wrap;",
                for name in ["width","mono_bass","in_gain","ceiling","release","match"] {
                    if let Some((parameter, value)) = hardware::value_of(&face, name) {
                        Control { key:"{name}", name, parameter, value, grab, change:face.on_change }
                    }
                }
            }
        }
    }
}
