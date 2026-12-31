//! The FX row. Old Studio's Perform drew the selected block in it as its
//! face from the rig-faces set (`rig_faces`), which didn't come over:
//! here the row (its box, `FX_H`, kept) holds the block's parameters as
//! plain cards in the tablet's tokens, or the block's own frame face.
//! Where a face is drawn is [`face_box`].

use std::rc::Rc;

use dioxus::prelude::*;
use parameters::Parameter;

use super::tokens::*;
use crate::{adapter::Rig, rig};

/// The FX row's height, pt (old `fx_row::FX_H`): what the switches' rows
/// are cut from, so the dock never moves when the two swap.
pub const FX_H: f64 = 254.0;

/// The row's side panel (the block's kind, name and ON), pt: narrower when
/// the main area is (an iPad held upright, the sidebar out).
pub const FX_SIDE_W: f64 = 220.0;
pub const FX_SIDE_NARROW_W: f64 = 160.0;
/// A main area narrower than this (pt) has the narrow side panel.
pub const FX_NARROW_BELOW: f64 = 640.0;
/// The room around the face, each side, pt.
pub const FX_FACE_PAD: f64 = 8.0;
/// The line along the row's top, pt.
const FX_RULE: f64 = 1.0;

/// A main area narrower than this (pt: a phone upright, an iPad upright
/// with the sidebar out) folds the side panel into a header strip over the
/// face, which then has the whole width.
pub const FX_FOLD_BELOW: f64 = 500.0;
/// The folded header strip's height, pt.
pub const FX_HEADER_H: f64 = 46.0;

/// An upright window's FX row: this share of the window's height, kept
/// between [`FX_UPRIGHT_MIN`] and [`FX_UPRIGHT_MAX`] pt, so a face has a
/// tall box (its portrait version) and the grid keeps the rest.
pub const FX_UPRIGHT_SHARE: f64 = 0.6;
pub const FX_UPRIGHT_MIN: f64 = 420.0;
pub const FX_UPRIGHT_MAX: f64 = 620.0;
/// A window shorter than this (pt) never holds the row upright: the grid
/// would have no room left.
pub const FX_UPRIGHT_WINDOW_MIN: f64 = 700.0;

/// Whether a main area `main_width` wide folds the side panel (0: not
/// measured, the wide panel).
#[must_use]
pub fn folds(main_width: f64) -> bool {
    main_width > 0.0 && main_width < FX_FOLD_BELOW
}

/// Whether a main area `main_width` wide in a window `window_h` tall holds
/// the row upright: the window taller than the main area is wide (a phone
/// or an iPad held upright, a narrow web view, a tall editor), by shape,
/// not by device. An upright row is folded and tall. 0: not measured.
#[must_use]
pub fn upright(main_width: f64, window_h: f64) -> bool {
    main_width > 0.0 && window_h >= FX_UPRIGHT_WINDOW_MIN && window_h > main_width
}

/// Whether the open block takes the whole screen between the top bar and
/// the foot bar: a phone held upright (upright, the main area under
/// [`FX_FOLD_BELOW`]). The strip, the macros and the grid step aside until
/// the header strip's Done.
#[must_use]
pub fn phone_full(main_width: f64, window_h: f64) -> bool {
    upright(main_width, window_h) && main_width < FX_FOLD_BELOW
}

/// The FX row's height, pt, in a main area `main_width` wide in a window
/// `window_h` tall: [`FX_H`]; upright a share of the window; on a phone
/// upright all of it but the top bar and the foot bar.
#[must_use]
pub fn fx_h(main_width: f64, window_h: f64) -> f64 {
    if phone_full(main_width, window_h) {
        (window_h - f64::from(TOP_H) - f64::from(FOOT_H)).max(FX_UPRIGHT_MIN)
    } else if upright(main_width, window_h) {
        (window_h * FX_UPRIGHT_SHARE).round().clamp(FX_UPRIGHT_MIN, FX_UPRIGHT_MAX)
    } else {
        FX_H
    }
}

