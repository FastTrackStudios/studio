//! Which frame face edits a block, from the faces bundled with Signal
//! (`rig-faces/faces.json` in [`super::faces_dir`]): `block-faces`' choice
//! on this computer's manifest.

use std::sync::OnceLock;

use serde_json::Value;

use block_faces::choice::{EditorFace, Pick};

// layout:allow(static) the manifest, read once from the faces folder
static MANIFEST: OnceLock<Option<Value>> = OnceLock::new();

fn manifest() -> Option<&'static Value> {
    MANIFEST
        .get_or_init(|| {
            let path = super::faces_dir().join("rig-faces").join("faces.json");
            std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok())
        })
        .as_ref()
}

/// The face that edits a block of `kind` (`delay`, `reverb`, `gate`,
/// `comp`, `eq`, `cab`, `nam`, `amp-sim`, `modulation`, `pitch`, `unison`,
/// `saturation`, `limiter`, `transient`, `drum-trigger`), if the manifest
/// has one.
#[must_use]
pub fn editor_face(kind: &str, pick: Pick<'_>) -> Option<EditorFace> {
    block_faces::choice::editor_face_in(manifest()?, kind, pick)
}

