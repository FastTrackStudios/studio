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
use signal_performance::Profile;
use signal_performance::blocks::BlockEdit;
use signal_performance::layout::{Module, Slot};

use super::routing_canvas::{CanvasCell, CanvasItem, CanvasModule, CanvasPick, CanvasSel};
use super::tokens::*;
use crate::{adapter::Rig, rig};

#[component]
pub fn Routing() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let applied = rig.applied_here();
    let faces = use_faces();
    let blocks = rig::blocks(&profile);
    // A delay's machine, a reverb's algorithm: what picks its face.
    let algorithm = |b: &Block| {
        let parameter = rig
            .live
            .rig
            .parameters_of(b)?
            .into_iter()
            .find(|p| signal::parameter_key(&p.id) == "profile")?;
        let value = b.params.get("profile").copied().unwrap_or(parameter.default);
        Some(parameter.text(value))
    };
    let layout = layout_of(&profile);
    let mut placed = place(&layout, &blocks, |b| applied.get(&b.id).map(|(name, _)| name.clone()), algorithm);
    let missing = super::use_missing(&rig);
    for cell in placed.iter_mut().flat_map(|(_, cells)| cells) {
        cell.missing = missing
            .read()
            .iter()
            .find(|each| each.block == cell.id)
            .map(crate::rig::Missing::says_short);
    }
    let modules = canvas_modules(placed, &faces);
    let grid: Vec<(String, Vec<String>)> = modules.iter().map(|module| (module.name.clone(), module.ids())).collect();
    let selected = rig.selected.read().clone().map(CanvasSel::Block);
    let picking = rig.clone();
    let host = signal_widgets::PopupHost::try_use();
    let mut ground = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let on_pick = move |pick: CanvasPick| match pick {
        // A slot nothing fills: filled.
        CanvasPick::Block(id) if id.starts_with("slot:") => match slot_of(&layout, &id) {
            Some((module, slot)) => picking.fill_slot(module, slot),
            None => picking.select(None),
        },
        CanvasPick::Block(id) => picking.select(Some(id)),
        // A module: its first block's controls.
        CanvasPick::Module(_, ids) => picking.select(ids.into_iter().find(|id| !id.starts_with("slot:"))),
        CanvasPick::Menu(id, (x, y)) => {
            picking.select(Some(id.clone()));
            let (rig, ground) = (picking.clone(), ground.peek().clone());
            spawn(async move {
                let Some(ground) = ground else { return };
                if let Ok(rect) = ground.get_client_rect().await {
                    super::block_menu::open(&rig, host, &id, rect.min_x() + x, rect.min_y() + y);
                }
            });
        }
        CanvasPick::ModuleMenu(name, ids, (x, y)) => {
            let module = layout.iter().find(|module| module.name == name).cloned();
            let (rig, ground) = (picking.clone(), ground.peek().clone());
            spawn(async move {
                let Some(ground) = ground else { return };
                if let Ok(rect) = ground.get_client_rect().await {
                    super::module_menu::open(&rig, host, &name, ids, module, (rect.min_x() + x, rect.min_y() + y));
                }
            });
        }
        CanvasPick::Move(block, onto, module) => {
            let onto = if onto.starts_with("slot:") {
                let profile = picking.profile.peek();
                let lanes = &profile.playing_patch().chain.lanes;
                let lane = lanes.iter().find(|lane| lane.blocks.iter().any(|each| each.id == block));
                let ids: Vec<&str> = lane.iter().flat_map(|lane| &lane.blocks).map(|each| each.id.as_str()).collect();
                into_empty(&grid, &ids, &block, module.as_deref().unwrap_or_default())
            } else {
                Some(onto)
            };
            if let Some(onto) = onto {
                picking.edit_blocks(BlockEdit::Drop { block, onto, module });
            }
        }
        CanvasPick::Clear => picking.select(None),
    };
    rsx! {
        div { onmounted: move |e: MountedEvent| ground.set(Some(e.data())), style: "position: relative; height: 100%; min-height: 0; background: {DESK}; overflow: hidden;",
            super::routing_canvas::RoutingCanvas { modules, selected, fold: false, fit: 0, focus: ("Input".to_string(), "Master".to_string()), on_pick }
        }
    }
}

