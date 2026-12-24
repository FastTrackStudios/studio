//! The stage, from above: every fixture where it hangs, lit in the colour
//! and at the level the engine is sending it right now
//! (`stage_picture::StagePicture`, read from the lighting outlet's bytes:
//! nothing here works the show out a second time), a moving head's beam
//! drawn the way its pan points and as far out as its tilt throws it.
//! Upstage is the top of the plan.
//!
//! The window hands it a new picture each frame the lights change, so it
//! follows playback and a live edit within a frame or two.

pub mod plan;

use dioxus::prelude::*;
use stage_picture::{Kind, StagePicture};

/// What the view names, for scripts (`showcase_kit::point`).
pub const POINTING: &[(&str, &str)] = &[
    ("the stage", "[data-stage]"),
    ("the fixture {name}", "[data-fixture={name}]"),
    ("the beam of {name}", "[data-beam={name}]"),
];

/// The colours the stage is drawn in (the window gives its theme's).
#[derive(Debug, Clone, PartialEq)]
pub struct StageLook {
    pub ground: String,
    pub deck: String,
    pub rule: String,
    pub ink: String,
    pub faint: String,
}

impl Default for StageLook {
    fn default() -> Self {
        StageLook {
            ground: "#0b0c0e".into(),
            deck: "#16181c".into(),
            rule: "#33363d".into(),
            ink: "#e8e6e1".into(),
            faint: "#6b6f78".into(),
        }
    }
}

/// The stage view at `width` × `height` pixels. `picture` is None when this
/// window has no engine to read the lights from (said, not drawn dark).
#[component]
pub fn StageView(picture: Option<StagePicture>, width: f32, height: f32, #[props(default)] look: StageLook) -> Element {
    let Some(picture) = picture else {
        return rsx! {
            div {
                "data-stage": "none",
                style: "width:{width}px; height:{height}px; background:{look.ground}; color:{look.faint}; padding:16px; box-sizing:border-box; font-size:13px;",
                "The stage shows the lights the engine sends: this window has no engine to read them from."
            }
        };
    };
    let place = plan::Plan::new(&picture, width, height);
    let fixtures = picture.fixtures.iter().map(|fixture| {
        let (x, y) = place.at(fixture.x, fixture.y);
        let size = place.size(fixture.kind);
        let lit = fixture.lit();
        let glow = (fixture.intensity.clamp(0.0, 1.0) * 28.0).round();
        let percent = (fixture.intensity.clamp(0.0, 1.0) * 100.0).round();
        let ring = if fixture.patched { look.rule.clone() } else { "#5a2a2a".to_owned() };
        let shape = if fixture.kind == Kind::Mover { "border-radius:4px;" } else { "border-radius:50%;" };
        let pan = fixture.pan.map(|pan| format!("{pan:.0}")).unwrap_or_default();
        let name = fixture.name.clone();
        rsx! {
            div {
                key: "{fixture.chan}",
                "data-fixture": "{name}",
                "data-colour": "{lit}",
                "data-intensity": "{percent}",
                "data-pan": "{pan}",
                style: "position:absolute; left:{x - size / 2.0}px; top:{y - size / 2.0}px; width:{size}px; height:{size}px; {shape} background:{lit}; border:2px solid {ring}; box-sizing:border-box; box-shadow:0 0 {glow}px {glow / 2.0}px {lit};",
            }
            div {

                style: "position:absolute; left:{x - 40.0}px; top:{y + size / 2.0 + 3.0}px; width:80px; text-align:center; font-size:10px; color:{look.faint}; pointer-events:none;",
                "{name}"
            }
        }
    });
    let beams = picture
        .fixtures
        .iter()
        .filter(|f| f.kind == Kind::Mover && f.intensity > 0.01)
        .filter_map(|fixture| {
            let (from, to) = place.beam(fixture)?;
            let lit = fixture.lit();
            let name = fixture.name.clone();
            Some(rsx! {
                line {
                    key: "b{fixture.chan}",
                    "data-beam": "{name}",
                    x1: "{from.0}",
                    y1: "{from.1}",
                    x2: "{to.0}",
                    y2: "{to.1}",
                    stroke: "{lit}",
                    stroke_width: "6",
                    stroke_linecap: "round",
                    opacity: "0.8",
                }
                circle { cx: "{to.0}", cy: "{to.1}", r: "14", fill: "{lit}", opacity: "0.45" }
            })
        });
    let (deck_x, deck_y, deck_w, deck_h) = place.deck();
    rsx! {
        div {
            "data-stage": "",
            style: "position:relative; width:{width}px; height:{height}px; background:{look.ground}; overflow:hidden; font-family:Fira Sans, DejaVu Sans, sans-serif;",
            div {
                style: "position:absolute; left:{deck_x}px; top:{deck_y}px; width:{deck_w}px; height:{deck_h}px; background:{look.deck}; border:1px solid {look.rule}; box-sizing:border-box;",
            }
            div { style: "position:absolute; left:{deck_x + 6.0}px; top:{deck_y + 4.0}px; font-size:10px; color:{look.faint};", "Upstage" }
            div { style: "position:absolute; left:{deck_x + 6.0}px; top:{deck_y + deck_h - 16.0}px; font-size:10px; color:{look.faint};", "Downstage" }
            svg {
                style: "position:absolute; left:0; top:0; pointer-events:none;",
                width: "{width}",
                height: "{height}",
                view_box: "0 0 {width} {height}",
                {beams}
            }
            {fixtures}
        }
    }
}

#[cfg(test)]
mod tests;
