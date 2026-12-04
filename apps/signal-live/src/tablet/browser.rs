//! The browser — old Signal's tablet `browser.rs` (`Browser`, `KindRow`,
//! `ThingList`, `Row`, `SearchResults`, `SearchGlyph`), its markup and
//! styles kept, wide layout: the kinds down the left, each saying what's in
//! use there, the open kind's things on the right, and a search across
//! everything. What it lists is this rig's, from the adapter:
//!
//!   Patches    every stack's patches: a tap plays it
//!   Profiles   the profiles saved in Signal's home: the loaded one marked;
//!              another can't be loaded while the rig runs (it says so)
//!   Amp        the captures in `captures/Aguilar Tone Hammer`
//!   Drive      the captures in `captures/JHS Kilt`
//!   Captures   every other folder's
//!
//! A capture's tap puts it in the target block — the block picked in the
//! routing grid when it's a capture block, else the playing scene's block
//! of that module (`hammer`, `kilt`) — and the patch is rebuilt live.
//!
//! Cut: Songs and setlists, module and block presets and their variations
//! (the preset columns), the song filters, the part / stack / preset
//! targets and their Clear and step buttons, the narrow steps.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;

use super::colors::{TAPE_GAFFER, name_colour, tape_mark};
use super::marks::{OverrideIcon, ProfileIcon, module_colour};
use super::tokens::*;
use crate::{adapter::Rig, rig};

/// A capture folder's module, by the folder's name.
fn module_of_folder(folder: &str) -> &'static str {
    match folder {
        "Aguilar Tone Hammer" => "Amp",
        "JHS Kilt" => "Drive",
        _ => "Captures",
    }
}

/// The block a module's capture goes in, in tonight's scenes.
fn block_of_module(module: &str) -> Option<&'static str> {
    match module {
        "Amp" => Some("hammer"),
        "Drive" => Some("kilt"),
        _ => None,
    }
}

// ── The kinds and their things ─────────────────────────────────────────────

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Patches,
    Profiles,
    Module(&'static str),
}

impl Kind {
    pub fn id(&self) -> String {
        match self {
            Self::Patches => "patches".into(),
            Self::Profiles => "profiles".into(),
            Self::Module(m) => format!("module:{m}"),
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Patches => "Patches".into(),
            Self::Profiles => "Profiles".into(),
            Self::Module(m) => (*m).into(),
        }
    }
    fn group(&self) -> &'static str {
        match self {
            Self::Patches | Self::Profiles => "Sounds",
            Self::Module(_) => "Modules",
        }
    }
    fn colour(&self) -> String {
        match self {
            Self::Patches => "#38bdf8".into(),
            Self::Profiles => "#a78bfa".into(),
            Self::Module("Captures") => INK_2.into(),
            Self::Module(m) => module_colour(m).into(),
        }
    }
}

const KINDS: [Kind; 5] = [Kind::Patches, Kind::Profiles, Kind::Module("Amp"), Kind::Module("Drive"), Kind::Module("Captures")];

#[derive(Clone, PartialEq, Debug)]
enum State {
    Playing,
    In,
}

#[derive(Clone, PartialEq, Debug)]
struct Thing {
    /// What applying it needs: a `stack/patch`, a profile's name, a
    /// capture's path.
    id: String,
    name: String,
    from: String,
    colour: String,
    state: Option<State>,
    group: String,
    profile_mark: bool,
}

impl Thing {
    fn new(id: impl Into<String>, name: impl Into<String>, colour: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), from: String::new(), colour: colour.into(), state: None, group: String::new(), profile_mark: false }
    }
}

/// What the browser lists from: the captures and profiles on disk, read
/// once as it opens.
#[derive(Clone, PartialEq, Debug, Default)]
struct Disk {
    /// `(folder, path)` of every `.nam` under `captures/`.
    captures: Vec<(String, PathBuf)>,
    profiles: Vec<String>,
}

fn read_disk() -> Disk {
    let home = signal_performance::home();
    let mut captures = Vec::new();
    if let Ok(folders) = std::fs::read_dir(home.join("captures")) {
        for folder in folders.flatten() {
            let name = folder.file_name().to_string_lossy().into_owned();
            if let Ok(files) = std::fs::read_dir(folder.path()) {
                for file in files.flatten() {
                    let path = file.path();
                    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("nam")) {
                        captures.push((name.clone(), path));
                    }
                }
            }
        }
    }
    captures.sort();
    let mut profiles: Vec<String> = std::fs::read_dir(home.join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    profiles.sort();
    Disk { captures, profiles }
}