/// The side panel's width in a main area `main_width` wide (0 folded).
#[must_use]
pub fn side_w(main_width: f64) -> f64 {
    side_w_folded(main_width, folds(main_width))
}

fn side_w_folded(main_width: f64, folded: bool) -> f64 {
    if folded {
        0.0
    } else if main_width < FX_NARROW_BELOW {
        FX_SIDE_NARROW_W
    } else {
        FX_SIDE_W
    }
}

/// The box a block's face is drawn in, `(width, height)` pt, in a main area
/// `main_width` wide, the window's height not known: the row as a wide
/// window has it. [`face_box_in`] is the whole rule.
#[must_use]
pub fn face_box(main_width: f64) -> (f64, f64) {
    face_box_in(main_width, 0.0)
}

/// The box a block's face is drawn in, `(width, height)` pt, in a main area
/// `main_width` wide in a window `window_h` tall (0: not known): the row
/// ([`fx_h`]) less its side panel (or, folded or upright, its header strip),
/// its top line and the face's padding. A box taller than wide gets the
/// face's portrait version. The faces' gallery draws them at this size.
#[must_use]
pub fn face_box_in(main_width: f64, window_h: f64) -> (f64, f64) {
    let folded = folds(main_width) || upright(main_width, window_h);
    let header = if folded { FX_HEADER_H } else { 0.0 };
    (
        (main_width - side_w_folded(main_width, folded) - 2.0 * FX_FACE_PAD).max(0.0),
        fx_h(main_width, window_h) - FX_RULE - header - 2.0 * FX_FACE_PAD,
    )
}

