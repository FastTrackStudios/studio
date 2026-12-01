//! The compressor's face (old Studio's `plugin-ui` `comp::ui`, moved as is):
//! the compressor and limiter editors, their faces, meters and visualiser.

#[cfg(feature = "comp-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the compressor (the FET, in a rack and in the FX lane), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:comp",
        faces: &[(FormFactor::Rack { units: 2 }, frame_face), (FormFactor::Lane, frame_face), (FormFactor::LaneTall, frame_face)],
        named: &[],
    };
}