/// The block a capture tap fills: the routing grid's pick when it's a
/// capture block, else the module's block in the playing scene.
fn target_block(rig: &Rig, module: &str) -> Option<String> {
    let profile = rig.profile.peek();
    let blocks = rig::blocks(&profile);
    let is_capture = |id: &str| blocks.iter().any(|b| b.id == id && b.kind == signal::BlockKind::Signal("nam".into()));
    rig.selected
        .peek()
        .clone()
        .filter(|id| is_capture(id))
        .or_else(|| block_of_module(module).filter(|id| is_capture(id)).map(str::to_owned))
}

fn short(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    stem
}

fn things(kind: &Kind, rig: &Rig, disk: &Disk) -> Vec<Thing> {
    let guard = rig.profile.read();
    let profile: &signal_performance::Profile = &guard;
    match kind {
        Kind::Patches => profile
            .stacks
            .iter()
            .flat_map(|stack| {
                stack.patches.iter().map(move |patch| Thing {
                    group: stack.name.clone(),
                    state: (profile.playing.stack == stack.id && profile.playing.patch == patch.id).then_some(State::Playing),
                    ..Thing::new(rig::patch_id(&stack.id.0, &patch.id.0), patch.name.clone(), stack.colour.clone())
                })
            })
            .collect(),
        Kind::Profiles => disk
            .profiles
            .iter()
            .map(|name| Thing {
                state: (*name == profile.name).then_some(State::Playing),
                profile_mark: true,
                ..Thing::new(name.clone(), name.clone(), name_colour(name))
            })
            .collect(),
        Kind::Module(m) => {
            let playing: Vec<signal::Block> = rig::blocks(&profile);
            let in_patch = |path: &Path| playing.iter().filter(|b| b.state.as_deref() == Some(&*path.display().to_string())).map(rig::block_name).next();
            let everywhere = |path: &Path| {
                profile
                    .stacks
                    .iter()
                    .flat_map(|s| s.patches.iter())
                    .filter(|p| p.chain.lanes.iter().flat_map(|l| &l.blocks).any(|b| b.state.as_deref() == Some(&*path.display().to_string())))
                    .map(|p| p.name.clone())
                    .collect::<Vec<_>>()
            };
            disk.captures
                .iter()
                .filter(|(folder, _)| module_of_folder(folder) == *m)
                .map(|(folder, path)| {
                    let here = in_patch(path);
                    let scenes = everywhere(path);
                    Thing {
                        group: folder.clone(),
                        from: match (&here, scenes.is_empty()) {
                            (Some(block), _) => format!("{block} · {}", scenes.join(", ")),
                            (None, false) => scenes.join(", "),
                            (None, true) => String::new(),
                        },
                        state: if here.is_some() {
                            Some(State::Playing)
                        } else if !scenes.is_empty() {
                            Some(State::In)
                        } else {
                            None
                        },
                        ..Thing::new(path.display().to_string(), short(path), module_colour(m))
                    }
                })
                .collect()
        }
    }
}

/// Whether a tap on one of `kind`'s things does anything now.
fn applies(kind: &Kind, rig: &Rig) -> bool {
    match kind {
        Kind::Patches | Kind::Profiles => true,
        Kind::Module(m) => target_block(rig, m).is_some(),
    }
}

fn apply(rig: &Rig, kind: &Kind, t: &Thing) {
    match kind {
        Kind::Patches => {
            if let Some((stack, patch)) = t.id.split_once('/') {
                rig.play_patch(&signal_performance::StackId(stack.into()), &signal_performance::PatchId(patch.into()));
            }
        }
        Kind::Profiles => {
            if t.state.is_none() {
                rig.say(format!("Another profile loads at start: signal-live --profile \"{}\"", t.name));
            }
        }
        Kind::Module(m) => match target_block(rig, m) {
            Some(block) => {
                if let Err(why) = rig.set_capture(&block, Path::new(&t.id)) {
                    tracing::warn!(%why, "the capture wasn't swapped in");
                    rig.say(format!("Not swapped: {why}"));
                }
            }
            None => rig.say(format!("No {m} block in this scene")),
        },
    }
}