/// The selected block's controls, in the switches' place: its name and
/// bypass, then a card for each parameter.
#[component]
pub fn FxRow(
    /// The main area's width, pt (0: not measured, the wide panel).
    #[props(default)]
    main_width: f64,
    /// The window's height, pt (0: not measured): an upright window gives
    /// the row, and the face, a tall box.
    #[props(default)]
    window_h: f64,
    /// The way back from a phone's whole-screen block (its header's Done).
    #[props(default)]
    on_done: Option<EventHandler<()>>,
) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    // The song on's overrides are laid on what's shown: read, to follow them.
    let _ = (rig.song.read(), rig.scope.read());
    let blocks: Vec<signal::Block> = rig::blocks(&profile).iter().map(|block| rig.shown(block)).collect();
    let wanted = rig.selected.read().clone();
    let missing = super::use_missing(&rig);
    // Nothing picked: the drive board's first pedal (the Kilt), else the
    // amp, else the first block — the preset bar's block too.
    let Some(block) = wanted
        .and_then(|id| blocks.iter().find(|block| block.id == id).cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "kilt").cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "hammer").cloned())
        .or_else(|| blocks.first().cloned())
    else {
        return rsx! {
            div { style: "flex-shrink: 0; height: {FX_H}px; display: flex; align-items: center; justify-content: center; border-top: 1px solid {WELL}; background: {SHEET}; color: {INK_3}; font-size: 15px;", "This patch has no blocks." }
        };
    };
    let on = !block.bypass;
    let missing = missing.read().iter().find(|each| each.block == block.id).cloned();
    let name = rig::block_name(&block);
    let kind = rig::block_kind(&block);
    let parameters = rig.live.rig.parameters_of(&block).unwrap_or_default();
    let editor = face_editor(&rig, &block, &parameters);
    // What the block holds, for a script to read (`data-fx-values`).
    let shown = block
        .params
        .iter()
        .map(|(key, value)| format!("{key}={value:.3}"))
        .collect::<Vec<_>>()
        .join(";");
    let flip = rig.clone();
    let id = block.id.clone();
    let names: Vec<(String, String)> = parameters.iter().map(|p| (signal::parameter_key(&p.id), p.name.clone())).collect();
    let marked = !super::song_scope::marks(&rig, &block.id).is_empty();
    let folded = folds(main_width) || upright(main_width, window_h);
    let side = if main_width > 0.0 {
        side_w_folded(main_width, folded)
    } else {
        FX_SIDE_W
    };
    let row_h = fx_h(main_width, window_h);
    // A song on: its scope picker and marks share the side, or a missing
    // file's name and button do, so the ON button and the gaps give them room.
    let song_on = rig.song.read().is_some();
    let (gap, on_h) = if song_on || missing.is_some() { (8, 44) } else { (10, 64) };
    let on_button = format!(
        "display: flex; align-items: center; justify-content: center; border: none; border-radius: {R_MD}; background: {}; color: {}; font-weight: 800; letter-spacing: 0.06em; font-family: {FONT}; cursor: pointer;",
        pick(on, LIVE, FILL_ON),
        pick(on, ON_LIVE, INK_2)
    );
    rsx! {
        div { "data-fx-block": "{block.id}", "data-fx-values": "{shown}", "data-fx-folded": "{folded}", "data-fx-upright": "{upright(main_width, window_h)}", style: "flex-shrink: 0; height: {row_h}px; box-sizing: border-box; border-top: 1px solid {WELL}; background: {SHEET}; display: flex; flex-direction: {pick(folded, \"column\", \"row\")}; align-items: stretch;",
            if folded {
                // Narrow: the panel is a strip over the face, which takes
                // the whole width.
                div { style: "height: {FX_HEADER_H}px; flex-shrink: 0; display: flex; align-items: center; gap: 10px; padding: 0 8px 0 14px; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                    span { style: "flex-shrink: 0; font-size: 11px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3};", "{kind}" }
                    div { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; white-space: nowrap; overflow: hidden;",
                        span { style: "font-size: 17px; font-weight: 750; color: {pick(marked, super::song_scope::SONG, INK)};", "{name}" }
                        if let Some(missing) = &missing {
                            span { "data-fx-missing": "{missing.file}", style: "font-size: 11px; line-height: 13px; font-weight: 700; color: {WARN};", "{missing.says()}" }
                        }
                    }
                    if let Some(missing) = missing.clone() {
                        FileMissing { missing, compact: true }
                    }
                    super::song_scope::ScopePicker { compact: true }
                    if let Some(done) = on_done.filter(|_| phone_full(main_width, window_h)) {
                        button { "data-fx-done": "", title: "Back to the rig",
                            style: "flex-shrink: 0; height: 34px; padding: 0 12px; border: none; border-radius: {R_MD}; background: {FILL_ON}; color: {INK}; font-size: 14px; font-weight: 700; font-family: {FONT}; cursor: pointer;",
                            onclick: move |_| done.call(()),
                            "Done"
                        }
                    }
                    button {
                        "aria-pressed": "{on}",
                        "data-fx-on": "{on}",
                        style: "{on_button} flex-shrink: 0; height: 34px; min-width: 64px; padding: 0 12px; font-size: 14px;",
                        onclick: move |_| flip.set_bypass(&id, None),
                        if on { "ON" } else { "BYPASSED" }
                    }
                }
            } else {
                div { style: "width: {side}px; flex-shrink: 0; display: flex; flex-direction: column; gap: {gap}px; padding: 16px; border-right: 1px solid {RULE}; box-sizing: border-box;",
                    span { style: "font-size: 12px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3};", "{kind}" }
                    span { style: "flex-shrink: 0; font-size: 22px; font-weight: 750; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: {pick(marked, super::song_scope::SONG, INK)};", "{name}" }
                    if let Some(missing) = missing {
                        FileMissing { missing, compact: song_on }
                    }
                    super::song_scope::ScopePicker {}
                    super::song_scope::OverrideMarks { block: block.id.clone(), names: names.clone() }
                    span { style: "flex: 1;" }
                    button {
                        "aria-pressed": "{on}",
                        "data-fx-on": "{on}",
                        style: "{on_button} height: {on_h}px; flex-shrink: 0; font-size: 18px;",
                        onclick: move |_| flip.set_bypass(&id, None),
                        if on { "ON" } else { "BYPASSED" }
                    }
                }
            }
            if let Some(editor) = editor {
                div { style: "flex: 1; min-width: 0; min-height: 0; padding: {FX_FACE_PAD}px; box-sizing: border-box;",
                    {editor}
                }
            } else if parameters.is_empty() {
                div { style: "flex: 1; display: flex; align-items: center; justify-content: center; color: {INK_3}; font-size: 15px;", "No controls for this block." }
            } else {
                Cards { block: block.id.clone(), parameters: parameters.iter().map(|p| (p.clone(), block.params.get(&signal::parameter_key(&p.id)).copied().unwrap_or(p.default))).collect::<Vec<_>>() }
            }
        }
    }
}

