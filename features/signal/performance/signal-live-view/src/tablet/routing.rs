//! The routing grid — old Signal's tablet `routing.rs` `Routing`: the
//! playing patch's blocks as the canvas draws them (`routing_canvas`),
//! modules left to right in chain order, a tap picking a block or a
//! module. What differs: the blocks come from the profile's chain (not the
//! rig client's `LiveBlock`s), so the modules are tonight's rig's:
//!
//!   Input (bare)   the gate and the compressor
//!   Drive          the MicroSynth (pitch) and the Kilt (a NAM capture)
//!   Amp            the Tone Hammer (a NAM capture)
//!   Core           the EQ, the boost and the limiter
//!
//! Blocks wear their frame faces (`faces`: `rig-faces/faces.json`, from
//! `SIGNAL_FRAME_DIR` or the app's bundle); with none installed, and for a
//! block no face matches, a cell wears its type's glyph. No cover art.

use dioxus::prelude::*;
use signal::{Block, BlockKind};

use super::face_binding;
use super::routing_canvas::{CanvasCell, CanvasItem, CanvasModule, CanvasPick, CanvasSel};
use super::tokens::*;
use crate::{adapter::Rig, rig};

#[component]
pub fn Routing() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let modules = canvas_modules(&rig::blocks(&profile));
    let selected = rig.selected.read().clone().map(CanvasSel::Block);
    let focus = (
        modules.first().map_or_else(|| "Input".to_string(), |m| m.name.clone()),
        modules.last().map_or_else(|| "Core".to_string(), |m| m.name.clone()),
    );
    let picking = rig.clone();
    let on_pick = move |pick: CanvasPick| match pick {
        CanvasPick::Block(id) => picking.select(Some(id)),
        // A module: its first block's controls.
        CanvasPick::Module(_, ids) => picking.select(ids.into_iter().next()),
        CanvasPick::Clear => picking.select(None),
    };
    rsx! {
        div { style: "position: relative; height: 100%; min-height: 0; background: {DESK}; overflow: hidden;",
            super::routing_canvas::RoutingCanvas { modules, selected, fold: false, fit: 0, focus, on_pick }
        }
    }
}

/// A module's blocks in up to this many rows, then on to the next column.
const MODULE_ROWS: usize = 4;

/// Which module a block of tonight's rig sits in.
fn module_of(block: &Block) -> &'static str {
    match (kind(block).as_str(), block.id.as_str()) {
        ("gate" | "comp", _) => "Input",
        ("pitch", _) | ("nam", "kilt") => "Drive",
        ("nam", _) => "Amp",
        _ => "Core",
    }
}

/// The block's processor name (`gate`, `nam`, …).
pub(super) fn kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(kind) => kind.clone(),
        BlockKind::Plugin(plugin) => plugin.name.to_lowercase(),
    }
}

/// The old `BlockType` a block is, lower case: its glyph on the canvas.
fn block_type(block: &Block) -> &'static str {
    match (kind(block).as_str(), block.id.as_str()) {
        (_, "boost") => "boost",
        ("gate", _) => "gate",
        ("comp", _) => "compressor",
        ("limiter", _) => "limiter",
        ("delay", _) => "delay",
        ("reverb", _) => "reverb",
        ("eq", _) => "eq",
        ("pitch", _) => "pitch",
        ("nam", "kilt") => "drive",
        ("nam", _) => "amp",
        _ => "utility",
    }
}

/// What picks a block's face, most particular first: a delay machine's or
/// a reverb algorithm's own (`delay:tape`), then its type's.
fn keys_of(block_type: &str, block: &Block) -> Vec<String> {
    let profile = block.params.get("profile").copied();
    match face_binding::machine(block_type, block.algorithm.as_deref(), profile) {
        Some(machine) => vec![format!("{block_type}:{machine}"), block_type.to_string()],
        None => vec![block_type.to_string()],
    }
}

