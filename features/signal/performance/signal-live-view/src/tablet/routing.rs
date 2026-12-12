//! The routing grid — old Signal's tablet `routing.rs` `Routing` and its
//! `canvas_modules`, ported as they were: the playing patch's blocks as the
//! canvas draws them (`routing_canvas`), one coloured module per column —
//!
//!   Input        Pre Comp · Pitch · Filter · Volume Pedal (bare)
//!   Drive        Clean Boost · Drive 1 · Drive 2 · Drive 3
//!   Pre-FX       Chorus · Delay · Tremolo · Verb
//!   Amp          Amp L over Amp R, into the Amp EQ
//!   Dynamics     Gate · Post Comp · Boost · Patch Trim
//!   Motion       Tremolo · Vibrato · Rotary
//!   Modulation   Chorus · Flanger · Phaser
//!   Time         DLY 1 · DLY 2 · VERB 1 · VERB 2
//!   Master       Master EQ · Limiter
//!
//! — a tap picking a block or a module. What differs is only where the
//! blocks come from. Old Signal's rig resolved every patch onto one fixed
//! chain (old Studio's guitar `profiles.rs`), every slot always there,
//! off or empty when the patch didn't play it; the new profile's chain
//! holds only the blocks the patch plays. So the old chain is kept here as
//! [`CHAIN`], each slot filled by the patch's block with its id (the ids
//! the old-Signal importer and the worship starter give them), else by a
//! block of its kind, and drawn off (or empty: a drive slot, the second
//! amp) when the patch has none.
//!
//! Block faces and pedal art come from the frame faces' manifest
//! (`rig-faces/faces.json`, old `rig_faces`), read here as far as the grid
//! needs it. No cover art (old Signal fetched TONE3000's photographs from
//! the rig).

use dioxus::prelude::*;
use signal::{Block, BlockKind};

use super::routing_canvas::{CanvasCell, CanvasItem, CanvasModule, CanvasPick, CanvasSel};
use super::tokens::*;
use crate::{adapter::Rig, rig};

#[component]
pub fn Routing() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let applied = rig.applied.read().clone();
    let faces = use_hook(Faces::load);
    let blocks = rig::blocks(&profile);
    // A delay's machine, a reverb's algorithm: what picks its face.
    let algorithm = |b: &Block| {
        let parameter = rig.live.rig.parameters_of(b)?.into_iter().find(|p| signal::parameter_key(&p.id) == "profile")?;
        let value = b.params.get("profile").copied().unwrap_or(parameter.default);
        Some(parameter.text(value))
    };
    let live = chain(&blocks, |b| applied.get(&b.id).map(|(name, _)| name.clone()), algorithm);
    let modules = canvas_modules(&live, &faces);
    let selected = rig.selected.read().clone().map(CanvasSel::Block);
    let picking = rig.clone();
    let on_pick = move |pick: CanvasPick| match pick {
        // A slot the patch doesn't play: nothing to show.
        CanvasPick::Block(id) if id.starts_with("slot:") => picking.select(None),
        CanvasPick::Block(id) => picking.select(Some(id)),
        // A module: its first block's controls.
        CanvasPick::Module(_, ids) => picking.select(ids.into_iter().find(|id| !id.starts_with("slot:"))),
        CanvasPick::Clear => picking.select(None),
    };
    rsx! {
        div { style: "position: relative; height: 100%; min-height: 0; background: {DESK}; overflow: hidden;",
            super::routing_canvas::RoutingCanvas { modules, selected, fold: false, fit: 0, focus: ("Input".to_string(), "Master".to_string()), on_pick }
        }
    }
}

/// A block as old Signal's grid read it (old `LiveBlock`'s fields): its
/// slot's name and module, its old block type (lower case), the preset it
/// plays, what it is (a capture's file), and its values.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Live {
    id: String,
    name: String,
    module: &'static str,
    kind: &'static str,
    preset: String,
    detail: String,
    /// An amp's capture file.
    asset: String,
    /// A slot with nothing in it.
    empty: bool,
    bypassed: bool,
    params: Vec<(String, f64)>,
    /// A delay's machine or a reverb's algorithm, by name.
    algorithm: Option<String>,
}

