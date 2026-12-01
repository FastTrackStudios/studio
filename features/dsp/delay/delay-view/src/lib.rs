//! The delay's face (old Studio's `plugin-ui` `delay::ui`, moved as is): its
//! editor, faces and visualiser.

#[cfg(feature = "delay-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the delay (the digital delay in a rack; pedals by name), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:delay",
        faces: &[(FormFactor::Rack { units: 2 }, frame_face)],
        named: &[("short delay", FormFactor::Pedal, frame_face), ("haze delay", FormFactor::Pedal, frame_face)],
    };
}
