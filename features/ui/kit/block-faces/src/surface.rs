//! A block's face drawn on the CPU and played by a pointer, anywhere a
//! window's renderer isn't (a browser): parsed from its markup (`.frame`
//! text) and the faces' catalog, laid out for a box, shown the block's
//! values, painted to a PNG, and its pointer's edits the block's through
//! [`crate::binding`].

use std::collections::BTreeMap;

use frame::embed::cpu::{Rasterizer, snapshot};
use frame::embed::{Button, DocumentView, Embed, EmbedHost, EngineCall, Modifiers, Pointer};
use frame::surface::proto::{Catalog, ParamAddr, ParamValue};
use frame::surface::runtime::Surface;

use crate::binding;
use crate::choice::EditorFace;

/// A face's edit as the block's: `(key, value)` (`on` is the block's
/// bypass, `("on", 0|1)`), or `None` for a control that is none of the
/// block's (a meter's source, a nameplate's preset arrow).
#[must_use]
pub fn block_edit(namespace: &str, catalog: &Catalog, call: &EngineCall, held: &[(String, f64)]) -> Option<(String, f64)> {
    let EngineCall::SetParam { addr, value, .. } = call else {
        return None;
    };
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
#[must_use]
pub fn values(namespace: &str, catalog: &Catalog, params: &[(String, f64)]) -> Vec<ParamValue> {
    binding::leaves(namespace, params)
        .into_iter()
        .filter_map(|(leaf, real)| {
            let addr = ParamAddr::new(format!("{namespace}/{leaf}"));
            let value = catalog.param(&addr)?.range.to_normalized(real);
            Some(ParamValue { addr, value })
        })
        .collect()
}

/// A block's face, live on the CPU.
pub struct FaceSurface {
    pub face: EditorFace,
    embed: Embed,
    raster: Rasterizer,
    catalog: Catalog,
    held: Vec<(String, f64)>,
}

impl FaceSurface {
    /// `face` from its markup (its `.frame` file's text) and the faces'
    /// catalog (`rig-faces.catalog.json`'s text). Its pictures and fonts'
    /// sidecar isn't read: a texture it paints from is left out.
    ///
    /// # Errors
    /// Markup that doesn't parse, or a catalog that isn't one.
    pub fn parse(face: EditorFace, markup: &str, catalog: &str) -> Result<Self, String> {
        let scene = frame::document::text::parse(markup, BTreeMap::new()).map_err(|e| format!("{}: {e}", face.face))?;
        let catalog: Catalog = serde_json::from_str(catalog).map_err(|e| format!("the faces' catalog: {e}"))?;
        let view = DocumentView::new(Surface::from_scene(scene), catalog.clone(), EmbedHost::Mcp);
        let mut embed = Embed::new(view, EmbedHost::Mcp);
        embed.set_size(face.size.0, face.size.1);
        Ok(Self {
            face,
            embed,
            raster: Rasterizer::new(),
            catalog,
            held: Vec::new(),
        })
    }

    /// Laid out for a `width × height` box (px): the face's own
    /// proportions, as large as fit.
    pub fn fit(&mut self, (width, height): (f64, f64)) -> (f64, f64) {
        let (w, h) = self.face.size;
        let scale = (width / w).min(height / h).max(0.01);
        let size = ((w * scale).max(1.0), (h * scale).max(1.0));
        self.embed.set_size(size.0, size.1);
        size
    }

    /// The block's values now (by key): the face moves to them.
    pub fn show(&mut self, params: &[(String, f64)]) {
        params.clone_into(&mut self.held);
        let on: Vec<ParamValue> = values(&self.face.namespace, &self.catalog, params);
        self.embed.apply_values(on);
    }

    /// Painted at `scale` device pixels a pixel, `t` ms in, as a PNG.
    ///
    /// # Errors
    /// When the PNG can't be written.
    pub fn png(&mut self, scale: f64, t: f64) -> Result<Vec<u8>, String> {
        snapshot(&mut self.raster, &mut self.embed, scale, t).png()
    }

    /// A pointer pressed at `(x, y)` (box px, `fine`: Shift held): the
    /// block's edits it makes.
    pub fn down(&mut self, (x, y): (f64, f64), fine: bool, t: f64) -> Vec<(String, f64)> {
        self.pointer(
            Pointer::Down {
                x,
                y,
                button: Button::Left,
                mods: Modifiers {
                    fine,
                    ..Modifiers::default()
                },
            },
            t,
        )
    }

    /// The pointer moved to `(x, y)`.
    pub fn moved(&mut self, (x, y): (f64, f64), t: f64) -> Vec<(String, f64)> {
        self.pointer(Pointer::Move { x, y }, t)
    }

    /// The pointer let go at `(x, y)`.
    pub fn up(&mut self, (x, y): (f64, f64), t: f64) -> Vec<(String, f64)> {
        self.pointer(
            Pointer::Up {
                x,
                y,
                button: Button::Left,
            },
            t,
        )
    }

    fn pointer(&mut self, event: Pointer, t: f64) -> Vec<(String, f64)> {
        let calls = self.embed.pointer(event, t).calls;
        calls
            .iter()
            .filter_map(|call| block_edit(&self.face.namespace, &self.catalog, call, &self.held))
            .collect()
    }
}