/// One slot of old Signal's chain: its module, its name, its old block
/// type, and the ids of the new blocks that fill it.
type Slot = (&'static str, &'static str, &'static str, &'static [&'static str]);

/// Old Signal's guitar chain, in signal order (old Studio's
/// `rigs/guitar/src/profiles.rs`, the drive board, then `amp`): the Core's
/// own blocks (the gate, the post compressor, the boost, the trim) in the
/// `Core` module, as the rig resolved them.
const CHAIN: [Slot; 31] = [
    ("Input", "Pre Comp", "compressor", &["precomp"]),
    ("Input", "Pitch", "pitch", &["pitch", "synth"]),
    ("Input", "Harmonizer", "pitch", &["harmonizer"]),
    ("Input", "Filter", "filter", &["filter"]),
    ("Input", "Volume Pedal", "volume", &["volume"]),
    ("Drive", "Clean Boost", "boost", &["boost-pedal"]),
    ("Drive", "Drive 1", "drive", &["drive-1", "kilt"]),
    ("Drive", "Drive 2", "drive", &["drive-2"]),
    ("Drive", "Drive 3", "drive", &["drive-3"]),
    ("Pre", "Pre Mod", "chorus", &["premod"]),
    ("Pre", "Pre Delay", "delay", &["predelay"]),
    ("Pre", "Pre Motion", "trem", &["premotion"]),
    ("Pre", "Pre Verb", "reverb", &["spring"]),
    ("Amp", "Amp L", "amp", &["amp", "hammer"]),
    ("Amp", "Amp R", "amp", &["amp2", "amp-r"]),
    ("Core", "Gate", "gate", &["gate"]),
    ("Core", "Post Comp", "compressor", &["comp"]),
    ("Amp", AMP_EQ, "eq", &["ampeq"]),
    ("Core", "Boost", "volume", &["boost"]),
    ("Motion", "Tremolo", "trem", &["trem"]),
    ("Motion", "Vibrato", "vibrato", &["vibrato"]),
    ("Motion", "Rotary", "rotary", &["rotary"]),
    ("Modulation", "Chorus", "chorus", &["chorus"]),
    ("Modulation", "Flanger", "flanger", &["flanger"]),
    ("Modulation", "Phaser", "phaser", &["phaser"]),
    ("Core", "Patch Trim", "volume", &["trim"]),
    ("Delay", "DLY 1", "delay", &["delay"]),
    ("Delay", "DLY 2", "delay", &["delay2"]),
    ("Reverb", "VERB 1", "reverb", &["verb"]),
    ("Reverb", "VERB 2", "reverb", &["verb2"]),
    ("Master", "Master EQ", "eq", &["mastereq"]),
];

/// The chain's last slot, the limiter (apart: it carries the patch's level,
/// which the trim shows).
const LIMITER: Slot = ("Master", "Limiter", "compressor", &["limit"]);

/// The new block's processor (`gate`, `nam`, …).
fn processor(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(kind) => kind.clone(),
        BlockKind::Plugin(plugin) => plugin.name.to_lowercase(),
    }
}

/// The old block types a new block of an id no slot names can fill, by
/// its processor: a capture is a drive, the last one the amp.
fn kinds_of(block: &Block, last_capture: bool) -> &'static [&'static str] {
    match processor(block).as_str() {
        "nam" if last_capture => &["amp", "drive"],
        "nam" => &["drive", "boost", "amp"],
        "comp" => &["compressor"],
        "limiter" => &["compressor"],
        "modulation" => &["chorus", "trem", "vibrato", "flanger", "phaser"],
        "gate" => &["gate"],
        "pitch" => &["pitch"],
        "eq" => &["eq"],
        "delay" => &["delay"],
        "reverb" => &["reverb"],
        "filter" => &["filter"],
        "rotary" => &["rotary"],
        _ => &[],
    }
}

