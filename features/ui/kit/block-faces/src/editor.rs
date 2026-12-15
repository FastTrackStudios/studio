//! A block's face as a plug-in's editor: the face [`crate::choice`] picks
//! for the block, drawn by frame's nice-plug embed (`FrameEmbeddedEditor`,
//! on the CPU, in the host's slot), its controls the block's parameters
//! through [`crate::binding`]. An effect's plug-in build makes one
//! ([`BlockEditor::open`]), hands nice-plug its `editor`, feeds it the
//! block's values ([`BlockEditor::show`]) and hears its edits as the
//! block's (`key`, value) pairs.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use frame::embed::nice_plug::{EmbedHandle, FrameEmbeddedEditor};
use frame::embed::{DocumentView, EmbedHost, EngineCall};
use frame::surface::proto::{Catalog, ParamAddr, ParamValue};
use frame::surface::runtime::Surface;

use crate::binding;
use crate::choice::{EditorFace, Pick};

/// The block's values, as the editor last had them (a knob's role is
/// placed by the block's profile among them).
type Held = Arc<Mutex<Vec<(String, f64)>>>;

/// A block's face, open as a plug-in editor.
pub struct BlockEditor {
    /// What nice-plug is handed (`EmbeddedEditor`).
    pub editor: FrameEmbeddedEditor,
    /// The face it shows.
    pub face: EditorFace,
    handle: EmbedHandle,
    catalog: Arc<Catalog>,
    held: Held,
}

/// The faces' set in `dir` (the folder holding `rig-faces`).
fn set(dir: &Path) -> std::path::PathBuf {
    dir.join("rig-faces")
}

/// A face's edit as the block's: `(key, value)` (`on` is the block's
/// bypass, `("on", 0|1)`), or `None` for a control that is none of the
/// block's (a meter's source, a nameplate's preset arrow).
#[must_use]
pub fn block_edit(namespace: &str, catalog: &Catalog, call: &EngineCall, held: &[(String, f64)]) -> Option<(String, f64)> {
    let EngineCall::SetParam { addr, value, .. } = call else { return None };
    let (ns, leaf) = addr.0.split_once('/')?;
    if ns != namespace {
        return None;
    }
    let real = catalog.param(addr)?.range.to_real(*value);
    if leaf == "on" {
        return Some(("on".to_string(), real));
    }
    binding::to_block_on(namespace, leaf, real, held)
}

/// The block's values as the face's controls hold them (normalized).
fn values(namespace: &str, catalog: &Catalog, params: &[(String, f64)]) -> Vec<ParamValue> {
    binding::leaves(namespace, params)
        .into_iter()
        .filter_map(|(leaf, real)| {
            let addr = ParamAddr::new(format!("{namespace}/{leaf}"));
            let value = catalog.param(&addr)?.range.to_normalized(real);
            Some(ParamValue { addr, value })
        })
        .collect()
}

impl BlockEditor {
    /// The face a block of `kind` set up as `pick` wears, from the faces in
    /// `dir`, open as an editor showing `params` (the block's values by
    /// key); `on_edit` hears each edit as the block's `(key, value)`.
    ///
    /// # Errors
    /// When the faces aren't there, the block has no face, or its face's
    /// file doesn't open.
    pub fn open(dir: &Path, kind: &str, pick: Pick<'_>, params: &[(String, f64)], on_edit: impl Fn(String, f64) + Send + Sync + 'static) -> Result<Self, String> {
        let set = set(dir);
        let manifest = std::fs::read_to_string(set.join("faces.json")).map_err(|e| format!("faces.json: {e}"))?;
        let doc: serde_json::Value = serde_json::from_str(&manifest).map_err(|e| format!("faces.json: {e}"))?;
        let face = crate::choice::editor_face_in(&doc, kind, pick).ok_or_else(|| format!("a {kind} block has no face"))?;
        let scene = frame::document::io::load_surface(set.join(format!("{}.frame", face.face))).map_err(|e| format!("{}: {e}", face.face))?;
        let catalog_text = std::fs::read_to_string(set.join("rig-faces.catalog.json")).map_err(|e| format!("the faces' catalog: {e}"))?;
        let catalog: Arc<Catalog> = Arc::new(serde_json::from_str(&catalog_text).map_err(|e| format!("the faces' catalog: {e}"))?);
        let held: Held = Arc::new(Mutex::new(params.to_vec()));
        let view = DocumentView::new(Surface::from_scene(scene), (*catalog).clone(), EmbedHost::Mcp);
        let (namespace, edits_catalog, edits_held) = (face.namespace.clone(), Arc::clone(&catalog), Arc::clone(&held));
        let editor = FrameEmbeddedEditor::new(view, move |calls| {
            let held = edits_held.lock().unwrap_or_else(PoisonError::into_inner).clone();
            for call in &calls {
                if let Some((key, value)) = block_edit(&namespace, &edits_catalog, call, &held) {
                    on_edit(key, value);
                }
            }
        });
        let handle = editor.handle();
        let opened = Self { editor, face, handle, catalog, held };
        opened.show(params);
        Ok(opened)
    }

    /// The block's values now (by key): the face moves to them.
    pub fn show(&self, params: &[(String, f64)]) {
        params.clone_into(&mut self.held.lock().unwrap_or_else(PoisonError::into_inner));
        self.handle.apply_values(values(&self.face.namespace, &self.catalog, params));
    }

    /// The editor's embed, for anything else it offers (its size, a paint).
    pub fn with<R>(&self, f: impl FnOnce(&mut frame::embed::Embed) -> R) -> R {
        self.handle.with(f)
    }
}
