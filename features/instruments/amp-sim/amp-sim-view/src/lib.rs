//! The amp's and the cabinet's faces, beside their processors: the amp
//! simulator (`fts:amp-sim`) and the NAM player (`fts:nam`) as an amp head,
//! the cabinet (`fts:cab`) as a speaker cabinet, each drawn by the kit
//! (`face::hardware`) from its own contract's parameters.
//!
//! An amp's capture has no knobs of its own (`amp-sim`: "its gain, tone and
//! voicing are the capture's"), so its face has the two trims round it and
//! says so; it never draws a gain or tone knob that would do nothing.

use dioxus::prelude::*;
use face::hardware::{self, Design};
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;

/// How the amp looks: input and output as knobs, and its plate.
pub static AMP: Design = Design {
    label: "Amp",
    finish: "#1d1b19",
    ink: "#f0e6cf",
    accent: "#e8c35a",
    knobs: &[amp_sim::id::INPUT, amp_sim::id::OUTPUT],
    switches: &[],
    display: Some(plate),
};

/// The amp's plate: its gain and tone are its capture's.
fn plate(_: &FaceProps, width: f64, height: f64) -> Element {
    rsx! {
        div { style: "width:{width}px; height:{height}px; display:flex; align-items:center; justify-content:center; font-size:10px; color:#e8c35a; text-align:center; line-height:1.1;",
            "gain and tone: the capture's"
        }
    }
}

/// How the cabinet looks: its level as a knob, its grille as its picture.
pub static CAB: Design = Design {
    label: "Cab",
    finish: "#262422",
    ink: "#e7e1d4",
    accent: "#c9b88a",
    knobs: &[amp_sim::cab::id::LEVEL],
    switches: &[],
    display: Some(grille),
};

/// The cabinet's grille: two speakers behind cloth (artwork: what it is,
/// not what it plays).
fn grille(_: &FaceProps, width: f64, height: f64) -> Element {
    let r = (height / 2.0 - 4.0).min(width / 4.0 - 4.0).max(4.0);
    rsx! {
        svg { width: "{width}", height: "{height}", view_box: "0 0 {width} {height}",
            rect { x: "1", y: "1", width: "{width - 2.0}", height: "{height - 2.0}", fill: "#3b362e", stroke: "#000", stroke_width: "1" }
            circle { cx: "{width * 0.27}", cy: "{height / 2.0}", r: "{r}", fill: "#24211c", stroke: "#57503f", stroke_width: "2" }
            circle { cx: "{width * 0.73}", cy: "{height / 2.0}", r: "{r}", fill: "#24211c", stroke: "#57503f", stroke_width: "2" }
            circle { cx: "{width * 0.27}", cy: "{height / 2.0}", r: "{r / 3.0}", fill: "#2f2b24" }
            circle { cx: "{width * 0.73}", cy: "{height / 2.0}", r: "{r / 3.0}", fill: "#2f2b24" }
        }
    }
}

fn amp(props: FaceProps) -> Element {
    hardware::draw(props, &AMP)
}

fn cab(props: FaceProps) -> Element {
    hardware::draw(props, &CAB)
}

/// The forms both are drawn in.
macro_rules! forms {
    ($face:ident) => {
        &[
            (FormFactor::AmpHead, $face),
            (FormFactor::Lane, $face),
            (FormFactor::LaneTall, $face),
            (FormFactor::Rack { units: 2 }, $face),
            (FormFactor::Block, $face),
            (FormFactor::Pedal, $face),
            (FormFactor::Panel, $face),
        ]
    };
}

/// The amp simulator's faces.
pub static AMP_SIM: ProcessorFaces = ProcessorFaces {
    processor: "fts:amp-sim",
    faces: forms!(amp),
    named: &[],
};

/// The NAM player's: the same amp (its parameters are the same trims).
pub static NAM: ProcessorFaces = ProcessorFaces {
    processor: "fts:nam",
    faces: forms!(amp),
    named: &[],
};

/// The cabinet's.
pub static CABINET: ProcessorFaces = ProcessorFaces {
    processor: amp_sim::cab::PROCESSOR,
    faces: forms!(cab),
    named: &[],
};

#[cfg(test)]
mod tests {
    use parameters::ParameterId;

    use super::*;

    /// What `faces` draws in `form` with `parameters` at their defaults.
    fn drawn(faces: &'static ProcessorFaces, parameters: Vec<parameters::Parameter>, form: FormFactor) -> String {
        #[derive(Props, Clone, PartialEq)]
        struct Case {
            faces: &'static str,
            parameters: Vec<parameters::Parameter>,
            form: FormFactor,
        }
        #[allow(non_snake_case)]
        fn Root(case: Case) -> Element {
            let set = [&AMP_SIM, &NAM, &CABINET]
                .into_iter()
                .find(|set| set.processor == case.faces)
                .expect("one of ours");
            let render = set.face(case.form).expect("a face in every form it declares");
            render(FaceProps {
                session: None,
                parameters: case.parameters,
                values: Vec::new(),
                form: case.form,
                name: "Clean".into(),
                processor: case.faces.into(),
                bypassed: false,
                on_change: EventHandler::new(|_: (ParameterId, f64)| {}),
                on_bypass: None,
            })
        }
        let mut dom = VirtualDom::new_with_props(
            Root,
            Case {
                faces: faces.processor,
                parameters,
                form,
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn the_amp_has_its_two_trims_and_says_its_tone_is_the_captures() {
        let html = drawn(&AMP_SIM, amp_sim::parameters(), FormFactor::AmpHead);
        assert!(
            html.contains(r#"data-knob="input_db""#) && html.contains(r#"data-knob="output_db""#),
            "{html}"
        );
        assert!(html.contains("the capture"), "it says where its gain and tone are");
        assert!(!html.contains("data-knob=\"gain\""), "no knob that would do nothing");
    }

    #[test]
    fn the_cabinet_has_its_level_in_every_form() {
        for (form, _) in CABINET.faces {
            let html = drawn(&CABINET, amp_sim::cab::parameters(), *form);
            assert!(html.contains(r#"data-knob="level""#), "{form:?}: {html}");
            assert!(html.contains(&format!(r#"data-form="{}""#, form.id())), "{form:?}");
        }
    }
}