/// The patch's blocks on old Signal's chain: each slot with the block that
/// fills it, or none. `preset` names the block preset a block last had
/// applied; `algorithm` its machine.
pub(super) fn chain(blocks: &[Block], preset: impl Fn(&Block) -> Option<String>, algorithm: impl Fn(&Block) -> Option<String>) -> Vec<Live> {
    let slots: Vec<Slot> = CHAIN.iter().copied().chain([LIMITER]).collect();
    let mut filled: Vec<Option<&Block>> = vec![None; slots.len()];
    let mut loose: Vec<&Block> = Vec::new();
    // By id first, then the rest by kind into the first free slot.
    for b in blocks.iter().filter(|b| processor(b) != "cab") {
        match slots.iter().position(|s| s.3.contains(&b.id.as_str())) {
            Some(at) if filled[at].is_none() => filled[at] = Some(b),
            _ => loose.push(b),
        }
    }
    let last_capture = blocks.iter().rev().find(|b| processor(b) == "nam").map(|b| b.id.clone());
    let mut rest = Vec::new();
    for b in loose {
        let kinds = kinds_of(b, last_capture.as_deref() == Some(b.id.as_str()));
        let at = kinds.iter().find_map(|k| (0..slots.len()).find(|&i| filled[i].is_none() && slots[i].2 == *k));
        match at {
            Some(at) => filled[at] = Some(b),
            None => rest.push(b),
        }
    }
    let limiter = filled.last().copied().flatten();
    let mut out: Vec<Live> = slots
        .iter()
        .zip(&filled)
        .map(|(&(module, name, kind, _), block)| match block {
            Some(b) => live(b, module, name, kind, &preset, &algorithm, limiter),
            None => slot(module, name, kind, limiter),
        })
        .collect();
    // What no slot takes: with the dynamics, as old Signal put the Core's.
    out.extend(rest.into_iter().map(|b| live(b, "Core", "", "utility", &preset, &algorithm, limiter)));
    out
}

/// A block on its slot.
fn live(
    b: &Block,
    module: &'static str,
    name: &str,
    kind: &'static str,
    preset: &impl Fn(&Block) -> Option<String>,
    algorithm: &impl Fn(&Block) -> Option<String>,
    limiter: Option<&Block>,
) -> Live {
    let capture = b.state.as_deref().filter(|_| processor(b) == "nam").unwrap_or_default();
    let file = std::path::Path::new(capture).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // A capture's folder: the pedal or amp it is a capture of.
    let folder = std::path::Path::new(capture)
        .parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let own = rig::block_name(b);
    // What it plays: the preset last applied, else a pedal's or an amp's
    // unit (the importer names a pedal `King of Tone (Drive)`, an amp
    // `Fender Deluxe · <capture>`).
    let unit = match kind {
        "drive" | "boost" => own.split(" (").next().unwrap_or(&own).to_string(),
        "amp" => own.split(" · ").next().unwrap_or(&own).to_string(),
        _ => String::new(),
    };
    let algorithm = matches!(kind, "delay" | "reverb").then(|| algorithm(b)).flatten();
    let preset = preset(b).or_else(|| (!unit.is_empty()).then_some(unit)).or_else(|| algorithm.clone()).unwrap_or_default();
    let mut params: Vec<(String, f64)> = b.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
    if name == "Patch Trim" {
        params.push(("gain_db".into(), trim_db(limiter)));
    }
    Live {
        id: b.id.clone(),
        name: if name.is_empty() { own } else { name.to_string() },
        module,
        kind,
        preset,
        detail: if folder.is_empty() { file.chars().take(18).collect() } else { folder },
        asset: capture.to_string(),
        empty: false,
        bypassed: b.bypass,
        params,
        algorithm,
    }
}

/// A slot the patch doesn't play: off; a drive slot or the second amp
/// empty, as old Signal had them. The trim always plays, at the patch's
/// level.
fn slot(module: &'static str, name: &str, kind: &'static str, limiter: Option<&Block>) -> Live {
    let trim = name == "Patch Trim";
    Live {
        id: format!("slot:{name}"),
        name: name.to_string(),
        module,
        kind,
        preset: String::new(),
        detail: String::new(),
        asset: String::new(),
        empty: module == "Drive" || name == "Amp R",
        bypassed: !trim,
        params: if trim { vec![("gain_db".into(), trim_db(limiter))] } else { Vec::new() },
        algorithm: None,
    }
}