/// The file the block plays without, and, where the computer can be asked
/// for one of its kind, the button that puts another in its place.
#[component]
fn FileMissing(missing: rig::Missing, compact: bool) -> Element {
    let rig = use_context::<Rig>();
    let kind = ["nam", "wav"]
        .into_iter()
        .find(|kind| missing.file.to_ascii_lowercase().ends_with(&format!(".{kind}")));
    let ask = try_use_context::<super::AskFile>().zip(kind);
    let path = missing.path.clone();
    let choose = move |(super::AskFile(ask), kind): (super::AskFile, &'static str)| {
        let (rig, missing) = (rig.clone(), path.clone());
        ask.call(super::FileAsked {
            missing: path.clone(),
            kind,
            chosen: Rc::new(move |file| match file {
                Ok(file) => rig.stand_in(&missing, &file),
                Err(why) => rig.say(format!("Not changed: {why}")),
            }),
        });
    };
    rsx! {
        if !compact {
            div { "data-fx-missing": "{missing.file}", title: "{missing.file}", style: "flex-shrink: 0; display: flex; flex-direction: column; min-width: 0; font-size: 13px; line-height: 17px; color: {WARN};",
                span { style: "font-weight: 700;", "{missing.says()}" }
                span { style: "white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{missing.file}" }
            }
        }
        if let Some(ask) = ask {
            button {
                "data-fx-choose-file": "",
                title: "{missing.file}",
                style: "flex-shrink: 0; height: {pick(compact, 34, 40)}px; padding: 0 12px; border: 1px solid {WARN}; border-radius: {R_MD}; background: transparent; color: {WARN}; font-size: 14px; font-weight: 700; font-family: {FONT}; white-space: nowrap; cursor: pointer;",
                onclick: move |_| choose(ask),
                "Choose file…"
            }
        }
    }
}

/// The block's own frame face, as its editor: the machine's whole unit,
/// live, its controls moving the block's real parameters. `None` when the
/// block has no face (its kind isn't one of the faces', the faces aren't
/// installed, or this is a browser): the parameter cards stand in.
#[cfg(not(target_arch = "wasm32"))]
fn face_editor(rig: &Rig, block: &signal::Block, parameters: &[Parameter]) -> Option<Element> {
    use super::{face_binding, faces, frame_face::FrameFace};

    if let Some(panel) = packaged_editor(rig, block, parameters) {
        return Some(panel);
    }

    let picked = Picked::of(block);
    let face = faces::editor_face(&picked.kind, picked.pick(&block.name))?;
    let held = held(block, parameters);
    let namespace = face.namespace.clone();
    let rest = unreached(&namespace, parameters, &held);
    let held: Vec<(String, f64)> = held.into_iter().collect();
    let values: Vec<(String, f64)> = face_binding::leaves(&namespace, &held)
        .into_iter()
        .chain([("on".to_string(), if block.bypass { 0.0 } else { 1.0 })])
        .map(|(leaf, value)| (format!("{namespace}/{leaf}"), value))
        .collect();
    let texts: Vec<(String, String)> = face_binding::texts(&namespace, &held);
    let (rig, id, on_block) = (rig.clone(), block.id.clone(), held.clone());
    let face = rsx! {
        FrameFace {
            name: face.face,
            tiers: face.tiers,
            values,
            texts,
            on_edit: move |(address, value): (String, f64)| {
                let Some((_, leaf)) = address.split_once('/') else { return };
                if leaf == "on" {
                    rig.set_bypass(&id, Some(value < 0.5));
                } else if let Some((key, value)) = face_binding::to_block_on(&namespace, leaf, value, &on_block) {
                    rig.set_parameter(&id, &key, value);
                }
            },
        }
    };
    Some(rsx! { FaceAndMore { key: "{block.id}", block: block.id.clone(), rest, face } })
}

