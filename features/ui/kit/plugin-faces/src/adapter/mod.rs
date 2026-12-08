//! The hand-made faces as faces of the `face` kit: a Frame face (a `frame`
//! scene) drawn where a chain view asks for its processor in a form factor.
//!
//! A Frame face is a scene, not Dioxus elements. Here it's painted on the
//! CPU (`frame::render::paint_scene_into` into `anyrender_vello_cpu`, the
//! renderer the view test kit uses) at its form's size, once per face and
//! size, and drawn as a PNG in an SVG `image`. So it's a picture: its own
//! controls don't move (a block's panel is the generic face, whose do), it
//! shows its authored settings rather than the block's, and its text is
//! drawn without a font book (as bars). Each of those is the Frame player's
//! to do, not this adapter's.
//!
//! [`frame_face`] is the one render function: it picks the face by the
//! processor, the form and (for amps and pedals, the second key) the
//! block's name from [`TABLE`] and [`NAMED`]. Each processor's `-view`
//! crate declares the forms it has with it; the amp model and the NAM
//! player have no `-view` crate, so [`AMP_SIM`] and [`NAM`] are declared here.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use dioxus::prelude::*;
use face::{FaceProps, ProcessorFaces};
use face_form::{FormFactor, SizeRule};

use crate::face::Face;

pub mod paint;

/// Each processor's face in a form: (processor, form, plugin, file).
pub const TABLE: &[(&str, FormFactor, &str, &str)] = &[
    ("fts:comp", FormFactor::Rack { units: 2 }, "comp", "01-fet-black"),
    ("fts:comp", FormFactor::Lane, "comp", "01-fet-black-lane"),
    ("fts:comp", FormFactor::LaneTall, "comp", "01-fet-black-tall"),
    ("fts:eq", FormFactor::Rack { units: 2 }, "eq", "01-program-eq"),
    ("fts:delay", FormFactor::Rack { units: 2 }, "delay", "01-digital"),
    ("fts:saturation", FormFactor::Rack { units: 2 }, "saturate", "01-tube"),
    ("fts:saturation", FormFactor::LaneTall, "saturate", "01-tube-tall"),
    ("fts:modulation", FormFactor::Rack { units: 2 }, "modulation", "01-chorus"),
    ("fts:mic-modeling", FormFactor::Block, "rig-blues", "21-cab-2x12"),
];

/// Faces chosen by the block's name (an amp, a pedal): (processor, a word
/// of the name, form, plugin, file).
pub const NAMED: &[(&str, &str, FormFactor, &str, &str)] = &[
    (
        "fts:saturation",
        "mild drive",
        FormFactor::Pedal,
        "suite-studio-blues",
        "03-pedal-standard-mild-drive",
    ),
    (
        "fts:saturation",
        "teal drive",
        FormFactor::Pedal,
        "suite-studio-blues",
        "04-pedal-standard-teal-drive",
    ),
    (
        "fts:saturation",
        "boost",
        FormFactor::Pedal,
        "suite-studio-blues",
        "01-pedal-micro-plain-boost",
    ),
    (
        "fts:delay",
        "short delay",
        FormFactor::Pedal,
        "suite-studio-blues",
        "05-pedal-standard-short-delay",
    ),
    (
        "fts:delay",
        "haze delay",
        FormFactor::Pedal,
        "suite-studio-blues",
        "06-pedal-large-haze-delay",
    ),
    (
        "fts:amp-sim",
        "clean head",
        FormFactor::AmpHead,
        "suite-studio-blues",
        "07-amp-head-clean-head",
    ),
    (
        "fts:amp-sim",
        "lead head",
        FormFactor::AmpHead,
        "suite-studio-blues",
        "08-amp-head-lead-head",
    ),
    (
        "fts:nam",
        "clean head",
        FormFactor::AmpHead,
        "suite-studio-blues",
        "07-amp-head-clean-head",
    ),
    (
        "fts:nam",
        "lead head",
        FormFactor::AmpHead,
        "suite-studio-blues",
        "08-amp-head-lead-head",
    ),
];

/// The face a block shows: a named one whose word its name holds, else the
/// processor's for the form. (plugin, file).
pub fn chosen(processor: &str, name: &str, form: FormFactor) -> Option<(&'static str, &'static str)> {
    let name = name.to_lowercase();
    NAMED
        .iter()
        .find(|(own, word, at, _, _)| *own == processor && *at == form && name.contains(word))
        .map(|(_, _, _, plugin, file)| (*plugin, *file))
        .or_else(|| {
            TABLE
                .iter()
                .find(|(own, at, _, _)| *own == processor && *at == form)
                .map(|(_, _, plugin, file)| (*plugin, *file))
        })
}

/// The forms `processor` has a face for (unnamed), for its declaration.
pub fn forms_of(processor: &str) -> Vec<FormFactor> {
    TABLE
        .iter()
        .filter(|(own, ..)| *own == processor)
        .map(|(_, form, ..)| *form)
        .collect()
}