/// The patch's level, which old Signal's trim held and the new limiter's
/// input gain does.
fn trim_db(limiter: Option<&Block>) -> f64 {
    limiter.and_then(|l| l.params.get("in_gain").copied()).unwrap_or(0.0)
}

/// A module's blocks in up to three rows, then on to the next column: the
/// chain runs down each column and left to right.
const MODULE_ROWS: usize = 4;

/// The Core's own blocks: tagged, wherever they sit.
const CORE_BLOCKS: [&str; 4] = ["Pre Comp", "Gate", "Post Comp", "Amp EQ"];
/// The amps' EQ: in the Amp module, under the amps.
const AMP_EQ: &str = "Amp EQ";

/// The playing blocks as the canvas draws them: runs of one module, in
/// chain order. The pre effects run in a line; delays and reverbs sit
/// either side of the dry; the Amp is its two amps into two cabs, then
/// what shapes it. The Core is a tag on what it owns, not a box.
pub(super) fn canvas_modules(blocks: &[Live], faces: &Faces) -> Vec<CanvasModule> {
    let mut runs: Vec<(String, Vec<CanvasCell>)> = Vec::new();
    // Everything ahead of the drive board is the Input column.
    let mut past_input = false;
    // The amps show loaded or not; a cab is part of its amp, and the
    // patch's trim is a level, not a block to edit here.
    for b in blocks.iter().filter(|b| (!b.empty || b.module == "Amp" || b.module == "Drive") && b.kind != "cabinet") {
        let is = |names: &[&str]| names.iter().any(|n| n.eq_ignore_ascii_case(&b.name));
        // The Core's blocks: the amp EQ with the amps, the rest (the
        // compressors and the gate) dynamics of their own.
        past_input |= b.module == "Drive";
        let module = if b.name.eq_ignore_ascii_case("Master EQ") || b.name.eq_ignore_ascii_case("Limiter") {
            // The master: the patch's last EQ and the limiter.
            "Master".to_string()
        } else if !past_input {
            // What the guitar meets first, in its four slots (see
            // `input_items`), no module's.
            "Input".to_string()
        } else if matches!(b.module, "Delay" | "Reverb") {
            // The delays and the reverbs: one Time column.
            "Time".to_string()
        } else if b.name.eq_ignore_ascii_case(AMP_EQ) {
            "Amp".to_string()
        } else if b.module == "Core" || (b.name.eq_ignore_ascii_case("Boost") && b.module != "Drive") || b.name.eq_ignore_ascii_case("Patch Trim") {
            // The post-amp boost and the patch's trim (what levels the
            // patches) sit with the dynamics.
            "Dynamics".to_string()
        } else {
            b.module.to_string()
        };
        let cell = CanvasCell {
            id: b.id.clone(),
            name: if b.module == "Pre" { pre_name(b) } else { b.name.clone() },
            sub: if b.preset.is_empty() || b.preset == b.name { b.detail.clone() } else { b.preset.clone() },
            kind: b.kind.to_string(),
            colour: if b.module == "Motion" { MOTION } else { type_colour(b.kind) }.to_string(),
            lit: !b.bypassed,
            edited: false,
            empty: b.empty,
            core: is(&CORE_BLOCKS),
            // Its block face, else its unit's own (a drive's pedal).
            keys: face_keys(b),
            fallback: pedal(b, faces),
            art: None,
            value: level_of(b),
            // The trim levels the patch: under the dynamics, not theirs.
            loose: b.name.eq_ignore_ascii_case("Patch Trim"),
            params: b.params.iter().cloned().chain([("on".to_string(), if b.bypassed { 0.0 } else { 1.0 })]).collect(),
        };
        // The amp EQ joins the amps it follows, though the gate and the
        // post compressor sit between them in the chain: the amps into
        // their EQ, then the dynamics.
        // So does the patch's trim with the dynamics, though the modulation
        // sits between them.
        let levels = b.name.eq_ignore_ascii_case("Patch Trim") || b.name.eq_ignore_ascii_case("Boost");
        if (module == "Amp" || (module == "Dynamics" && levels))
            && let Some((_, cells)) = runs.iter_mut().rev().find(|(m, _)| *m == module)
        {
            cells.push(cell);
            continue;
        }
        match runs.last_mut() {
            Some((m, cells)) if *m == module => cells.push(cell),
            _ => runs.push((module, vec![cell])),
        }
    }
    runs.into_iter()
        .map(|(name, cells)| {
            let items = match name.as_str() {
                // The pre effects down one column: the grid is four rows.
                "Pre" => cells.chunks(4).map(|c| CanvasItem::Col(c.to_vec())).collect(),
                // The delays and reverbs side by side with the dry, one column.
                "Time" => cells.chunks(4).map(|c| CanvasItem::Lanes(c.iter().cloned().zip(-1..).map(|(c, l)| (l, c)).collect())).collect(),
                "Amp" => amp_items(cells),
                "Input" => input_items(cells),
                _ => cells.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())).collect(),
            };
            let name = if name == "Pre" { "Pre-FX".to_string() } else { name };
            CanvasModule {
                colour: module_colour(&name).to_string(),
                label: String::new(),
                items,
                core: matches!(name.as_str(), "Drive" | "Amp"),
                bare: name == "Input",
                name,
            }
        })
        .collect()
}