/// A built-in effect with a Pro in the faces library: its panel, the Pro
/// or the face the block chose, with the switch between them.
#[cfg(not(target_arch = "wasm32"))]
fn packaged_editor(rig: &Rig, block: &signal::Block, parameters: &[Parameter]) -> Option<Element> {
    let faces = try_consume_context::<effect_panel::window::Faces>()?;
    let signal::BlockKind::Signal(effect) = &block.kind else {
        return None;
    };
    // Drawn again once the library's read.
    let _ = faces.generation.read();
    faces.library.read().ok()?.pro(effect)?;
    // Everything the block holds (Signal's parameter list for a kind can be
    // a subset: the profile isn't on it), its listed parameters' defaults
    // where it holds none.
    let mut held: effect_face::Held = block.params.clone().into_iter().collect();
    for p in parameters {
        if let parameters::ParameterId::Name(name) = &p.id {
            held.entry(name.clone()).or_insert(p.default);
        }
    }
    held.insert(effect_face::BYPASS.into(), if block.bypass { 0.0 } else { 1.0 });
    // The song's tempo, else the rig's own (tapped): the panel's pictures,
    // synced times and a note value typed on a time follow it.
    let song = try_consume_context::<super::SongTempo>().and_then(|tempo| *tempo.0.read());
    held.insert(effect_face::TEMPO.into(), song.unwrap_or_else(|| rig.profile.read().tempo_bpm));
    // Whatever says an instrument: the lane it's on, the sound, the player.
    let tracks = {
        let profile = rig.profile.read();
        let patch = profile.playing_patch();
        let lane = (patch.chain.lanes.iter()).find(|lane| lane.blocks.iter().any(|each| each.id == block.id));
        let names = lane.map(|lane| lane.name.clone()).into_iter();
        names.chain([patch.name.clone(), profile.name.clone()]).collect::<Vec<String>>()
    };
    let (rig, id) = (rig.clone(), block.id.clone());
    let on_change = move |changes: Vec<effect_panel::Change>| {
        for change in changes {
            match change {
                effect_panel::Change::Parameter { id: key, value } => rig.set_parameter(&id, &key, value),
                effect_panel::Change::Bypass(bypass) => rig.set_bypass(&id, Some(bypass)),
                effect_panel::Change::Face(face) => rig.set_face(&id, face),
                effect_panel::Change::Asset(path) => rig.set_asset(&id, path),
                effect_panel::Change::State(state) => rig.set_state(&id, state),
                effect_panel::Change::Word { key, text } => rig.set_text(&id, key, text),
                effect_panel::Change::Pick(_) | effect_panel::Change::Ask(_) | effect_panel::Change::Regions(_) => {}
            }
        }
    };
    let (effect, named) = (effect.clone(), effect.clone());
    let top = try_consume_context::<crate::StripAbove>().map_or(0.0, |above| *above.0.read());
    Some(rsx! {
        div { key: "{block.id}", "data-fx-panel": "{named}", style: "width: 100%; height: 100%;",
            effect_panel::window::EffectPanel { effect, held, top, place: effect_face::Place::Tablet, face: block.face.clone(), files: effect_face::Files { asset: block.asset.as_ref().map(|a| a.path.clone()), state: block.state.clone() }, words: block.texts.clone(), tracks, on_change }
        }
    })
}

/// What picks a block's face: its kind, its algorithm's word, its
/// capture's file name, whether it has EQ bands.
struct Picked {
    kind: String,
    machine: Option<String>,
    capture: String,
    bands: bool,
}

