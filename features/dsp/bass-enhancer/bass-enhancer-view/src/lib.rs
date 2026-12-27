//! Compact Signal chain strip. The full panel is the Frame Pro.
use dioxus::prelude::*;
use face::{FaceProps, GenericFace, ProcessorFaces};
use face_form::FormFactor;
use parameters::ParameterId;

pub static FACES: ProcessorFaces = ProcessorFaces {
    processor: "fts:bass-enhancer",
    faces: &[
        (FormFactor::Rack { units: 2 }, draw),
        (FormFactor::Lane, draw),
        (FormFactor::LaneTall, draw),
        (FormFactor::Panel, draw),
    ],
    named: &[],
};

const STARTS: [(&str, [f64; 6]); 3] = [
    ("Round", [48., 0.28, 0.32, 1., 1.6, 1.]),
    ("Forward", [84., 0.78, 0.46, 0.8, 2.7, 0.]),
    ("Tight", [67., 0.56, 0.38, 1., 1.2, 2.]),
];

fn preset(start: [f64; 6]) -> Vec<(ParameterId, f64)> {
    let mut values = bass_enhancer::DEFAULTS;
    values[..6].copy_from_slice(&start);
    bass_enhancer::parameters()
        .into_iter()
        .zip(values)
        .map(|(p, v)| (p.id, v))
        .collect()
}

fn draw(face: FaceProps) -> Element {
    let change = face.on_change;
    let session = face.session.clone();
    rsx! {
    div{ style:"display:flex;flex-direction:column;gap:6px;min-width:0;",
    div{style:"display:flex;gap:6px;align-items:center;",
    for (name,start) in STARTS{
     button{key:"{name}",style:"color:#cedfff;background:#26354b;border:0;border-radius:4px;padding:5px 9px;",
      onclick:{let session=session.clone();move |_|{
        let edits=preset(start);
        if let Some(s)=&session{s.apply.call((edits,s.state.clone()));}else{for edit in edits {change.call(edit);}}
      }}, "{name}"}
    }
    }
    {GenericFace(face)}
    }
    }
}

#[test]
fn bass_enhancer_starts_are_in_range() {
    for (_, start) in STARTS {
        for ((id, v), p) in preset(start).into_iter().zip(bass_enhancer::parameters()) {
            assert_eq!(id, p.id);
            assert!((p.min..=p.max).contains(&v));
        }
    }
}