/// A block's values as its face is given them, by the face's own leaves
/// (`face_binding`): what its parameters hold (a missing one is its
/// default, which the face starts at), and `on`.
fn face_params(block: &Block) -> Vec<(String, f64)> {
    let raw: Vec<(String, f64)> = block.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
    let bound = face_binding::namespace_of(&kind(block)).map(|namespace| face_binding::leaves(namespace, &raw)).unwrap_or_default();
    raw.into_iter().chain(bound).chain([("on".to_string(), if block.bypass { 0.0 } else { 1.0 })]).collect()
}

/// The playing blocks as the canvas draws them: runs of one module, in
/// chain order.
pub(super) fn canvas_modules(blocks: &[Block]) -> Vec<CanvasModule> {
    let mut runs: Vec<(&'static str, Vec<CanvasCell>)> = Vec::new();
    for b in blocks {
        let module = module_of(b);
        let t = block_type(b);
        let cell = CanvasCell {
            id: b.id.clone(),
            name: rig::block_name(b),
            sub: sub_of(b),
            kind: t.to_string(),
            colour: type_colour(t).to_string(),
            lit: !b.bypass,
            edited: false,
            empty: false,
            core: false,
            keys: keys_of(t, b),
            params: face_params(b),
            value: level_of(b),
            loose: false,
            fallback: None,
            art: None,
        };
        match runs.last_mut() {
            Some((m, cells)) if *m == module => cells.push(cell),
            _ => runs.push((module, vec![cell])),
        }
    }
    runs.into_iter()
        .map(|(name, cells)| CanvasModule {
            colour: module_colour(name).to_string(),
            label: String::new(),
            items: cells.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())).collect(),
            // The Core controls the drives and the amp (old Signal's tag).
            core: matches!(name, "Drive" | "Amp"),
            bare: name == "Input",
            name: name.to_string(),
        })
        .collect()
}

/// What a cell says under its name: a capture's file, short; the synth's
/// interval.
fn sub_of(b: &Block) -> String {
    if let Some(path) = b.state.as_deref().filter(|_| kind(b) == "nam") {
        let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return stem.split(" - ").next().unwrap_or(&stem).chars().take(18).collect();
    }
    if kind(b) == "pitch"
        && let Some(st) = b.params.get("semitones")
    {
        return format!("{st:+.0} st");
    }
    String::new()
}

/// A level block's level, as the block shows it: the boost's, in dB.
fn level_of(b: &Block) -> Option<String> {
    if b.id != "boost" {
        return None;
    }
    let db = *b.params.get("output_gain")?;
    Some(format!("{}{db:.1} dB", if db > 0.0 { "+" } else { "" }))
}

const GREY: &str = INK_2;

/// A module's colour on the grid (old `module_colour`): drives orange,
/// amps yellow; everything else grey.
fn module_colour(name: &str) -> &'static str {
    match name {
        "Drive" => "#f97316",
        "Amp" => "#eab308",
        "Modulation" => "#22d3ee",
        "Delay" => "#3b82f6",
        "Time" => "#6366f1",
        "Reverb" => "#8b5cf6",
        _ => GREY,
    }
}

/// A block type's colour (old `type_colour`, by its lower-case name).
fn type_colour(t: &str) -> &'static str {
    match t {
        "drive" | "boost" | "saturator" => "#f97316",
        "amp" | "cabinet" => "#eab308",
        "chorus" | "flanger" | "phaser" => "#22d3ee",
        "trem" | "rotary" | "vibrato" => "#34d399",
        "delay" => "#3b82f6",
        "reverb" => "#8b5cf6",
        _ => GREY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tonights_scenes_fall_into_their_modules() {
        let profile = signal_performance::worship_bass("/signal/captures");
        let chain_of = |id: &str| profile.stacks.iter().find(|s| s.id.0 == id).unwrap().patches[0].chain.lanes.iter().flat_map(|l| l.blocks.clone()).collect::<Vec<Block>>();
        let names = |blocks: Vec<Block>| canvas_modules(&blocks).into_iter().map(|m| m.name).collect::<Vec<_>>();
        assert_eq!(names(chain_of("flame")), ["Input", "Drive", "Amp", "Core"]);
        assert_eq!(names(chain_of("clean")), ["Input", "Amp", "Core"]);
    }
}
