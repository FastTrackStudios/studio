//! The reverb's faces in the shared form factors (the `face` crate): its
//! drawn space ([`SpaceFace`]) as a 2U rack unit and as its panel; the
//! kit's hardware ([`DESIGN`], from the `reverb` contract's parameters) as a
//! pedal, a strip in the FX lane and a grid block.

use std::collections::HashMap;

use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces};
use face_form::FormFactor;
use fts_audio_ui::ParamHandle;
use futures_util::StreamExt;
use parameters::{Normalized, ParameterId};

use crate::ui::faces::SpaceFace;

/// The reverb's processor id: what a block names it by (`fts:` and Signal's
/// block name).
pub const PROCESSOR: &str = "fts:reverb";

/// What the reverb has a face of its own for.
pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: PROCESSOR,
    faces: &[
        (FormFactor::Rack { units: 2 }, space),
        (FormFactor::Panel, space),
        (FormFactor::Pedal, hardware_face),
        (FormFactor::Lane, hardware_face),
        (FormFactor::LaneTall, hardware_face),
        (FormFactor::Block, hardware_face),
        (FormFactor::AmpHead, hardware_face),
    ],
    named: &[],
};

/// How the reverb looks where its space has no room: decay, size, pre-delay,
/// damping, tone and mix as knobs, its space as a switch.
pub static DESIGN: face::hardware::Design = face::hardware::Design {
    label: "Space",
    finish: "#3b2f5c",
    ink: "#efe9ff",
    accent: "#b79cff",
    knobs: &[
        reverb::id::DECAY,
        reverb::id::SIZE,
        reverb::id::PREDELAY,
        reverb::id::DAMPING,
        reverb::id::TONE,
        reverb::id::MIX,
    ],
    switches: &[reverb::id::PROFILE],
    display: None,
};

fn hardware_face(props: FaceProps) -> Element {
    face::hardware::draw(props, &DESIGN)
}

/// The space, with the drag state its controls share: a face brings what
/// it needs, so any host (a chain lane, a panel) can draw it.
fn space(props: FaceProps) -> Element {
    rsx! {
        fts_audio_ui::drag::DragProvider { fill: true,
            Space { face: props }
        }
    }
}

/// The drawn space, bound to `face`'s parameters: each a handle reading its
/// value and sending a move to `face.on_change`. A handle's closures must be
/// `Send` and an event handler isn't, so a move crosses a channel to a task
/// on the face's own thread, which calls the handler the face has now.
#[component]
fn Space(face: FaceProps) -> Element {
    let props = face;
    let mut latest = use_hook(|| CopyValue::new(props.on_change));
    latest.set(props.on_change);
    let moves = use_hook(|| {
        let (sender, mut receiver) = futures_channel::mpsc::unbounded::<(ParameterId, f64)>();
        spawn(async move {
            while let Some(moved) = receiver.next().await {
                latest().call(moved);
            }
        });
        sender
    });
    let at = |id: &str| props.parameters.iter().position(|p| p.id == ParameterId::name(id));
    let value = |n: usize| props.values.get(n).copied().unwrap_or(props.parameters[n].default);
    let profile = at(reverb::id::PROFILE)
        .and_then(|n| reverb::profiles::PROFILES.get(value(n).round().max(0.0) as usize))
        .unwrap_or(&reverb::profiles::PROFILES[0]);
    let mut handles = HashMap::new();
    for (n, parameter) in props.parameters.iter().enumerate() {
        let ParameterId::Name(name) = &parameter.id else { continue };
        let position = parameter.normalize(value(n)).get() as f32;
        let shown = parameter.text(value(n));
        let (id, along, label) = (parameter.id.clone(), parameter.clone(), parameter.name.clone());
        let sender = moves.clone();
        let moved = move |position: f32| {
            // A face that's gone has no one to tell: dropping the move is right.
            let _ = sender.unbounded_send((id.clone(), along.plain(Normalized::new(f64::from(position)))));
        };
        let handle = ParamHandle::new(
            move || position,
            || {},
            moved,
            || {},
            move || shown.clone(),
            move || label.clone(),
            |_| None,
        )
        .with_default(parameter.default_position().get() as f32)
        .with_step_count(parameter.step_count().map(|steps| steps as usize));
        handles.insert(name.clone(), handle);
    }
    rsx! { SpaceFace { profile_id: profile.id.to_string(), handles, frame: 0 } }
}
