//! The mic modeller's face: its plug-in editor (old Studio's `plugin-ui`
//! `mic::ui`, moved as is).

#[cfg(feature = "mic-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the cab and mics (a 2x12 cab as a grid block), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:mic-modeling",
        faces: &[(FormFactor::Block, frame_face)],
        named: &[],
    };
}

#[cfg(test)]
mod tests;