/// A block as old Signal's grid read it (old `LiveBlock`'s fields): its
/// slot's name and module, its kind of block (lower case), the preset it
/// plays, what it is (a capture's file), and its values.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Live {
    id: String,
    name: String,
    module: String,
    kind: String,
    preset: String,
    detail: String,
    /// An amp's capture file.
    asset: String,
    /// A slot with nothing in it.
    empty: bool,
    /// Its file isn't on this machine: it plays without it.
    missing: Option<&'static str>,
    bypassed: bool,
    params: Vec<(String, f64)>,
    /// A delay's machine or a reverb's algorithm, by name.
    algorithm: Option<String>,
}

/// The new block's processor (`gate`, `nam`, …).
fn processor(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(kind) => kind.clone(),
        BlockKind::Plugin(plugin) => plugin.name.to_lowercase(),
    }
}

/// The kinds of slot a block that no slot names by id can fill, by its
/// processor: a capture is a drive, the last one the amp.
fn kinds_of(block: &Block, last_capture: bool) -> &'static [&'static str] {
    match processor(block).as_str() {
        "nam" if last_capture => &["amp", "drive"],
        "nam" => &["drive", "boost", "amp"],
        "comp" => &["compressor"],
        "limiter" => &["limiter", "compressor"],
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

/// The module a block no slot takes joins: the dynamics, as old Signal
/// put the Core's (else the last).
const LOOSE: &str = "Dynamics";

/// The profile's layout, else old Signal's guitar rig.
fn layout_of(profile: &Profile) -> Vec<Module> {
    if profile.layout.is_empty() {
        signal_performance::layout::guitar()
    } else {
        profile.layout.clone()
    }
}

/// A place in a module, as Build lists it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Place {
    pub name: String,
    pub holds: Holds,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Holds {
    Block {
        id: String,
        on: bool,
    },
    /// Nothing: tapped, it's filled. None: nothing can be put there (the
    /// patch's trim).
    Nothing(Option<Slot>),
}

/// The playing patch's blocks and the slots nothing fills, each in the
/// module the grid draws it in.
pub(super) fn places(profile: &Profile) -> Vec<(Module, Vec<Place>)> {
    let layout = layout_of(profile);
    place(&layout, &rig::blocks(profile), |_| None, |_| None)
        .into_iter()
        .map(|(module, cells)| {
            let places = cells.into_iter().map(|cell| Place {
                holds: if cell.id.starts_with("slot:") {
                    Holds::Nothing(slot_of(&layout, &cell.id).map(|(_, slot)| slot.clone()))
                } else {
                    Holds::Block {
                        on: !cell.bypassed,
                        id: cell.id,
                    }
                },
                name: cell.name,
            });
            (module, places.collect())
        })
        .collect()
}

/// The block one filling `slot` of `module` goes after in the chain, so it
/// sounds where it's drawn: the one before it in its module, else what the
/// one after it there follows, else the last of the module before with any.
/// A block the grid doesn't draw (a cab) stays with the one it follows.
/// None: first. A slot that isn't empty, or there: where a guitar rig has
/// block `id`.
pub(crate) fn slot_after(profile: &Profile, module: &str, slot: &Slot, id: &str) -> Option<String> {
    let placed = places(profile);
    let chain = rig::blocks(profile);
    let drawn = |id: &str| {
        placed
            .iter()
            .flat_map(|(_, places)| places)
            .any(|each| matches!(&each.holds, Holds::Block { id: held, .. } if held == id))
    };
    let at = |place: &Place| match &place.holds {
        Holds::Block { id, .. } => chain.iter().position(|block| &block.id == id),
        Holds::Nothing(_) => None,
    };
    let gap_in = |cells: &[Place]| cells.iter().position(|each| each.name == slot.name && at(each).is_none());
    let found = placed
        .iter()
        .enumerate()
        .filter(|(_, (each, _))| each.name == module)
        .find_map(|(here, (_, cells))| Some((here, cells, gap_in(cells)?)));
    let Some((here, cells, gap)) = found else {
        return signal_performance::blocks::comes_after(&profile.playing_patch().chain, id);
    };
    let before = cells[..gap].iter().rev().find_map(at);
    let next = || cells[gap..].iter().find_map(at);
    let left = || placed[..here].iter().rev().find_map(|(_, cells)| cells.iter().filter_map(at).max());
    let mut after = match (before, next()) {
        (Some(before), _) => before,
        (None, Some(next)) => return chain.get(next.checked_sub(1)?).map(|block| block.id.clone()),
        (None, None) => left()?,
    };
    while chain.get(after + 1).is_some_and(|block| !drawn(&block.id)) {
        after += 1;
    }
    Some(chain[after].id.clone())
}

/// The module block `id` of the playing patch is drawn in: the one it was
/// put in, else its slot's. None: it isn't on the grid (a cab).
pub(super) fn drawn_in(profile: &Profile, id: &str) -> Option<String> {
    places(profile)
        .into_iter()
        .find(|(_, places)| {
            places
                .iter()
                .any(|each| matches!(&each.holds, Holds::Block { id: held, .. } if held == id))
        })
        .map(|(module, _)| module.name)
}

/// The patch's blocks on the profile's layout, module by module: each slot
/// with the block that fills it — the first of its ids the patch has (one
/// on before one off), else a block of its kind no slot names — or off,
/// or empty when it's an open slot. A block put into a module by hand is in
/// that one, whatever its kind. `preset` names the block preset a
/// block last had applied; `algorithm` its machine.
pub(super) fn place(
    layout: &[Module],
    blocks: &[Block],
    preset: impl Fn(&Block) -> Option<String>,
    algorithm: impl Fn(&Block) -> Option<String>,
) -> Vec<(Module, Vec<Live>)> {
    let blocks: Vec<&Block> = blocks.iter().filter(|b| processor(b) != "cab").collect();
    let slots: Vec<(usize, &Slot)> = layout
        .iter()
        .enumerate()
        .flat_map(|(m, module)| module.slots.iter().map(move |s| (m, s)))
        .collect();
    let mut filled: Vec<Option<&Block>> = vec![None; slots.len()];
    let mut taken = vec![false; blocks.len()];
    let homes: Vec<Option<usize>> = blocks
        .iter()
        .map(|b| layout.iter().position(|m| b.module.as_ref() == Some(&m.name)))
        .collect();
    let fits = |block: usize, module: usize| homes[block].is_none_or(|home| home == module);
    // By id: a slot's ids in order, one on before one off.
    for (at, (m, slot)) in slots.iter().enumerate() {
        let mine = |b: &&Block| slot.blocks.contains(&b.id);
        let pick = slot
            .blocks
            .iter()
            .find_map(|id| blocks.iter().position(|b| &b.id == id && !b.bypass))
            .or_else(|| slot.blocks.iter().find_map(|id| blocks.iter().position(|b| &b.id == id)))
            .filter(|&i| !taken[i] && fits(i, *m) && mine(&blocks[i]));
        if let Some(i) = pick {
            taken[i] = true;
            filled[at] = Some(blocks[i]);
        }
    }
    // The rest by kind, into the first free slot of it.
    let last_capture = blocks.iter().rev().find(|b| processor(b) == "nam").map(|b| b.id.clone());
    let mut loose = Vec::new();
    for (i, b) in blocks.iter().enumerate().filter(|(i, _)| !taken[*i]) {
        let kinds = kinds_of(b, last_capture.as_deref() == Some(b.id.as_str()));
        let free = kinds
            .iter()
            .find_map(|k| (0..slots.len()).find(|&s| filled[s].is_none() && fits(i, slots[s].0) && slots[s].1.kind == *k));
        match free {
            Some(s) => filled[s] = Some(blocks[i]),
            None => loose.push((*b, homes[i], kinds.first().copied().unwrap_or("utility"))),
        }
    }
    let limiter = blocks.iter().copied().find(|b| processor(b) == "limiter");
    let mut out: Vec<(Module, Vec<Live>)> = layout.iter().map(|m| (m.clone(), Vec::new())).collect();
    for ((m, slot), block) in slots.iter().zip(&filled) {
        let module = &layout[*m].name;
        let live = match block {
            Some(b) => live(b, module, &slot.name, &slot.kind, &preset, &algorithm, limiter),
            None => self::slot(module, slot, limiter),
        };
        out[*m].1.push(live);
    }
    let home = layout
        .iter()
        .position(|m| m.name == LOOSE)
        .unwrap_or(layout.len().saturating_sub(1));
    for (b, put, kind) in loose {
        // One of a kind no slot here takes, put here: drawn as its own kind.
        let kind = if put.is_some() { kind } else { "utility" };
        if let Some((module, cells)) = out.get_mut(put.unwrap_or(home)) {
            cells.push(live(b, &module.name, "", kind, &preset, &algorithm, limiter));
        }
    }
    for (_, cells) in &mut out {
        in_chain_order(cells, &blocks);
    }
    out
}

/// A module's `cells` that a block fills, in the order the sound meets
/// those blocks (a drive moved before another is drawn before it); the
/// slots nothing plays stay where they are.
fn in_chain_order(cells: &mut [Live], blocks: &[&Block]) {
    let place = |cell: &Live| blocks.iter().position(|block| block.id == cell.id);
    let filled: Vec<usize> = (0..cells.len()).filter(|&at| place(&cells[at]).is_some()).collect();
    let mut played: Vec<Live> = filled.iter().map(|&at| cells[at].clone()).collect();
    played.sort_by_key(|cell| place(cell));
    for (at, cell) in filled.into_iter().zip(played) {
        cells[at] = cell;
    }
}

/// A block on its slot.
fn live(
    b: &Block,
    module: &str,
    name: &str,
    kind: &str,
    preset: &impl Fn(&Block) -> Option<String>,
    algorithm: &impl Fn(&Block) -> Option<String>,
    limiter: Option<&Block>,
) -> Live {
    let capture = b.state.as_deref().filter(|_| processor(b) == "nam").unwrap_or_default();
    let file = std::path::Path::new(capture)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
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
    let preset = preset(b)
        .or_else(|| (!unit.is_empty()).then_some(unit))
        .or_else(|| algorithm.clone())
        .unwrap_or_default();
    let mut params: Vec<(String, f64)> = b.params.iter().map(|(k, v)| (k.clone(), *v)).collect();
    if name == "Patch Trim" {
        params.push(("gain_db".into(), trim_db(limiter)));
    }
    Live {
        id: b.id.clone(),
        name: if name.is_empty() { own } else { name.to_string() },
        module: module.to_string(),
        kind: kind.to_string(),
        preset,
        detail: if folder.is_empty() {
            file.chars().take(18).collect()
        } else {
            folder
        },
        asset: capture.to_string(),
        empty: false,
        missing: None,
        bypassed: b.bypass,
        params,
        algorithm,
    }
}

/// A slot nothing fills, on the grid (names repeat between modules).
fn slot_id(module: &str, slot: &Slot) -> String {
    format!("slot:{module}/{}", slot.name)
}

fn slot_of<'a>(layout: &'a [Module], id: &str) -> Option<(&'a str, &'a Slot)> {
    layout.iter().find_map(|module| {
        let named = |slot: &&Slot| slot.name != "Patch Trim" && slot_id(&module.name, slot) == id;
        Some((module.name.as_str(), module.slots.iter().find(named)?))
    })
}

/// The block of `lane` whose place `block` takes when it's put into module
/// `into` on a slot nothing fills: it sounds after everything the `grid`
/// draws up to that module, and before the rest.
fn into_empty(grid: &[(String, Vec<String>)], lane: &[&str], block: &str, into: &str) -> Option<String> {
    let from = lane.iter().position(|id| *id == block)?;
    let module = grid.iter().position(|(name, _)| name == into)?;
    let before = |id: &str| id != block && grid[..=module].iter().any(|(_, ids)| ids.iter().any(|each| each == id));
    let to = match lane.iter().rposition(|id| before(id)) {
        Some(last) if from < last => last,
        Some(last) => last + 1,
        None => 0,
    };
    Some(lane[to].to_owned())
}

/// A slot the patch doesn't play: off, or empty when it's an open one (a
/// pedal slot, the second amp). The trim always plays, at the patch's
/// level.
fn slot(module: &str, slot: &Slot, limiter: Option<&Block>) -> Live {
    let trim = slot.name == "Patch Trim";
    Live {
        id: slot_id(module, slot),
        name: slot.name.clone(),
        module: module.to_string(),
        kind: slot.kind.clone(),
        preset: String::new(),
        detail: String::new(),
        asset: String::new(),
        empty: slot.open,
        missing: None,
        bypassed: !trim,
        params: if trim {
            vec![("gain_db".into(), trim_db(limiter))]
        } else {
            Vec::new()
        },
        algorithm: None,
    }
}

/// The patch's level, which old Signal's trim held and the new limiter's
/// input gain does.
fn trim_db(limiter: Option<&Block>) -> f64 {
    limiter.and_then(|l| l.params.get("in_gain").copied()).unwrap_or(0.0)
}

/// A module's blocks in up to four rows, then on to the next column: the
/// chain runs down each column and left to right.
const MODULE_ROWS: usize = 4;

/// The Core's own blocks: tagged, wherever they sit.
const CORE_BLOCKS: [&str; 4] = ["Pre Comp", "Gate", "Post Comp", "Amp EQ"];
/// The amps' EQ: in the Amp module, under the amps.
const AMP_EQ: &str = "Amp EQ";

/// The layout's modules as the canvas draws them (old `canvas_modules`):
/// the pre effects and the rest down their columns; delays and reverbs
/// side by side with the dry; the Amp its two amps into their EQ. The Core
/// is a tag on what it owns, not a box.
/// The faces' manifest: natively read from the faces' folder once per
/// mount; in a browser fetched from beside the page (none until it is here).
#[cfg(not(target_arch = "wasm32"))]
fn use_faces() -> Faces {
    use_hook(Faces::load)
}
#[cfg(target_arch = "wasm32")]
fn use_faces() -> Faces {
    let fetched = use_resource(|| super::web_face::fetched(format!("{}faces.json", super::web_face::FACES)));
    let faces = use_memo(move || fetched.read().clone().flatten().map(|text| Faces::parse(&text)).unwrap_or_default());
    faces.read().clone()
}

pub(super) fn canvas_modules(placed: Vec<(Module, Vec<Live>)>, faces: &Faces) -> Vec<CanvasModule> {
    placed
        .into_iter()
        .map(|(module, blocks)| {
            let cells: Vec<CanvasCell> = blocks.iter().map(|b| cell(b, faces)).collect();
            let items = match module.name.as_str() {
                "Time" => cells
                    .chunks(4)
                    .map(|c| CanvasItem::Lanes(c.iter().cloned().zip(-1..).map(|(c, l)| (l, c)).collect()))
                    .collect(),
                "Amp" => amp_items(cells),
                _ => cells.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())).collect(),
            };
            CanvasModule {
                colour: module.colour.clone(),
                label: String::new(),
                items,
                // The Core controls the drives and the amps (old Signal's tag).
                core: matches!(module.name.as_str(), "Drive" | "Amp"),
                bare: module.bare,
                name: module.name,
            }
        })
        .collect()
}

