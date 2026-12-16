//! The modulation effects' face: chorus, tremolo and wah editors and
//! visualiser (old Studio's `plugin-ui` `modulation::ui`, moved as is).

#[cfg(feature = "modulation-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the modulation (the chorus, in a rack), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:modulation",
        faces: &[(FormFactor::Rack { units: 2 }, frame_face)],
        named: &[],
    };
}

#[cfg(test)]
mod tests;
