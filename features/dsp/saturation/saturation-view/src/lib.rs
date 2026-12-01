//! The saturator's face: its editor, faces, emphasis panel and the transfer curve, harmonics and bands (old Studio's `plugin-ui`
//! `saturate::ui`, moved as is).

#[cfg(feature = "saturate-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the saturator (the tube in a rack and alone in the lane; drive pedals by name), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:saturation",
        faces: &[(FormFactor::Rack { units: 2 }, frame_face), (FormFactor::LaneTall, frame_face)],
        named: &[("mild drive", FormFactor::Pedal, frame_face), ("teal drive", FormFactor::Pedal, frame_face), ("boost", FormFactor::Pedal, frame_face)],
    };
}
