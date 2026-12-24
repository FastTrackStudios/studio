//! The FX row's face in a browser, where no window's renderer is: the
//! faces are served beside the rig's module (`signal/rig-faces/`, copied
//! there by `just signal-into`), the block's face picked from their
//! manifest as natively (`block_faces::choice`), its version that fills
//! the box drawn on the CPU (`block_faces::surface`) as a picture, and a
//! hand on it the block's edits through the same bindings. A block with no
//! face (or a page with no faces served) shows its cards.

use std::{cell::RefCell, rc::Rc};

use block_faces::choice::{self, EditorFace, Pick, Tier};
use block_faces::surface::FaceSurface;
use dioxus::prelude::*;
use parameters::Parameter;
use serde_json::Value;

use super::fx_row::Cards;
use crate::adapter::Rig;

/// Where the faces are served, relative to the page.
pub(super) const FACES: &str = "signal/rig-faces/";

/// A file's text, fetched (none: not served).
pub(super) async fn fetched(url: String) -> Option<String> {
    let mut eval = document::eval(
        r#"const url = await dioxus.recv();
        try { const r = await fetch(url); dioxus.send(r.ok ? await r.text() : ""); }
        catch (e) { dioxus.send(""); }"#,
    );
    eval.send(url).ok()?;
    let text: String = eval.recv().await.ok()?;
    (!text.is_empty()).then_some(text)
}

/// A file's bytes, fetched (none: not served): a face's pictures and fonts.
pub(super) async fn fetched_bytes(url: String) -> Option<Vec<u8>> {
    let mut eval = document::eval(
        r#"const url = await dioxus.recv();
        try { const r = await fetch(url); dioxus.send(r.ok ? Array.from(new Uint8Array(await r.arrayBuffer())) : null); }
        catch (e) { dioxus.send(null); }"#,
    );
    eval.send(url).ok()?;
    eval.recv::<Option<Vec<u8>>>().await.ok().flatten()
}

/// Milliseconds since the page opened, for the face's motion.
fn now() -> f64 {
    // layout:allow(static) the page's clock, read once
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(web_time::Instant::now).elapsed().as_secs_f64() * 1e3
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

/// The surface open now: its version's file, and it.
type Open = Rc<RefCell<Option<(String, FaceSurface)>>>;

/// The block's face, or its cards.
#[component]
pub(super) fn WebFace(
    block: String,
    kind: String,
    algorithm: Option<String>,
    name: String,
    capture: String,
    bands: bool,
    held: Vec<(String, f64)>,
    bypass: bool,
    parameters: Vec<Parameter>,
) -> Element {
    let rig = use_context::<Rig>();
    let manifest = use_resource(|| fetched(format!("{FACES}faces.json")));
    let catalog = use_resource(|| fetched(format!("{FACES}rig-faces.catalog.json")));
    let mut boxed = use_signal(|| (0.0_f64, 0.0_f64));
    let mut version: Signal<Option<Tier>> = use_signal(|| None);
    let markup = use_resource(move || {
        let file = version().map(|tier| tier.face);
        async move { fetched(format!("{FACES}{}.frame", file?)).await }
    });
    let open: Open = use_hook(|| Rc::new(RefCell::new(None)));
    let mut ticks = use_signal(|| 0_u64);

    let doc: Option<Value> = manifest.read().clone().flatten().and_then(|text| serde_json::from_str(&text).ok());
    let pick = Pick {
        algorithm: algorithm.as_deref(),
        name: &name,
        capture: &capture,
        bands,
    };
    let face: Option<EditorFace> = doc.as_ref().and_then(|doc| choice::editor_face_in(doc, &kind, pick));
    let cards = || {
        let values: Vec<(Parameter, f64)> = parameters
            .iter()
            .map(|p| {
                (
                    p.clone(),
                    held.iter()
                        .find(|(k, _)| *k == signal::parameter_key(&p.id))
                        .map_or(p.default, |(_, v)| *v),
                )
            })
            .collect();
        rsx! { Cards { block: block.clone(), parameters: values } }
    };
    let Some(face) = face else { return cards() };
    // The version that fills the box (the face's own until the box is known).
    let want = choice::best_tier(&face.tiers, boxed())
        .cloned()
        .or_else(|| face.tiers.first().cloned());
    if *version.peek() != want {
        version.set(want.clone());
    }
    let Some(tier) = want else { return cards() };
    // Opened again for another version, once its markup and the catalog are here.
    let text = markup.read().clone().flatten();
    let shown_file = open.borrow().as_ref().map(|(file, _)| file.clone());
    if shown_file.as_deref() != Some(tier.face.as_str()) {
        if let (Some(text), Some(Some(catalog))) = (text, catalog.read().clone()) {
            let this = EditorFace {
                face: tier.face.clone(),
                namespace: face.namespace.clone(),
                size: tier.size,
                tiers: face.tiers.clone(),
            };
            *open.borrow_mut() = FaceSurface::parse(this, &text, &catalog)
                .ok()
                .map(|surface| (tier.face.clone(), surface));
        }
    }
    let _ = ticks();
    let picture = {
        let mut guard = open.borrow_mut();
        guard.as_mut().and_then(|(_, surface)| {
            let (w, h) = surface.fit(boxed());
            let mut values = held.clone();
            values.push(("on".to_string(), if bypass { 0.0 } else { 1.0 }));
            surface.show(&values);
            surface
                .png(2.0, now())
                .ok()
                .map(|png| (w, h, format!("data:image/png;base64,{}", base64(&png))))
        })
    };
    let hand = {
        let (open, rig, block) = (Rc::clone(&open), rig.clone(), block.clone());
        move |edits: Vec<(String, f64)>| {
            for (key, value) in edits {
                if key == "on" {
                    rig.set_bypass(&block, Some(value < 0.5));
                } else {
                    rig.set_parameter(&block, &key, value);
                }
            }
            let _ = &open;
            ticks += 1;
        }
    };
    let (down, moved, up) = (Rc::clone(&open), Rc::clone(&open), Rc::clone(&open));
    let (mut on_down, mut on_move, mut on_up) = (hand.clone(), hand.clone(), hand);
    rsx! {
        div {
            "data-web-face": "{tier.face}",
            style: "width: 100%; height: 100%; display: flex; align-items: center; justify-content: center; touch-action: none;",
            onmounted: move |mounted| async move {
                if let Ok(rect) = mounted.get_client_rect().await {
                    boxed.set((rect.width(), rect.height()));
                }
            },
            if let Some((w, h, src)) = picture {
                img {
                    src: "{src}",
                    draggable: "false",
                    style: "width: {w}px; height: {h}px; display: block; user-select: none;",
                    onpointerdown: move |e| {
                        let p = e.element_coordinates();
                        let edits = down.borrow_mut().as_mut().map(|(_, s)| s.down((p.x, p.y), e.modifiers().shift(), now())).unwrap_or_default();
                        on_down(edits);
                    },
                    onpointermove: move |e| {
                        let p = e.element_coordinates();
                        let edits = moved.borrow_mut().as_mut().map(|(_, s)| s.moved((p.x, p.y), now())).unwrap_or_default();
                        on_move(edits);
                    },
                    onpointerup: move |e| {
                        let p = e.element_coordinates();
                        let edits = up.borrow_mut().as_mut().map(|(_, s)| s.up((p.x, p.y), now())).unwrap_or_default();
                        on_up(edits);
                    },
                }
            } else {
                span { style: "color: #8f939b; font-size: 13px;", "{tier.face}" }
            }
        }
    }
}