/// Where a routing pick points the browser (old `focus_for`): a capture
/// block's module.
pub fn focus_for(block: &signal::Block) -> Option<Kind> {
    if block.kind != signal::BlockKind::Signal("nam".into()) {
        return None;
    }
    let folder = block.state.as_deref().and_then(|p| Path::new(p).parent()?.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
    match module_of_folder(&folder) {
        "Amp" => Some(Kind::Module("Amp")),
        "Drive" => Some(Kind::Module("Drive")),
        _ => Some(Kind::Module("Captures")),
    }
}

#[component]
pub fn Browser(on_close: Option<EventHandler<()>>) -> Element {
    let rig = use_context::<Rig>();
    let disk = use_hook(read_disk);
    // Opens on the picked block's kind (old `focus_for`), else Patches.
    let mut kind_id = use_signal(|| Kind::Patches.id());
    let picked = rig.selected.read().clone();
    let mut focused = use_signal(|| None::<String>);
    if *focused.peek() != picked {
        focused.set(picked.clone());
        let profile = rig.profile.peek();
        if let Some(kind) = picked.and_then(|id| rig::blocks(&profile).into_iter().find(|b| b.id == id)).as_ref().and_then(focus_for) {
            kind_id.set(kind.id());
        }
    }
    let mut query = use_signal(String::new);
    let mut searching = use_signal(|| false);
    let kind = KINDS.iter().find(|k| k.id() == kind_id()).cloned().unwrap_or(Kind::Patches);
    let raw = query();
    let q = raw.trim().to_lowercase();
    let search_open = searching() || !q.is_empty();
    let search_field = rsx! {
        label { style: "flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 12px; border-radius: {R}; background: {FILL};",
            SearchGlyph { size: 15, colour: INK_3 }
            input {
                autofocus: true,
                onmounted: move |e| {
                    let el = e.data();
                    spawn(async move {
                        let _ = el.set_focus(true).await;
                    });
                },
                value: "{query}",
                placeholder: "Search everything",
                style: "flex: 1; min-width: 0; height: 100%; border: none; background: transparent; color: {INK}; font-size: 15px; font-family: {FONT};",
                oninput: move |e| query.set(e.value()),
            }
        }
        button {
            style: "height: 44px; padding: 0 10px; flex-shrink: 0; border: none; background: transparent; font-size: 14px; font-weight: 650; color: {INK_2}; font-family: {FONT}; cursor: pointer;",
            onclick: move |_| {
                query.set(String::new());
                searching.set(false);
            },
            "Cancel"
        }
    };
    let items = things(&kind, &rig, &disk);
    let can = applies(&kind, &rig);
    rsx! {
        div {
            style: "height: 100%; min-height: 0; display: flex; flex-direction: column; background: {MAIN}; font-family: {FONT}; color: {INK};",
            div { style: "flex-shrink: 0; height: {HEADER_H}px; display: flex; flex-direction: column; justify-content: center; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                div { style: "display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 4px 0 12px;",
                    if search_open {
                        span { style: "flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px;", {search_field} }
                    } else {
                        span { style: "flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 7px; white-space: nowrap; overflow: hidden;",
                            span { style: "font-size: 15px; font-weight: 700;", "{kind.label()}" }
                        }
                        button {
                            "aria-label": "Search",
                            style: "width: 44px; height: 44px; flex-shrink: 0; border: none; background: transparent; display: flex; align-items: center; justify-content: center; cursor: pointer;",
                            onclick: move |_| searching.set(true),
                            SearchGlyph { size: 17, colour: INK_2 }
                        }
                    }
                    if let Some(close) = on_close {
                        button {
                            "aria-label": "Close the browser",
                            style: "width: 44px; height: 44px; border: none; background: transparent; display: flex; align-items: center; justify-content: center; cursor: pointer;",
                            onclick: move |_| close.call(()),
                            svg { width: "13", height: "13", view_box: "0 0 12 12",
                                path { d: "M2 2l8 8M10 2l-8 8", stroke: INK_3, stroke_width: "1.6", stroke_linecap: "round" }
                            }
                        }
                    }
                }
            }
            div { style: "flex: 1; min-height: 0; display: flex;",
                nav { style: "width: 188px; flex-shrink: 0; overflow-y: scroll; border-right: {RULE_LINE}; padding-bottom: 12px; box-sizing: border-box;",
                    for (gi, group) in ["Sounds", "Modules"].iter().enumerate() {
                        div { key: "{gi}",
                            div { style: "padding: 14px 16px 4px; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; color: {INK_3};", "{group}" }
                            for k in KINDS.iter().filter(|k| k.group() == *group).cloned() {
                                KindRow { key: "{k.id()}", kind: k.clone(), on: q.is_empty() && k.id() == kind_id(), items: things(&k, &rig, &disk), onclick: {
                                    let id = k.id();
                                    move |_| {
                                        kind_id.set(id.clone());
                                        query.set(String::new());
                                    }
                                } }
                            }
                        }
                    }
                }
                div { key: "{kind.id()}", style: "position: relative; flex: 1; min-width: 0; overflow-y: scroll; display: flex; flex-direction: column;",
                    if !q.is_empty() {
                        SearchResults { disk: disk.clone(), q: q.clone(), raw: raw.clone() }
                    } else {
                        ThingList { kind: kind.clone(), items, applies: can }
                    }
                }
            }
        }
    }
}