/// A pre effect by what it is, not its slot: its delay "Delay", its reverb
/// "Verb", and its mod and motion slots the effect they hold (a chorus,
/// a phaser, a tremolo…).
fn pre_name(b: &Live) -> String {
    match b.kind {
        "delay" => "Delay".into(),
        "reverb" => "Verb".into(),
        "trem" => "Tremolo".into(),
        t => {
            let mut c = t.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// The unit a block is, as its face and namespace: a drive slot's or a
/// pre effect's pedal, an amp's own amp (its block composition).
fn pedal(b: &Live, faces: &Faces) -> Option<(String, String, bool)> {
    if b.empty {
        return None;
    }
    let name = b.name.to_lowercase();
    match b.module {
        // The input stage's units: the dive bomb, the transposer, the volume
        // pedal (the octaver, the filter wear their pictures).
        _ if ["dive", "transpose", "volume pedal"].iter().any(|w| name.contains(w)) => {
            let f = faces.input.iter().find(|e| e.words.iter().any(|w| name.contains(w.as_str())))?;
            Some((f.face.clone(), f.ns.clone(), false))
        }
        // A drive slot: its pedal, by the preset's name or the capture's.
        "Drive" => Faces::pick(&faces.drives, &b.preset)
            .or_else(|| Faces::pick(&faces.drives, &b.detail))
            .or_else(|| Faces::pick(&faces.pre, &b.preset))
            .map(|f| (f.face.clone(), f.ns.clone(), false)),
        "Pre" => Faces::pick(&faces.pre, &b.preset).or_else(|| Faces::pick(&faces.pre, &b.name)).map(|f| (f.face.clone(), f.ns.clone(), false)),
        "Amp" if b.kind == "amp" => {
            let file = b.asset.rsplit(['/', '\\']).next().unwrap_or(&b.asset);
            let f = Faces::pick(&faces.amps, file).or_else(|| Faces::pick(&faces.amps, &b.preset))?;
            Some((format!("{}-block", f.face), f.ns.clone(), true))
        }
        _ => None,
    }
}

/// A level block's level, as the block shows it: the post-amp boost and
/// the patch's trim, in dB.
fn level_of(b: &Live) -> Option<String> {
    if b.kind != "volume" || b.name.eq_ignore_ascii_case("Volume Pedal") {
        return None;
    }
    let param = |n: &str| b.params.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
    // The new boost is a level on an EQ (`output_gain`), heard when on.
    let db = param("gain_db").or_else(|| param("output_gain").map(|g| if b.bypassed { 0.0 } else { g }))?;
    Some(format!("{}{db:.1} dB", if db > 0.0 { "+" } else { "" }))
}

/// What picks a block's frame face, most particular first: a delay by its
/// machine, a reverb by its algorithm, then its type.
fn face_keys(b: &Live) -> Vec<String> {
    let kind = b.kind;
    let mut keys: Vec<String> = Vec::new();
    if let Some(named) = b.algorithm.as_deref().map(str::to_lowercase) {
        keys.push(format!("{kind}:{named}"));
        // A new machine's name with an old one's word in it (`Studio
        // Plate`, `Concert Hall`): the old one's face.
        keys.extend(named.split_whitespace().map(|w| format!("{kind}:{w}")));
    }
    match b.module {
        // A drive slot by the pedal it plays (`drive:klon centaur`).
        "Drive" if !b.preset.is_empty() => keys.insert(0, format!("drive:{}", b.preset.to_lowercase())),
        // A pre effect by its kind first (`pre:chorus`).
        "Pre" => keys.insert(0, format!("pre:{kind}")),
        // The post compressor by its unit, the Distressor.
        _ if b.name.eq_ignore_ascii_case("Post Comp") => keys.insert(0, "post comp".to_string()),
        _ => {}
    }
    keys.push(kind.to_string());
    keys
}

/// The Input column's four slots: a compressor; a pitch effect (the
/// octaver, the harmonizer); an envelope filter or a wah; the volume pedal
/// when the patch plays it ahead of the drives, else the dive bomb. Each
/// the patch's block for it that is on (else off), or an empty slot — the
/// filter's wearing the Q-Tron, the last a Special for what comes later.
fn input_items(cells: Vec<CanvasCell>) -> Vec<CanvasItem> {
    let mut left = cells;
    let mut slot = |names: &[&str], kinds: &[&str], lit_only: bool, empty: (&str, &str, &[&str])| {
        let of = |c: &CanvasCell| names.iter().any(|n| c.name.eq_ignore_ascii_case(n)) || kinds.contains(&c.kind.as_str());
        // The first named that is on (in the names' order), else any of
        // its kinds on, else (unless only on will do) any off.
        let named = names.iter().find_map(|n| left.iter().position(|c| c.lit && c.name.eq_ignore_ascii_case(n)));
        let at = named.or_else(|| left.iter().position(|c| of(c) && c.lit)).or_else(|| (!lit_only).then(|| left.iter().position(of)).flatten());
        match at {
            Some(i) => left.remove(i),
            None => CanvasCell {
                id: format!("slot:{}", empty.0),
                name: empty.0.to_string(),
                sub: String::new(),
                kind: empty.1.to_string(),
                colour: GREY.to_string(),
                lit: false,
                edited: false,
                empty: empty.2.is_empty(),
                core: false,
                keys: empty.2.iter().map(|k| (*k).to_string()).collect(),
                params: vec![("on".to_string(), 0.0)],
                value: None,
                loose: false,
                fallback: None,
                art: None,
            },
        }
    };
    vec![CanvasItem::Col(vec![
        slot(&["Pre Comp"], &["compressor"], false, ("Comp", "compressor", &[])),
        slot(&["Pitch", "Harmonizer"], &["doubler"], false, ("Pitch", "pitch", &["pitch"])),
        slot(&[], &["filter", "wah"], false, ("Filter", "filter", &["filter"])),
        // Old: the volume pedal only when on (else the dive bomb's Special);
        // the new chain plays no volume pedal, so its slot shows the pedal.
        slot(&["Volume Pedal", "Dive Bomb"], &[], false, ("Special", "special", &[])),
    ])]
}

const GREY: &str = INK_2;
/// Motion (tremolo, vibrato, rotary): green, apart from the cool modulation
/// and the violet reverbs.
const MOTION: &str = "#34d399";

/// The Amp module: one column — Amp L and Amp R (each with its cab) on
/// the top two rows, into the amp EQ on the third.
fn amp_items(cells: Vec<CanvasCell>) -> Vec<CanvasItem> {
    let find = |n: &str| cells.iter().find(|c| c.name.eq_ignore_ascii_case(n)).cloned();
    let (Some(al), Some(ar)) = (find("Amp L"), find("Amp R")) else {
        return cells.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())).collect();
    };
    let amps = vec![(-1, al), (0, ar)];
    let mut items = vec![match find(AMP_EQ) {
        Some(eq) => CanvasItem::Merge(amps, (1, eq)),
        None => CanvasItem::Lanes(amps),
    }];
    let placed = ["Amp L", "Amp R", AMP_EQ];
    let rest: Vec<CanvasCell> = cells.iter().filter(|c| !placed.iter().any(|n| c.name.eq_ignore_ascii_case(n))).cloned().collect();
    items.extend(rest.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())));
    items
}