/// One block's cell.
fn cell(b: &Live, faces: &Faces) -> CanvasCell {
    CanvasCell {
        id: b.id.clone(),
        name: b.name.clone(),
        sub: if b.preset.is_empty() || b.preset == b.name {
            b.detail.clone()
        } else {
            b.preset.clone()
        },
        kind: b.kind.clone(),
        colour: if b.module == "Motion" { MOTION } else { type_colour(&b.kind) }.to_string(),
        lit: !b.bypassed,
        edited: false,
        empty: b.empty,
        missing: b.missing,
        core: CORE_BLOCKS.iter().any(|n| n.eq_ignore_ascii_case(&b.name)),
        // Its block face, else its unit's own (a drive's pedal).
        keys: face_keys(b),
        fallback: pedal(b, faces),
        art: None,
        value: level_of(b),
        // The trim levels the patch: under the dynamics, not theirs.
        loose: b.name.eq_ignore_ascii_case("Patch Trim"),
        params: b
            .params
            .iter()
            .cloned()
            .chain([("on".to_string(), if b.bypassed { 0.0 } else { 1.0 })])
            .collect(),
    }
}

/// The unit a block is, as its face and namespace: a drive slot's or a
/// pre effect's pedal, an amp's own amp (its block composition).
fn pedal(b: &Live, faces: &Faces) -> Option<(String, String, bool)> {
    if b.empty {
        return None;
    }
    let name = b.name.to_lowercase();
    match b.module.as_str() {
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
        "Pre-FX" => Faces::pick(&faces.pre, &b.preset)
            .or_else(|| Faces::pick(&faces.pre, &b.name))
            .map(|f| (f.face.clone(), f.ns.clone(), false)),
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
    let kind = b.kind.as_str();
    let mut keys: Vec<String> = Vec::new();
    if let Some(named) = b.algorithm.as_deref().map(str::to_lowercase) {
        keys.push(format!("{kind}:{named}"));
        // A new machine's name with an old one's word in it (`Studio
        // Plate`, `Concert Hall`): the old one's face.
        keys.extend(named.split_whitespace().map(|w| format!("{kind}:{w}")));
    }
    match b.module.as_str() {
        // A drive slot by the pedal it plays (`drive:klon centaur`).
        "Drive" if !b.preset.is_empty() => keys.insert(0, format!("drive:{}", b.preset.to_lowercase())),
        // A pre effect by its kind first (`pre:chorus`).
        "Pre-FX" => keys.insert(0, format!("pre:{kind}")),
        // The post compressor by its unit, the Distressor.
        _ if b.name.eq_ignore_ascii_case("Post Comp") => keys.insert(0, "post comp".to_string()),
        _ => {}
    }
    keys.push(kind.to_string());
    keys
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
    let rest: Vec<CanvasCell> = cells
        .iter()
        .filter(|c| !placed.iter().any(|n| c.name.eq_ignore_ascii_case(n)))
        .cloned()
        .collect();
    items.extend(rest.chunks(MODULE_ROWS).map(|c| CanvasItem::Col(c.to_vec())));
    items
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
    #[cfg(not(target_arch = "wasm32"))]
    fn load() -> Faces {
        let path = super::faces_dir().join("rig-faces").join("faces.json");
        std::fs::read_to_string(path).map(|t| Faces::parse(&t)).unwrap_or_default()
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
                                words: e
                                    .get("match")?
                                    .as_array()?
                                    .iter()
                                    .filter_map(|w| w.as_str().map(str::to_lowercase))
                                    .collect(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Faces {
            drives: list("drives"),
            pre: list("pre"),
            input: list("input"),
            amps: list("amps"),
        }
    }

    /// The first entry one of whose words `name` has (`a+b` needs every word).
    fn pick<'a>(list: &'a [FaceEntry], name: &str) -> Option<&'a FaceEntry> {
        let name = name.to_lowercase();
        if name.is_empty() {
            return None;
        }
        list.iter()
            .find(|e| e.words.iter().any(|w| w.split('+').all(|part| name.contains(part.trim()))))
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
        canvas_modules(
            place(&signal_performance::layout::guitar(), blocks, |_| None, |_| None),
            &Faces::default(),
        )
    }

    const COLUMNS: [&str; 9] = [
        "Input",
        "Drive",
        "Pre-FX",
        "Amp",
        "Dynamics",
        "Motion",
        "Modulation",
        "Time",
        "Master",
    ];

    #[test]
    fn every_column_of_old_signal_is_there_whatever_the_patch_plays() {
        assert_eq!(names(&grid(&[])), COLUMNS);
        let profile = signal_performance::worship_bass("/signal/captures");
        let chain_of = |id: &str| {
            profile.stacks.iter().find(|s| s.id.0 == id).unwrap().patches[0]
                .chain
                .lanes
                .iter()
                .flat_map(|l| l.blocks.clone())
                .collect::<Vec<Block>>()
        };
        assert_eq!(names(&grid(&chain_of("flame"))), COLUMNS);
    }

    #[test]
    fn each_column_holds_old_signals_slots() {
        let modules = grid(&[]);
        let slot_names = |m: &str| {
            cells(modules.iter().find(|x| x.name == m).unwrap())
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(slot_names("Drive"), ["Clean Boost", "Drive 1", "Drive 2", "Drive 3"]);
        assert_eq!(slot_names("Pre-FX"), ["Chorus", "Delay", "Tremolo", "Verb"]);
        assert_eq!(slot_names("Amp"), ["Amp L", "Amp R", "Amp EQ"]);
        assert_eq!(slot_names("Dynamics"), ["Gate", "Post Comp", "Boost", "Patch Trim"]);
        assert_eq!(slot_names("Motion"), ["Tremolo", "Vibrato", "Rotary"]);
        assert_eq!(slot_names("Modulation"), ["Chorus", "Flanger", "Phaser"]);
        assert_eq!(slot_names("Time"), ["DLY 1", "DLY 2", "VERB 1", "VERB 2"]);
        assert_eq!(slot_names("Master"), ["Master EQ", "Limiter"]);
        assert_eq!(slot_names("Input"), ["Pre Comp", "Pitch", "Filter", "Volume Pedal"]);
        assert!(modules[0].bare);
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
        assert!(!cell("slot:Motion/Rotary").lit);
        assert!(cell("slot:Drive/Drive 3").empty);
        assert!(cell("slot:Amp/Amp R").empty);
    }

    #[test]
    fn a_modules_blocks_are_drawn_in_the_order_they_sound() {
        let layout = signal_performance::layout::guitar();
        let drives = |ids: [&str; 2]| -> Vec<String> {
            let blocks = ids.map(|id| Block::signal(id, "saturation"));
            let placed = place(&layout, &blocks, |_| None, |_| None);
            placed
                .into_iter()
                .find(|(module, _)| module.name == "Drive")
                .expect("the drives")
                .1
                .into_iter()
                .map(|cell| cell.id)
                .collect()
        };
        assert_eq!(
            drives(["drive-1", "drive-3"]),
            ["slot:Drive/Clean Boost", "drive-1", "slot:Drive/Drive 2", "drive-3"]
        );
        assert_eq!(
            drives(["drive-3", "drive-1"]),
            ["slot:Drive/Clean Boost", "drive-3", "slot:Drive/Drive 2", "drive-1"],
            "the other way round"
        );
    }

    #[test]
    fn a_block_put_into_a_module_is_drawn_there_whatever_its_kind() {
        let blocks = ["drive-1", "delay", "drive-2"].map(|id| {
            let mut block = Block::signal(id, if id == "delay" { "delay" } else { "saturation" });
            block.module = (id == "delay").then(|| "Drive".into());
            block
        });
        let modules = grid(&blocks);
        let of = |name: &str| {
            cells(modules.iter().find(|module| module.name == name).expect("the module"))
                .into_iter()
                .map(|cell| cell.id)
        };
        let played: Vec<String> = of("Drive").filter(|id| !id.starts_with("slot:")).collect();
        assert_eq!(played, ["drive-1", "delay", "drive-2"], "where it sounds");
        assert!(of("Time").all(|id| id.starts_with("slot:")));
    }

    /// A second drive, and a reverb among the drives: Build lists what's in a
    /// module by hand, not only what its slots name.
    #[test]
    fn build_lists_every_block_the_grid_draws() {
        use signal_performance::blocks::edit_blocks;
        let mut profile = signal_performance::worship_guitar("/made/up/captures");
        let chain = &mut profile.playing_patch_mut().expect("a patch").chain;
        for block in ["amp", "verb"] {
            edit_blocks(chain, BlockEdit::Stack { block: block.into() }).expect("another");
        }
        let listed: Vec<String> = places(&profile)
            .into_iter()
            .flat_map(|(_, places)| places)
            .filter_map(|each| match each.holds {
                Holds::Block { id, .. } => Some(id),
                Holds::Nothing(_) => None,
            })
            .collect();
        for block in rig::blocks(&profile).iter().filter(|block| processor(block) != "cab") {
            assert_eq!(listed.iter().filter(|id| **id == block.id).count(), 1, "{} in {listed:?}", block.id);
        }
    }

    /// Each slot nothing fills, tapped once a reverb is among the drives: the
    /// new block is drawn in that slot's module, whatever it sounds after.
    #[test]
    fn a_slot_filled_is_in_its_own_module_whatever_was_moved() {
        use signal_performance::blocks::{comes_after, edit_blocks, starting};
        let mut profile = signal_performance::worship_guitar("/made/up/captures");
        let moved = BlockEdit::Drop {
            block: "verb".into(),
            onto: "boost".into(),
            module: Some("Drive".into()),
        };
        edit_blocks(&mut profile.playing_patch_mut().expect("a patch").chain, moved).expect("moved");
        let layout = layout_of(&profile);
        let mut filled = 0;
        for (_, cells) in place(&layout, &rig::blocks(&profile), |_| None, |_| None) {
            for cell in cells {
                let Some((into, slot)) = slot_of(&layout, &cell.id) else { continue };
                let id = slot.blocks.first().map_or(slot.kind.as_str(), String::as_str);
                let Some(block) = starting(&slot.kind, id, &slot.name) else {
                    continue;
                };
                let block = Block {
                    module: Some(into.to_owned()),
                    ..block
                };
                let mut now = profile.clone();
                let chain = &mut now.playing_patch_mut().expect("a patch").chain;
                let after = comes_after(chain, id);
                let made = edit_blocks(chain, BlockEdit::Add { block, after })
                    .expect("added")
                    .expect("a block");
                assert_eq!(drawn_in(&now, &made).as_deref(), Some(into), "{}", cell.id);
                filled += 1;
            }
        }
        assert!(filled > 5, "{filled}");
    }

    #[test]
    fn a_block_put_on_an_empty_slot_sounds_where_its_module_does() {
        let grid = [
            ("Drive", vec!["drive"]),
            ("Motion", vec!["slot:Motion/Rotary"]),
            ("Time", vec!["delay", "verb"]),
        ]
        .map(|(name, ids)| (name.to_owned(), ids.into_iter().map(str::to_owned).collect::<Vec<_>>()));
        let onto = |lane: &[&str], block: &str, into: &str| into_empty(&grid, lane, block, into);
        let lane = ["drive", "delay", "verb"];
        assert_eq!(
            onto(&lane, "verb", "Motion").as_deref(),
            Some("delay"),
            "back to just after the drive"
        );
        assert_eq!(onto(&lane, "delay", "Motion").as_deref(), Some("delay"), "where it is already");
        assert_eq!(onto(&lane, "drive", "Time").as_deref(), Some("verb"), "last");
        assert_eq!(
            onto(&["delay", "verb"], "verb", "Motion").as_deref(),
            Some("delay"),
            "first, with nothing before"
        );
        assert_eq!(onto(&lane, "gone", "Motion"), None);
    }

    #[test]
    fn the_profiles_own_layout_is_the_grid() {
        use signal_performance::layout::{Module, Slot};
        let slot = |name: &str, kind: &str, id: &str| Slot {
            name: name.into(),
            kind: kind.into(),
            blocks: vec![id.into()],
            open: false,
        };
        let layout = vec![
            Module {
                name: "Front".into(),
                colour: "#123456".into(),
                bare: false,
                slots: vec![slot("Squash", "compressor", "comp")],
            },
            Module {
                name: "Back".into(),
                colour: "#abcdef".into(),
                bare: false,
                slots: vec![slot("Echo", "delay", "delay")],
            },
        ];
        let modules = canvas_modules(
            place(
                &layout,
                &[Block::signal("delay", "delay"), Block::signal("comp", "comp")],
                |_| None,
                |_| None,
            ),
            &Faces::default(),
        );
        assert_eq!(names(&modules), ["Front", "Back"]);
        assert_eq!(modules[0].colour, "#123456");
        assert_eq!(cells(&modules[0])[0].id, "comp");
        assert_eq!(cells(&modules[1])[0].name, "Echo");
    }

    #[test]
    fn a_starter_with_no_layout_is_drawn_on_old_signals_and_the_guitar_starter_carries_it() {
        assert!(signal_performance::worship_bass("/c").layout.is_empty());
        assert_eq!(
            signal_performance::worship_guitar("/c").layout,
            signal_performance::layout::guitar()
        );
    }

    #[test]
    fn the_manifest_names_the_pedals() {
        let faces = Faces::parse(
            r#"{"drives":[{"face":"15-drive-king-of-tone","ns":"kot","match":["king of tone"]}],"amps":[{"face":"24-amp-deluxe","ns":"deluxe","match":["deluxe"]}]}"#,
        );
        let mut drive = Block::signal("drive-1", "nam");
        drive.name = "King of Tone (Drive)".into();
        let mut amp = Block::signal("amp", "nam");
        amp.name = "Fender Deluxe · DRRI".into();
        amp.state = Some("/c/Fender Deluxe/DRRI.nam".into());
        let live: Vec<Live> = place(&signal_performance::layout::guitar(), &[drive, amp], |_| None, |_| None)
            .into_iter()
            .flat_map(|(_, l)| l)
            .collect();
        let of = |id: &str| pedal(live.iter().find(|l| l.id == id).unwrap(), &faces);
        assert_eq!(of("drive-1"), Some(("15-drive-king-of-tone".into(), "kot".into(), false)));
        assert_eq!(of("amp"), Some(("24-amp-deluxe-block".into(), "deluxe".into(), true)));
    }
}