#[component]
fn SearchGlyph(size: u32, colour: &'static str) -> Element {
    rsx! {
        svg { width: "{size}", height: "{size}", view_box: "0 0 16 16", style: "flex-shrink: 0;",
            circle { cx: "7", cy: "7", r: "4.8", fill: "none", stroke: colour, stroke_width: "1.6" }
            path { d: "M10.6 10.6 14 14", stroke: colour, stroke_width: "1.6", stroke_linecap: "round" }
        }
    }
}

/// A kind in the rail: its colour as a swatch, lifted and set bolder when
/// open, and what is in use there now.
#[component]
fn KindRow(kind: Kind, on: bool, items: Vec<Thing>, onclick: EventHandler<MouseEvent>) -> Element {
    let colour = kind.colour();
    let cur = items.iter().find(|i| i.state == Some(State::Playing));
    let label = cur.map(|c| c.name.clone());
    let bg = if on { UP } else { CLEAR };
    let sub_ink = INK_3.to_string();
    rsx! {
        button {
            style: "position: relative; width: 100%; box-sizing: border-box; min-height: {pick(label.is_some(), 56, 48)}px; display: flex; align-items: center; justify-content: flex-start; gap: 12px; padding: 4px 14px 4px 16px; border: none; border-bottom: 1px solid {RULE}; text-align: left; background: {bg}; color: {INK}; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| onclick.call(e),
            span { style: "width: 8px; height: 8px; border-radius: 2px; flex-shrink: 0; background: {colour};" }
            span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px;",
                span { style: "font-size: 16px; font-weight: {pick(on, 750, 560)}; color: {pick(on, INK, INK_2)};", "{kind.label()}" }
                if let Some(l) = label.clone() {
                    span { style: "display: flex; align-items: center; gap: 5px; min-width: 0; font-size: 12px; font-weight: 600; color: {sub_ink};",
                        span { style: "white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{l}" }
                    }
                }
            }
        }
    }
}

/// A kind's things as rows, under their group's heading (a patch's stack,
/// a capture's folder).
#[component]
fn ThingList(kind: Kind, items: Vec<Thing>, applies: bool) -> Element {
    let mut last = String::new();
    let rows: Vec<(Option<String>, Thing)> = items
        .into_iter()
        .map(|i| {
            let head = (!i.group.is_empty() && i.group != last).then(|| i.group.clone());
            if !i.group.is_empty() {
                last = i.group.clone();
            }
            (head, i)
        })
        .collect();
    let empty = rows.is_empty().then(|| format!("No {} yet", kind.label().to_lowercase()));
    rsx! {
        div { style: "padding-bottom: 16px;",
            if let Some(t) = empty {
                div { style: "padding: 28px 16px; text-align: center; font-size: 15px; font-weight: 560; color: {INK_3};", "{t}" }
            }
            for (head, i) in rows.into_iter() {
                div { key: "{i.id}",
                    if let Some(h) = head {
                        div { style: "display: flex; align-items: center; gap: 8px; padding: 14px 16px 6px;",
                            span { style: "width: 9px; height: 9px; border-radius: 2px; background: {tape_mark(&h)};" }
                            span { style: "font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; color: {INK_2};", "{h}" }
                        }
                    }
                    Row { kind: kind.clone(), item: i.clone(), sub: i.from.clone(), applies }
                }
            }
        }
    }
}