impl Picked {
    fn of(block: &signal::Block) -> Self {
        let kind = super::routing::kind(block);
        // The parameter holding the block's algorithm (the drum trigger's
        // detector, the EQ's model; every other kind's profile).
        let chosen = block
            .params
            .get(match kind.as_str() {
                "drum-trigger" => "algorithm",
                "eq" => "model",
                _ => "profile",
            })
            .copied();
        let machine = super::face_binding::machine(&kind, block.algorithm.as_deref(), chosen);
        let capture = block
            .state
            .as_deref()
            .and_then(|path| path.rsplit(['/', '\\']).next())
            .unwrap_or_default()
            .to_owned();
        Self {
            kind,
            machine,
            capture,
            bands: block.params.keys().any(|key| key.starts_with("freq_")),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pick<'a>(&'a self, name: &'a str) -> block_faces::choice::Pick<'a> {
        block_faces::choice::Pick {
            algorithm: self.machine.as_deref(),
            name,
            capture: &self.capture,
            bands: self.bands,
        }
    }
}

/// What each parameter holds now: the block's own value, else the
/// parameter's default (a rig that is not running has no parameters to
/// ask: the block's values stand alone).
fn held(block: &signal::Block, parameters: &[Parameter]) -> std::collections::BTreeMap<String, f64> {
    let mut held: std::collections::BTreeMap<String, f64> = parameters.iter().map(|p| (signal::parameter_key(&p.id), p.default)).collect();
    held.extend(block.params.iter().map(|(key, value)| (key.clone(), *value)));
    held
}

/// A card for each parameter, at the value the block holds: a block's
/// controls with no face.
#[component]
pub(super) fn Cards(block: String, parameters: Vec<(Parameter, f64)>) -> Element {
    rsx! {
        div { style: "flex: 1; min-width: 0; height: 100%; display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 1px; background: {RULE};",
            for (parameter, value) in parameters {
                ParameterCard { key: "{parameter.name}", block: block.clone(), value, parameter }
            }
        }
    }
}

/// The parameters no control of a face under `namespace` is, each with
/// the value the block holds (else its default): the face's More side.
#[cfg(not(target_arch = "wasm32"))]
fn unreached(namespace: &str, parameters: &[Parameter], held: &std::collections::BTreeMap<String, f64>) -> Vec<(Parameter, f64)> {
    let params: Vec<(String, f64)> = parameters
        .iter()
        .map(|p| signal::parameter_key(&p.id))
        .map(|key| (key.clone(), held.get(&key).copied().unwrap_or_default()))
        .collect();
    let reached: std::collections::BTreeSet<String> = super::face_binding::bindings(namespace, &params)
        .into_iter()
        .map(|(_, key)| key)
        .collect();
    parameters
        .iter()
        .filter_map(|p| {
            let key = signal::parameter_key(&p.id);
            let value = held.get(&key).copied().unwrap_or(p.default);
            (!reached.contains(&key)).then(|| (p.clone(), value))
        })
        .collect()
}

/// A block's face and, turned over, its More side: a card for each of the
/// block's parameters no control of the face is, so every parameter can be
/// edited whatever the face draws.
#[cfg(not(target_arch = "wasm32"))]
#[component]
fn FaceAndMore(block: String, rest: Vec<(Parameter, f64)>, face: Element) -> Element {
    let mut more = use_signal(|| false);
    let count = rest.len();
    let label = if more() { String::from("FACE") } else { format!("MORE · {count}") };
    rsx! {
        div { style: "position: relative; width: 100%; height: 100%;",
            if more() {
                div { "data-fx-more-side": "{block}", style: "width: 100%; height: 100%; display: grid; grid-auto-flow: column; grid-auto-columns: 150px; gap: 1px; overflow-x: auto; background: {RULE};",
                    for (parameter, value) in rest {
                        ParameterCard { key: "{parameter.name}", block: block.clone(), value, parameter }
                    }
                }
            } else {
                {face}
            }
            if count > 0 {
                button {
                    "data-fx-more": "{count}",
                    "aria-pressed": "{more()}",
                    style: "position: absolute; right: 8px; bottom: 8px; height: 36px; padding: 0 14px; border: none; border-radius: {R}; background: {FILL_ON}; color: {INK}; font-size: 13px; font-weight: 800; letter-spacing: 0.06em; font-family: {FONT}; cursor: pointer; opacity: 0.92;",
                    onclick: move |_| more.toggle(),
                    "{label}"
                }
            }
        }
    }
}

/// In a browser: the block's face from the faces served beside the rig's
/// module, drawn on the CPU (`web_face`); the cards when it has none.
#[cfg(target_arch = "wasm32")]
fn face_editor(_: &Rig, block: &signal::Block, parameters: &[Parameter]) -> Option<Element> {
    let picked = Picked::of(block);
    let held: Vec<(String, f64)> = held(block, parameters).into_iter().collect();
    Some(rsx! {
        super::web_face::WebFace {
            key: "{block.id}",
            block: block.id.clone(),
            kind: picked.kind.clone(),
            algorithm: picked.machine.clone(),
            name: block.name.clone(),
            capture: picked.capture.clone(),
            bands: picked.bands,
            held,
            bypass: block.bypass,
            parameters: parameters.to_vec(),
        }
    })
}

/// One parameter: its name, its value with its unit, a bar for where it
/// sits, and steps either way (coarse and fine; a stepped one ‹ ›).
/// A double tap on the name puts it back to its default.
#[component]
fn ParameterCard(block: String, parameter: Parameter, value: f64) -> Element {
    let rig = use_context::<Rig>();
    let text = parameter.text(value);
    let fill = (parameter.normalize(value).get() * 100.0).clamp(0.0, 100.0);
    let steps: Vec<(&'static str, f64)> = match parameter.step_count() {
        Some(_) => vec![("‹", -1.0), ("›", 1.0)],
        None => vec![("−", -0.01), ("+", 0.01), ("−−", -0.05), ("++", 0.05)],
    };
    let key = signal::parameter_key(&parameter.id);
    let source = super::song_scope::marks(&rig, &block).source(&key);
    let overridden = source != signal_cues::Source::Profile;
    // A double tap puts an overridden value back one layer, else the
    // parameter back to its default.
    let reset = {
        let (rig, block, key, default) = (rig.clone(), block.clone(), key.clone(), parameter.default);
        move |_| {
            if overridden {
                super::song_scope::revert_param(&rig, &block, &key, source);
            } else {
                rig.set_parameter(&block, &key, default);
            }
        }
    };
    let name_ink = if overridden { super::song_scope::SONG } else { INK_2 };
    rsx! {
        div { style: "min-width: 0; display: flex; flex-direction: column; gap: 10px; padding: 16px 10px 12px; background: {SHEET};",
            span { style: "font-size: 13px; font-weight: 700; letter-spacing: 0.04em; color: {name_ink}; white-space: nowrap; overflow: hidden; cursor: pointer;", "data-overridden": "{overridden}", ondoubleclick: reset,
                if overridden { "● " }
                "{parameter.name}"
            }
            span { style: "font-size: 22px; font-weight: 750; color: {INK}; white-space: nowrap; overflow: hidden; font-variant-numeric: tabular-nums;", "{text}" }
            span { style: "position: relative; height: 6px; border-radius: 3px; overflow: hidden; background: {WELL};",
                span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: {fill}%; background: {INK_2};" }
            }
            span { style: "flex: 1;" }
            div { style: "display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px;",
                for (label, delta) in steps {
                    {
                        let (rig, block, parameter) = (rig.clone(), block.clone(), parameter.clone());
                        rsx! {
                            button { key: "{label}", "data-nudge": "{label}",
                                style: "height: {HIT}px; min-width: 0; display: flex; align-items: center; justify-content: center; border: none; border-radius: {R}; background: {FILL_ON}; color: {INK}; font-size: 18px; font-weight: 750; font-family: {FONT}; cursor: pointer;",
                                onclick: move |_| rig.nudge(&block, &parameter, delta),
                                "{label}"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod box_tests {
    use super::*;

    #[test]
    fn the_face_has_the_row_less_its_panel_line_and_padding() {
        assert_eq!(
            face_box(834.0),
            (834.0 - 220.0 - 16.0, 254.0 - 1.0 - 16.0),
            "an iPad held flat, the sidebar out"
        );
        assert_eq!(face_box(600.0), (600.0 - 160.0 - 16.0, 237.0), "narrow: the narrow panel");
        assert_eq!(
            face_box(474.0),
            (474.0 - 16.0, 191.0),
            "an iPad upright, the sidebar out: folded, the whole width"
        );
        assert_eq!(face_box(390.0), (374.0, 191.0), "an iPhone upright: the faces' 374 × ≥190");
        assert_eq!(face_box(844.0).0, 844.0 - 220.0 - 16.0, "an iPhone on its side keeps the panel");
        assert!(!folds(0.0), "not measured: the wide panel");
    }

    #[test]
    fn an_upright_window_gives_the_face_a_tall_box_by_shape_not_device() {
        // A phone upright: everything but the top bar (48) and the foot bar (56).
        assert!(phone_full(390.0, 844.0) && phone_full(402.0, 874.0));
        assert_eq!(fx_h(390.0, 844.0), 740.0);
        assert_eq!(face_box_in(390.0, 844.0), (374.0, 677.0));
        assert_eq!(face_box_in(402.0, 874.0), (386.0, 707.0), "an iPhone 16 Pro");
        // An iPad upright, the sidebar hidden: the most it takes, 620.
        assert_eq!(face_box_in(834.0, 1194.0), (818.0, 557.0));
        // The same iPad with the sidebar out: folded, as tall.
        assert_eq!(face_box_in(534.0, 1194.0), (518.0, 557.0));
        // A narrow web view under 500 wide is a phone's: the whole screen.
        assert_eq!(face_box_in(480.0, 900.0), (464.0, 900.0 - 48.0 - 56.0 - 63.0));
        // An upright box 500 wide or more keeps the share (a tall editor).
        assert!(!phone_full(520.0, 900.0));
        assert_eq!(face_box_in(520.0, 900.0), (504.0, 477.0));
        // Held flat, or a window too short to share: the row as it was.
        assert_eq!(face_box_in(1194.0, 834.0), face_box(1194.0));
        assert_eq!(face_box_in(844.0, 390.0), face_box(844.0));
        assert_eq!(face_box_in(480.0, 600.0), face_box(480.0), "too short to share");
        // Every upright box is taller than wide, or near it: the portrait face.
        for (w, h) in [(390.0, 844.0), (402.0, 874.0), (480.0, 900.0), (534.0, 1194.0)] {
            let (bw, bh) = face_box_in(w, h);
            assert!(bh >= 0.9 * bw, "{w}×{h}: {bw}×{bh}");
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn a_delays_more_side_is_what_its_face_has_no_control_for() {
        let held = std::collections::BTreeMap::from([("tone".to_string(), 0.8)]);
        let rest = unreached("dly", &delay::parameters(), &held);
        let keys: Vec<String> = rest.iter().map(|(p, _)| signal::parameter_key(&p.id)).collect();
        assert!(keys.contains(&"time_r".to_string()) && keys.contains(&"wow".to_string()));
        assert!(
            !keys.contains(&"time_l".to_string()) && !keys.contains(&"mix".to_string()),
            "the face's own are on the face"
        );
        assert_eq!(
            rest.iter().find(|(p, _)| signal::parameter_key(&p.id) == "tone").map(|(_, v)| *v),
            Some(0.8),
            "the block's value"
        );
        assert!(
            unreached("nowhere", &delay::parameters(), &held).len() == delay::parameters().len(),
            "no face: every one"
        );
    }
}