/// A module's colour on the grid: drives orange, amps yellow, modulation
/// cyan, delays blue, reverbs violet; everything else grey.
fn module_colour(name: &str) -> &'static str {
    match name {
        "Drive" => "#f97316",
        "Amp" => "#eab308",
        "Modulation" => "#22d3ee",
        "Motion" => MOTION,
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
        "trem" | "rotary" | "vibrato" => MOTION,
        "delay" => "#3b82f6",
        "reverb" => "#8b5cf6",
        _ => GREY,
    }
}

/// One face in the manifest, as the grid picks it (old `rig_faces::FaceEntry`'s
/// `face`, `ns` and `words`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FaceEntry {
    face: String,
    ns: String,
    words: Vec<String>,
}

/// The units the grid draws a block as when no block face matches it
/// (old `rig_faces::Faces`, the lists it read): the drive pedals, the
/// pre effects' pedals, the input stage's units and the amps.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Faces {
    drives: Vec<FaceEntry>,
    pre: Vec<FaceEntry>,
    input: Vec<FaceEntry>,
    amps: Vec<FaceEntry>,
}

impl Faces {
    /// The manifest, read once per mount (none: no faces).
    fn load() -> Faces {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = super::faces_dir().join("rig-faces").join("faces.json");
            std::fs::read_to_string(path).map(|t| Faces::parse(&t)).unwrap_or_default()
        }
        #[cfg(target_arch = "wasm32")]
        Faces::default()
    }

    fn parse(text: &str) -> Faces {
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else {
            return Faces::default();
        };
        let list = |key: &str| -> Vec<FaceEntry> {
            doc.get(key)
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|e| {
                            Some(FaceEntry {
                                face: e.get("face")?.as_str()?.trim_start_matches("rig-faces/").to_string(),
                                ns: e.get("ns")?.as_str()?.to_string(),
                                words: e.get("match")?.as_array()?.iter().filter_map(|w| w.as_str().map(str::to_lowercase)).collect(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Faces { drives: list("drives"), pre: list("pre"), input: list("input"), amps: list("amps") }
    }

    /// The first entry one of whose words `name` has (`a+b` needs every word).
    fn pick<'a>(list: &'a [FaceEntry], name: &str) -> Option<&'a FaceEntry> {
        let name = name.to_lowercase();
        if name.is_empty() {
            return None;
        }
        list.iter().find(|e| e.words.iter().any(|w| w.split('+').all(|part| name.contains(part.trim()))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(modules: &[CanvasModule]) -> Vec<String> {
        modules.iter().map(|m| m.name.clone()).collect()
    }

    fn cells(m: &CanvasModule) -> Vec<CanvasCell> {
        m.items
            .iter()
            .flat_map(|i| match i {
                CanvasItem::Col(c) => c.clone(),
                CanvasItem::Lanes(c) => c.iter().map(|(_, c)| c.clone()).collect(),
                CanvasItem::Merge(c, into) => c.iter().chain([into]).map(|(_, c)| c.clone()).collect(),
            })
            .collect()
    }

    fn grid(blocks: &[Block]) -> Vec<CanvasModule> {
        canvas_modules(&chain(blocks, |_| None, |_| None), &Faces::default())
    }

    const COLUMNS: [&str; 9] = ["Input", "Drive", "Pre-FX", "Amp", "Dynamics", "Motion", "Modulation", "Time", "Master"];

    #[test]
    fn every_column_of_old_signal_is_there_whatever_the_patch_plays() {
        assert_eq!(names(&grid(&[])), COLUMNS);
        let profile = signal_performance::worship_bass("/signal/captures");
        let chain_of = |id: &str| profile.stacks.iter().find(|s| s.id.0 == id).unwrap().patches[0].chain.lanes.iter().flat_map(|l| l.blocks.clone()).collect::<Vec<Block>>();
        assert_eq!(names(&grid(&chain_of("flame"))), COLUMNS);
    }

    #[test]
    fn each_column_holds_old_signals_slots() {
        let modules = grid(&[]);
        let slot_names = |m: &str| cells(modules.iter().find(|x| x.name == m).unwrap()).into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(slot_names("Drive"), ["Clean Boost", "Drive 1", "Drive 2", "Drive 3"]);
        assert_eq!(slot_names("Pre-FX"), ["Chorus", "Delay", "Tremolo", "Verb"]);
        assert_eq!(slot_names("Amp"), ["Amp L", "Amp R", "Amp EQ"]);
        assert_eq!(slot_names("Dynamics"), ["Gate", "Post Comp", "Boost", "Patch Trim"]);
        assert_eq!(slot_names("Motion"), ["Tremolo", "Vibrato", "Rotary"]);
        assert_eq!(slot_names("Modulation"), ["Chorus", "Flanger", "Phaser"]);
        assert_eq!(slot_names("Time"), ["DLY 1", "DLY 2", "VERB 1", "VERB 2"]);
        assert_eq!(slot_names("Master"), ["Master EQ", "Limiter"]);
        assert_eq!(slot_names("Input").len(), 4);
        // The amps in parallel into their EQ.
        let amp = modules.iter().find(|m| m.name == "Amp").unwrap();
        assert!(matches!(&amp.items[0], CanvasItem::Merge(lanes, _) if lanes.len() == 2));
    }

    #[test]
    fn a_played_block_lights_its_slot_and_an_unplayed_one_is_off() {
        let mut drive = Block::signal("drive-1", "nam");
        drive.name = "King of Tone (Drive)".into();
        drive.state = Some("/c/King of Tone/kot.nam".into());
        let mut chorus = Block::signal("chorus", "modulation");
        chorus.bypass = true;
        let modules = grid(&[drive, chorus]);
        let all: Vec<CanvasCell> = modules.iter().flat_map(cells).collect();
        let cell = |id: &str| all.iter().find(|c| c.id == id).unwrap().clone();
        assert!(cell("drive-1").lit);
        assert_eq!(cell("drive-1").sub, "King of Tone");
        assert_eq!(cell("drive-1").keys[0], "drive:king of tone");
        assert!(!cell("chorus").lit);
        assert!(!cell("slot:Rotary").lit);
        assert!(cell("slot:Drive 3").empty);
        assert!(cell("slot:Amp R").empty);
    }

    #[test]
    fn the_manifest_names_the_pedals() {
        let faces = Faces::parse(r#"{"drives":[{"face":"15-drive-king-of-tone","ns":"kot","match":["king of tone"]}],"amps":[{"face":"24-amp-deluxe","ns":"deluxe","match":["deluxe"]}]}"#);
        let mut drive = Block::signal("drive-1", "nam");
        drive.name = "King of Tone (Drive)".into();
        let mut amp = Block::signal("amp", "nam");
        amp.name = "Fender Deluxe · DRRI".into();
        amp.state = Some("/c/Fender Deluxe/DRRI.nam".into());
        let live = chain(&[drive, amp], |_| None, |_| None);
        let of = |id: &str| pedal(live.iter().find(|l| l.id == id).unwrap(), &faces);
        assert_eq!(of("drive-1"), Some(("15-drive-king-of-tone".into(), "kot".into(), false)));
        assert_eq!(of("amp"), Some(("24-amp-deluxe-block".into(), "deluxe".into(), true)));
    }
}

/// A block's kind, lower case: its Signal kind, or its plug-in's name (what
/// the FX row's editor is picked by).
pub(super) fn kind(block: &signal::Block) -> String {
    match &block.kind {
        signal::BlockKind::Signal(kind) => kind.clone(),
        signal::BlockKind::Plugin(plugin) => plugin.name.to_lowercase(),
    }
}