/// One thing: its mark, its name, where it's used, its state.
#[component]
fn Row(kind: Kind, item: Thing, sub: String, applies: bool) -> Element {
    let rig = use_context::<Rig>();
    let on = item.state.is_some();
    let bar = LIVE.to_string();
    let state_label = match item.state {
        Some(State::Playing) => "Playing",
        Some(State::In) => "In",
        None => "",
    };
    let state_ink = LIVE.to_string();
    let mark = if item.colour == TAPE_GAFFER { INK_3.to_string() } else { item.colour.clone() };
    let weight = if on { 700 } else { 560 };
    let (k2, i2) = (kind.clone(), item.clone());
    rsx! {
        button {
            disabled: !applies,
            style: "position: relative; width: 100%; box-sizing: border-box; min-height: 56px; display: flex; align-items: center; justify-content: flex-start; gap: 12px; padding: 6px 16px; border: none; text-align: left; background: {pick(on, \"rgba(255,255,255,0.06)\", CLEAR)}; color: {INK}; font-family: {FONT}; cursor: {pick(applies, \"pointer\", \"default\")};",
            onclick: move |_| apply(&rig, &k2, &i2),
            if on {
                span { style: "position: absolute; left: 0; top: 10px; bottom: 10px; width: 3px; border-radius: 2px; background: {bar};" }
            }
            span { style: "width: 18px; display: flex; justify-content: center; flex-shrink: 0;",
                if item.profile_mark {
                    ProfileIcon { name: item.name.clone(), colour: item.colour.clone(), size: 16 }
                } else {
                    span { style: "width: 10px; height: 10px; border-radius: 3px; background: {mark};" }
                }
            }
            span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px;",
                span { style: "font-size: 16px; font-weight: {weight}; color: {INK}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{item.name}" }
                if !sub.is_empty() {
                    span { style: "font-size: 13px; color: {INK_3}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{sub}" }
                }
            }
            if on {
                span { style: "flex-shrink: 0; display: flex; align-items: center; gap: 5px; font-size: 12px; font-weight: 700; color: {state_ink};",
                    if item.state == Some(State::In) { OverrideIcon { colour: INK_3.to_string(), size: 11 } }
                    "{state_label}"
                }
            }
        }
    }
}

#[component]
fn SearchResults(disk: Disk, q: String, raw: String) -> Element {
    let rig = use_context::<Rig>();
    let found: Vec<(Kind, Thing)> = KINDS
        .iter()
        .flat_map(|k| {
            things(k, &rig, &disk)
                .into_iter()
                .filter(|i| i.name.to_lowercase().contains(&q) || i.group.to_lowercase().contains(&q))
                .map(move |i| (k.clone(), i))
                .collect::<Vec<_>>()
        })
        .collect();
    rsx! {
        if found.is_empty() {
            div { style: "padding: 32px 16px; font-size: 14px; color: {INK_3}; text-align: center; line-height: 1.4;", "Nothing called “{raw}”." }
        }
        for (n, (k, i)) in found.into_iter().enumerate() {
            {
                let sub = if i.from.is_empty() { k.label() } else { format!("{} · {}", k.label(), i.from) };
                let can = applies(&k, &rig);
                rsx! { Row { key: "{n}", kind: k.clone(), item: i.clone(), sub, applies: can } }
            }
        }
    }
}

/// The rail's right-hand rule.
const RULE_LINE: &str = "1px solid #222228"; // RULE

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capture_block_opens_its_module_and_folders_map_to_modules() {
        assert_eq!(module_of_folder("Aguilar Tone Hammer"), "Amp");
        assert_eq!(module_of_folder("JHS Kilt"), "Drive");
        assert_eq!(module_of_folder("Darkglass"), "Captures");
        let mut kilt = signal::Block::signal("kilt", "nam");
        kilt.state = Some("/x/captures/JHS Kilt/fuzz.nam".into());
        assert_eq!(focus_for(&kilt), Some(Kind::Module("Drive")));
        assert_eq!(focus_for(&signal::Block::signal("eq", "eq")), None);
    }
}