/// One plugin's faces, built (only that module's), with the looks
/// `crate::all` gives them.
fn built(plugin: &str) -> Vec<Face> {
    let mut faces = match plugin {
        "comp" => {
            let mut faces = crate::comp_fet::faces();
            faces.extend(crate::comp_fet::lane::faces());
            faces
        }
        "eq" => crate::eq::faces(),
        "delay" => crate::delay::faces(),
        "saturate" => crate::saturate::faces(),
        "modulation" => crate::modulation::faces(),
        "suite-studio-blues" => crate::suite_studio_blues::faces(),
        "rig-blues" => crate::rig_blues::faces(),
        _ => Vec::new(),
    };
    for face in &mut faces {
        if face.plugin == "comp" {
            crate::comp_look::apply(&mut face.scene, face.file);
        }
        if face.plugin == "saturate" {
            crate::comp_look::apply_saturator(&mut face.scene, face.file);
        }
    }
    faces
}

/// The size a face is drawn at in `form`, points.
pub fn size_of(form: FormFactor) -> (u32, u32) {
    match form.size() {
        SizeRule::Fixed { size, .. } => (size.width.round() as u32, size.height.round() as u32),
        SizeRule::Rack { units } => (960, 150 * u32::from(units.max(1))),
        SizeRule::Responsive => (960, 300),
    }
}

/// Pictures made, by plugin, file and size: a face is painted once.
type Pictures = HashMap<(&'static str, &'static str, u32, u32), Option<Arc<str>>>;

fn pictures() -> &'static Mutex<Pictures> {
    // layout:allow(static) the faces painted so far: painting one takes milliseconds, and a chain redraws often
    static PICTURES: OnceLock<Mutex<Pictures>> = OnceLock::new();
    PICTURES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Face `file` of `plugin` painted at `width × height`, as a PNG `data:` URL.
pub fn picture(plugin: &'static str, file: &'static str, width: u32, height: u32) -> Option<Arc<str>> {
    let key = (plugin, file, width, height);
    if let Some(made) = pictures().lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return made.clone();
    }
    let made = built(plugin)
        .into_iter()
        .find(|face| face.file == file)
        .and_then(|face| paint(&face, width, height))
        .map(Arc::from);
    pictures().lock().unwrap_or_else(PoisonError::into_inner).insert(key, made.clone());
    made
}

/// A face's scene painted to fit `width × height`, as a PNG `data:` URL.
fn paint(face: &Face, width: u32, height: u32) -> Option<String> {
    use anyrender::ImageRenderer as _;
    let page = *face.scene.pages().first()?;
    let root = *face.scene.node(page)?.children.first()?;
    let boxes = frame::render::anyrender_renderer::build_scene_layout_boxes(&face.scene, root);
    let bounds = boxes.get(&root)?;
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return None;
    }
    // Fitted, keeping its shape, from its own origin.
    let scale = (f64::from(width) / bounds.width).min(f64::from(height) / bounds.height);
    let transform = kurbo::Affine::scale(scale) * kurbo::Affine::translate((-bounds.x, -bounds.y));
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(width, height);
    let mut rgba = Vec::new();
    renderer.render_to_vec(
        |painter| {
            let mut target = paint::HostScene(painter);
            frame::render::paint_scene_into(&mut target, &face.scene, root, transform, None);
        },
        &mut rgba,
    );
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.write_header().ok()?.write_image_data(&rgba).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64(&png)))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for (k, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if k <= chunk.len() {
                ALPHABET[(n >> shift) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

/// The one render function every Frame face registers with: the face
/// [`chosen`] for the props' processor, name and form, painted at the
/// form's size; the generic face where none is (a name that matches no
/// pedal, say, or a face that wouldn't paint).
pub fn frame_face(props: FaceProps) -> Element {
    let (width, height) = size_of(props.form);
    let Some((plugin, file)) = chosen(&props.processor, &props.name, props.form) else {
        return face::GenericFace(props);
    };
    let Some(url) = picture(plugin, file, width, height) else {
        return face::GenericFace(props);
    };
    rsx! {
        svg {
            "data-frame-face": "{plugin}/{file}",
            style: "display:block; width:{width}px; height:{height}px;",
            view_box: "0 0 {width} {height}",
            xmlns: "http://www.w3.org/2000/svg",
            image { href: "{url}", x: "0", y: "0", width: "{width}", height: "{height}" }
        }
    }
}

/// The amp model's faces: amp heads, by the capture's name.
pub static AMP_SIM: ProcessorFaces = ProcessorFaces {
    processor: "fts:amp-sim",
    faces: &[],
    named: &[
        ("clean head", FormFactor::AmpHead, frame_face),
        ("lead head", FormFactor::AmpHead, frame_face),
    ],
};

/// The NAM player's: the same heads, by the capture's name.
pub static NAM: ProcessorFaces = ProcessorFaces {
    processor: "fts:nam",
    faces: &[],
    named: &[
        ("clean head", FormFactor::AmpHead, frame_face),
        ("lead head", FormFactor::AmpHead, frame_face),
    ],
};
