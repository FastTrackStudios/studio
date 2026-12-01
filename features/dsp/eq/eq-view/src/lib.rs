//! The EQ's face (old Studio's `plugin-ui` `eq::ui` and `eq::analyzer::ui`,
//! moved as is): the spectrum analyser's painters, and behind its features
//! the graph, the panels and the plug-in editor.

pub mod analyzer;
#[cfg(feature = "eq-ui")]
pub mod ui;

/// Its faces in the `face` kit's registry: the EQ (the program EQ, in a rack), drawn by
/// `plugin-faces`' adapter (a picture of the Frame face). Every other form
/// is the generic face, from its contract's parameters.
#[cfg(feature = "faces")]
pub mod registered {
    use face::ProcessorFaces;
    use face_form::FormFactor;
    use plugin_faces::adapter::frame_face;

    pub static FACES: ProcessorFaces = ProcessorFaces {
        processor: "fts:eq",
        faces: &[(FormFactor::Rack { units: 2 }, frame_face)],
        named: &[],
    };
}
