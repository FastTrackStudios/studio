//! The browser: old Signal's tablet `browser.rs` (`Browser`, `KindRow`,
//! `ThingList`, `Row`, `PresetColumns`, `Variation`, `SearchResults`,
//! `SearchGlyph`), its markup and styles kept, wide layout: the kinds down
//! the left, each saying what's in use there, the open kind's things on
//! the right, and a search across everything. What it lists is the rig's
//! files' (Signal's home), read as it opens:
//!
//!   Patches    every stack's patches: a tap plays it
//!   Profiles   the profiles saved in Signal's home: the loaded one marked;
//!              a tap on another lists its patches to take into this one
//!              (into a stack, or a new stack: `take`)
//!   Modules    each module's presets (Core, Amp, Drive, Time, Delay,
//!              Reverb…), a preset's variations beside it (old Signal's
//!              preset columns): a tap puts the variation's blocks on the
//!              playing patch, adding any it hasn't
//!   Blocks     each kind's block presets (Delay, Reverb, Comp…): a tap
//!              puts it on the picked block, else the patch's block of
//!              that kind, else on a new one
//!   Captures   the capture folders, by the module that plays them (an
//!              amp's folder under Amp, a pedal's under Drive, from what
//!              the profile and the module presets play): a tap puts the
//!              capture in the picked capture block, else the patch's
//!              block of that module
//!
//! Every edit goes on the playing patch through the rig ([`Rig`]): in the
//! profile, saved, and on the rig.
//!
//! Every kind, preset and thing carries a `data-` mark a script (and
//! `signal shot --click`) can name: `data-browser-kind` (`Time`,
//! `block-delay`, `captures-amp`, `patches`), `data-browser-preset`
//! (a preset's name as a slug) and `data-browser-thing` (a thing's full
//! name as a slug: `ambience-hall`).
//!
//! Cut from old Signal's: songs and setlists, the song filters, the part /
//! stack / preset targets and their Clear and step buttons, the chips of
//! what a variation loads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use dioxus::prelude::*;

use super::colors::{TAPE_GAFFER, name_colour, tape_mark};
use super::marks::{OverrideIcon, ProfileIcon, module_colour};
use super::tokens::*;
use crate::library::{self, slug, split_name};
use crate::{adapter::Rig, rig};
use signal_performance::blocks::starters;

/// Old Signal's: below this width the preset columns are steps (presets,
/// then a preset's variations).
const COLUMNS_NARROW_W: f64 = 480.0;
const RULE_LINE: &str = "1px solid #222228";

// ── The kinds and their things ─────────────────────────────────────────────

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Patches,
    Profiles,
    /// A module's presets (`Time`).
    Module(String),
    /// A new block of each kind that needs no file.
    New,
    /// A kind of block's presets (`delay`).
    Block(String),
    /// The capture folders of a module (`Amp`, `Drive`, `Captures`).
    Captures(String),
}

impl Kind {
    /// What a script calls it (`data-browser-kind`).
    pub fn id(&self) -> String {
        match self {
            Self::Patches => "patches".into(),
            Self::Profiles => "profiles".into(),
            Self::Module(m) => m.clone(),
            Self::New => "new".into(),
            Self::Block(b) => format!("block-{b}"),
            Self::Captures(m) => format!("captures-{}", m.to_lowercase()),
        }
    }
    fn label(&self) -> String {
        match self {
            Self::Patches => "Patches".into(),
            Self::Profiles => "Profiles".into(),
            Self::Module(m) => m.clone(),
            Self::New => "New".into(),
            Self::Block(b) if b == "eq" => "EQ".into(),
            Self::Block(b) if b == "nam" => "Capture levels".into(),
            Self::Block(b) => {
                let mut c = b.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            }
            Self::Captures(m) if m == "Captures" => "Other".into(),
            Self::Captures(m) => m.clone(),
        }
    }
    fn group(&self) -> &'static str {
        match self {
            Self::Patches | Self::Profiles => "Sounds",
            Self::Module(_) => "Modules",
            Self::New | Self::Block(_) => "Blocks",
            Self::Captures(_) => "Captures",
        }
    }
    fn colour(&self) -> String {
        match self {
            Self::Patches => "#38bdf8".into(),
            Self::Profiles => "#a78bfa".into(),
            Self::Module(m) | Self::Captures(m) => module_colour(m).into(),
            Self::New => INK_2.into(),
            Self::Block(b) => block_colour(b).into(),
        }
    }
}

/// A block kind's colour: its module's.
fn block_colour(kind: &str) -> &'static str {
    match kind {
        "delay" => module_colour("Delay"),
        "reverb" => module_colour("Reverb"),
        "nam" | "saturation" => module_colour("Drive"),
        "comp" | "gate" | "limiter" => module_colour("Core"),
        _ => INK_2,
    }
}

const GROUPS: [&str; 5] = ["Sounds", "Modules", "Blocks", "Captures", ""];

#[derive(Clone, PartialEq, Debug)]
enum State {
    Playing,
    In,
}

#[derive(Clone, PartialEq, Debug)]
struct Thing {
    /// What applying it needs: a `stack/patch`, a profile's name, a
    /// preset's full name, a capture's path.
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
        Self {
            id: id.into(),
            name: name.into(),
            from: String::new(),
            colour: colour.into(),
            state: None,
            group: String::new(),
            profile_mark: false,
        }
    }
}

/// What the browser lists from: the rig's files, read once as it opens.
#[derive(Clone, PartialEq, Debug, Default)]
struct Disk {
    /// `(folder, path)` of every `.nam` under `captures/`.
    captures: Vec<(String, PathBuf)>,
    profiles: Vec<String>,
    /// Each module's presets' names, modules in old Signal's order.
    modules: Vec<(String, Vec<String>)>,
    /// Each block kind's presets' names.
    blocks: Vec<(String, Vec<String>)>,
    /// Each capture folder's module (`Amp`, `Drive`, `Captures`).
    folders: BTreeMap<String, String>,
}

fn read_disk(files: &dyn signal_performance::RigFiles, profile: &signal_performance::Profile) -> Disk {
    let captures: Vec<(String, PathBuf)> = files
        .captures()
        .into_iter()
        .map(|(folder, path)| (folder, PathBuf::from(path)))
        .collect();
    let modules: Vec<(String, Vec<String>)> = library::module_order(files.modules())
        .into_iter()
        .map(|m| (m.clone(), files.module_presets(&m)))
        .collect();
    let blocks = files.preset_kinds().into_iter().map(|k| (k.clone(), files.presets(&k))).collect();
    // The amps' and pedals' module presets say which folder is whose.
    let players: Vec<(String, signal_performance::presets::ModulePreset)> = modules
        .iter()
        .filter(|(m, _)| m == "Amp" || m == "Drive")
        .flat_map(|(m, names)| {
            names
                .iter()
                .filter_map(|n| files.load_module_preset(m, n).ok())
                .map(|p| (m.clone(), p))
                .collect::<Vec<_>>()
        })
        .collect();
    let folders = library::folder_modules(profile, &players);
    Disk {
        captures,
        profiles: files.profiles(),
        modules,
        blocks,
        folders,
    }
}

/// The kinds there are, in the rail's order.
fn kinds(disk: &Disk) -> Vec<Kind> {
    let mut out = vec![Kind::Patches, Kind::Profiles];
    out.extend(disk.modules.iter().map(|(m, _)| Kind::Module(m.clone())));
    out.push(Kind::New);
    out.extend(disk.blocks.iter().map(|(b, _)| Kind::Block(b.clone())));
    let mut capture_modules: Vec<String> = Vec::new();
    for (folder, _) in &disk.captures {
        let m = module_of_folder(disk, folder);
        if !capture_modules.contains(&m) {
            capture_modules.push(m);
        }
    }
    capture_modules.sort_by_key(|m| (m == "Captures", m.clone()));
    out.extend(capture_modules.into_iter().map(Kind::Captures));
    out
}

fn module_of_folder(disk: &Disk, folder: &str) -> String {
    disk.folders.get(folder).cloned().unwrap_or_else(|| "Captures".to_owned())
}

/// The block a capture tap fills: the routing grid's pick when it's a
/// capture block, else the playing patch's first capture block of that
/// module (the amp's `amp`, a pedal's `drive-1`).
fn target_block(rig: &Rig, module: &str) -> Option<String> {
    let profile = rig.profile.peek();
    let blocks = rig::blocks(&profile);
    let is_capture = |b: &signal::Block| b.kind == signal::BlockKind::Signal("nam".into());
    let picked = rig
        .selected
        .peek()
        .clone()
        .filter(|id| blocks.iter().any(|b| b.id == *id && is_capture(b)));
    picked.or_else(|| {
        blocks
            .iter()
            .filter(|b| is_capture(b))
            .find(|b| match module {
                "Amp" => b.id.starts_with("amp"),
                "Drive" => !b.id.starts_with("amp"),
                _ => true,
            })
            .map(|b| b.id.clone())
    })
}

fn short(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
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
            let applied = rig.modules_applied.read().get(m).cloned();
            disk.modules
                .iter()
                .filter(|(each, _)| each == m)
                .flat_map(|(_, names)| names.iter())
                .map(|name| {
                    let (preset, variation) = split_name(name);
                    Thing {
                        group: preset.to_owned(),
                        state: (applied.as_deref() == Some(name.as_str())).then_some(State::Playing),
                        ..Thing::new(name.clone(), variation.to_owned(), module_colour(m))
                    }
                })
                .collect()
        }
        Kind::New => starters()
            .into_iter()
            .map(|(kind, block)| {
                let colour = if let signal::BlockKind::Signal(kind) = &block.kind {
                    block_colour(kind)
                } else {
                    INK_2
                };
                Thing::new(kind, block.name, colour)
            })
            .collect(),
        Kind::Block(b) => {
            let applied = rig.applied.read();
            disk.blocks
                .iter()
                .filter(|(each, _)| each == b)
                .flat_map(|(_, names)| names.iter())
                .map(|name| {
                    let on: Vec<String> = applied
                        .iter()
                        .filter(|(_, (n, _))| n == name)
                        .map(|(block, _)| block.clone())
                        .collect();
                    Thing {
                        from: on.join(", "),
                        state: (!on.is_empty()).then_some(State::Playing),
                        ..Thing::new(name.clone(), name.clone(), block_colour(b))
                    }
                })
                .collect()
        }
        Kind::Captures(m) => {
            let playing: Vec<signal::Block> = rig::blocks(profile);
            let in_patch = |path: &Path| {
                playing
                    .iter()
                    .filter(|b| b.state.as_deref() == Some(&*path.display().to_string()))
                    .map(rig::block_name)
                    .next()
            };
            let everywhere = |path: &Path| {
                profile
                    .stacks
                    .iter()
                    .flat_map(|s| s.patches.iter())
                    .filter(|p| {
                        p.chain
                            .lanes
                            .iter()
                            .flat_map(|l| &l.blocks)
                            .any(|b| b.state.as_deref() == Some(&*path.display().to_string()))
                    })
                    .map(|p| p.name.clone())
                    .collect::<Vec<_>>()
            };
            disk.captures
                .iter()
                .filter(|(folder, _)| module_of_folder(disk, folder) == *m)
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

/// Profile `name`'s patches in a menu at `(x, y)`; one picked, where it
/// goes in the profile loaded, then it taken there (played at once).
fn take_from(rig: &Rig, host: Option<signal_widgets::PopupHost>, name: &str, x: f64, y: f64) {
    let source = match rig.live.files.load_profile(name) {
        Ok(source) => source,
        Err(why) => return rig.say(format!("{name} didn't open: {why}")),
    };
    let rig = rig.clone();
    let items = super::take::source_items(&source);
    super::menu::open_menu(
        host,
        x,
        y,
        items,
        EventHandler::new(move |picked: super::menu::Picked| {
            let Some((from, patch)) = super::take::source_picked(&source, &picked) else {
                return;
            };
            let (from, patch, loaded, rig) = (from.clone(), patch.clone(), rig.profile.peek().clone(), rig.clone());
            let targets = super::take::target_items(&loaded, &from, &patch);
            super::menu::open_menu(
                host,
                x,
                y,
                targets,
                EventHandler::new(move |picked: super::menu::Picked| {
                    let Some(edit) = super::take::target_picked(&loaded, &from, &patch, &picked) else {
                        return;
                    };
                    if let Ok(made) = rig.edit_profile(edit)
                        && let (Some(stack), Some(patch)) = (made.stack, made.patch)
                    {
                        rig.play_patch(&stack, &patch);
                    }
                }),
            );
        }),
    );
}

fn apply(rig: &Rig, kind: &Kind, t: &Thing) {
    match kind {
        Kind::Patches => {
            if let Some((stack, patch)) = t.id.split_once('/') {
                rig.play_patch(
                    &signal_performance::StackId(stack.into()),
                    &signal_performance::PatchId(patch.into()),
                );
            }
        }
        Kind::Profiles => {
            if t.state.is_none() {
                rig.say(format!("Another profile loads at start: signal --profile \"{}\"", t.name));
            }
        }
        Kind::Module(m) => rig.try_out(&t.name, |rig| rig.apply_module_preset(m, &t.id)),
        Kind::New => {
            if let Some((_, block)) = starters().into_iter().find(|(kind, _)| *kind == t.id) {
                rig.try_out(&t.name, |rig| {
                    rig.place_block(block);
                });
            }
        }
        Kind::Block(b) => rig.try_out(&t.name, |rig| rig.apply_block_preset_to_patch(b, &t.id)),
        Kind::Captures(m) => rig.try_out(&t.name, |rig| {
            match target_block(rig, m).filter(|_| rig.filling.peek().is_none() && rig.replacing.peek().is_none()) {
                Some(block) => {
                    if let Err(why) = rig.set_capture(&block, Path::new(&t.id)) {
                        tracing::warn!(%why, "the capture wasn't swapped in");
                        rig.say(format!("Not swapped: {why}"));
                    }
                }
                None => {
                    let id = signal_performance::presets::module_blocks(m).first().copied().unwrap_or("amp");
                    rig.fill_with_capture(id, &t.id);
                }
            }
        }),
    }
}

/// Where a routing pick points the browser (old `focus_for`): a capture
/// block's folder's module, else the block's kind's presets.
fn focus_for(block: &signal::Block, disk: &Disk) -> Option<Kind> {
    let signal::BlockKind::Signal(kind) = &block.kind else {
        return None;
    };
    if kind == "nam" {
        let folder = block
            .state
            .as_deref()
            .and_then(|p| Path::new(p).parent()?.file_name().map(|f| f.to_string_lossy().into_owned()))
            .unwrap_or_default();
        return Some(Kind::Captures(module_of_folder(disk, &folder)));
    }
    disk.blocks.iter().any(|(k, _)| k == kind).then(|| Kind::Block(kind.clone()))
}

/// Measure `el`'s width into `width`: asked again for a moment while it
/// has none yet (mounted, not laid out).
fn measure(el: Rc<MountedData>, mut width: Signal<Option<f64>>) {
    spawn(async move {
        for _ in 0..10 {
            if let Ok(r) = el.get_client_rect().await
                && r.width() > 0.0
            {
                if *width.peek() != Some(r.width()) {
                    width.set(Some(r.width()));
                }
                return;
            }
            futures_timer::Delay::new(std::time::Duration::from_millis(30)).await;
        }
    });
}

#[component]
pub fn Browser(on_close: Option<EventHandler<()>>) -> Element {
    let rig = use_context::<Rig>();
    let disk = use_hook(|| read_disk(&*rig.live.files, &rig.profile.peek()));
    let all = kinds(&disk);
    // Opens on the picked block's kind (old `focus_for`), else Patches.
    let mut kind_id = use_signal(|| Kind::Patches.id());
    let picked = rig.selected.read().clone();
    let mut focused = use_signal(|| None::<String>);
    if *focused.peek() != picked {
        focused.set(picked.clone());
        let profile = rig.profile.peek();
        if let Some(kind) = picked
            .and_then(|id| rig::blocks(&profile).into_iter().find(|b| b.id == id))
            .and_then(|b| focus_for(&b, &disk))
        {
            kind_id.set(kind.id());
        }
    }
    // A slot waits for a capture: its folders.
    let mut waited = use_signal(|| false);
    let waits = rig.filling.read().is_some();
    if *waited.peek() != waits {
        waited.set(waits);
        if waits {
            kind_id.set(Kind::Captures("Amp".into()).id());
        }
    }
    // Another block for the one picked: blocks only, new ones first.
    let replaces = rig.replacing.read().is_some();
    let mut replaced = use_signal(|| false);
    if *replaced.peek() != replaces {
        replaced.set(replaces);
        if replaces {
            kind_id.set(Kind::New.id());
        }
    }
    let all: Vec<Kind> = all
        .into_iter()
        .filter(|kind| {
            !replaces
                || match kind {
                    Kind::New | Kind::Captures(_) => true,
                    Kind::Block(kind) => kind != "nam",
                    _ => false,
                }
        })
        .collect();
    let mut replacing = rig.replacing;
    use_drop(move || replacing.set(None));
    let mut query = use_signal(String::new);
    let mut searching = use_signal(|| false);
    let kind = all.iter().find(|k| k.id() == kind_id()).cloned().unwrap_or(Kind::Patches);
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
    let columns = matches!(kind, Kind::Module(_));
    rsx! {
        div {
            "data-browser": "",
            style: "height: 100%; min-height: 0; display: flex; flex-direction: column; background: {MAIN}; font-family: {FONT}; color: {INK};",
            div { style: "flex-shrink: 0; height: {HEADER_H}px; display: flex; flex-direction: column; justify-content: center; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                div { style: "display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 4px 0 12px;",
                    if search_open {
                        span { style: "flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px;", {search_field} }
                    } else {
                        span { style: "flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 7px; white-space: nowrap; overflow: hidden;",
                            span { style: "font-size: 15px; font-weight: 700;", if replaces { "Replace" } else { "{kind.label()}" } }
                        }
                        button {
                            "aria-label": "Search",
                            "data-browser-search": "",
                            style: "width: 44px; height: 44px; flex-shrink: 0; border: none; background: transparent; display: flex; align-items: center; justify-content: center; cursor: pointer;",
                            onclick: move |_| searching.set(true),
                            SearchGlyph { size: 17, colour: INK_2 }
                        }
                    }
                    if let Some(close) = on_close {
                        button {
                            "aria-label": "Close the browser",
                            "data-browser-close": "",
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
                    for (gi, group) in GROUPS.iter().filter(|g| all.iter().any(|k| k.group() == **g)).enumerate() {
                        div { key: "{gi}",
                            div { style: "padding: 14px 16px 4px; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; color: {INK_3};", "{group}" }
                            for k in all.iter().filter(|k| k.group() == *group).cloned() {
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
                        SearchResults { disk: disk.clone(), kinds: all.clone(), q: q.clone(), raw: raw.clone() }
                    } else if columns {
                        PresetColumns { kind: kind.clone(), items }
                    } else {
                        ThingList { kind: kind.clone(), items }
                    }
                }
            }
            TryBar {}
        }
    }
}

/// What's being tried, over the list's foot: the patch before it and with
/// it, one press apart, then Keep or Cancel.
#[component]
fn TryBar() -> Element {
    let rig = use_context::<Rig>();
    let Some(now) = rig.trying.read().clone() else { return rsx! {} };
    let side = |on: bool| {
        format!(
            "height: {HIT}px; padding: 0 16px; border: none; border-radius: {R}; background: {}; color: {}; font-family: {FONT}; font-size: 14px; font-weight: 650; cursor: pointer;",
            pick(on, LIVE, FILL),
            pick(on, ON_LIVE, INK)
        )
    };
    let (before, after, cancel, keep) = (rig.clone(), rig.clone(), rig.clone(), rig);
    rsx! {
        div { "data-trying": "{now.named}", "data-trying-before": "{now.before_heard}",
            style: "flex-shrink: 0; display: flex; align-items: center; gap: 8px; padding: 8px 12px; border-top: 1px solid {RULE}; background: {SHEET_2};",
            button { "data-try": "before", "aria-pressed": "{now.before_heard}", style: side(now.before_heard), onclick: move |_| before.compare(true), "Before" }
            button { "data-try": "after", "aria-pressed": "{!now.before_heard}", style: side(!now.before_heard), onclick: move |_| after.compare(false), "After" }
            span { style: "flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; font-size: 14px; color: {INK_2};", "{now.named}" }
            button { "data-try": "cancel", style: side(false), onclick: move |_| cancel.end_try(false), "Cancel" }
            button { "data-try": "keep", style: side(true), onclick: move |_| keep.end_try(true), "Keep" }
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
    let label = cur.map(|c| {
        if c.group.is_empty() || c.group == c.name {
            c.name.clone()
        } else {
            format!("{} · {}", c.group, c.name)
        }
    });
    let bg = if on { UP } else { CLEAR };
    let sub_ink = INK_3.to_string();
    let count = items.len();
    rsx! {
        button {
            "data-browser-kind": "{kind.id()}",
            "data-browser-on": if on { "true" } else { "" },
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
            if !matches!(kind, Kind::Patches | Kind::Profiles) {
                span { style: "flex-shrink: 0; font-size: 12px; font-weight: 600; color: {INK_3};", "{count}" }
            }
        }
    }
}

/// A kind's things as rows, under their group's heading (a patch's stack,
/// a capture's folder).
#[component]
fn ThingList(kind: Kind, items: Vec<Thing>) -> Element {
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
                    Row { kind: kind.clone(), item: i.clone(), sub: i.from.clone() }
                }
            }
        }
    }
}

/// One thing: its mark, its name, where it's used, its state.
#[component]
fn Row(kind: Kind, item: Thing, sub: String) -> Element {
    let rig = use_context::<Rig>();
    let host = signal_widgets::PopupHost::try_use();
    let on = item.state.is_some();
    let bar = LIVE.to_string();
    let state_label = match item.state {
        Some(State::Playing) => "Playing",
        Some(State::In) => "In",
        None => "",
    };
    let state_ink = LIVE.to_string();
    let mark = if item.colour == TAPE_GAFFER {
        INK_3.to_string()
    } else {
        item.colour.clone()
    };
    let weight = if on { 700 } else { 560 };
    let thing = slug(if matches!(kind, Kind::Captures(_)) { &item.name } else { &item.id });
    let (k2, i2) = (kind.clone(), item.clone());
    rsx! {
        button {
            "data-browser-thing": "{thing}",
            "data-browser-playing": if on { "true" } else { "" },
            style: "position: relative; width: 100%; box-sizing: border-box; min-height: 56px; display: flex; align-items: center; justify-content: flex-start; gap: 12px; padding: 6px 16px; border: none; text-align: left; background: {pick(on, \"rgba(255,255,255,0.06)\", CLEAR)}; color: {INK}; font-family: {FONT}; cursor: pointer;",
            onclick: move |e: MouseEvent| {
                // Another profile: its patches to take into this one.
                if k2 == Kind::Profiles && i2.state.is_none() {
                    let at = e.client_coordinates();
                    return take_from(&rig, host, &i2.name, at.x, at.y);
                }
                apply(&rig, &k2, &i2);
            },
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

/// A module's presets on the left; the picked one's variations on the
/// right (old Signal's preset columns). Narrow, the two are steps.
#[component]
fn PresetColumns(kind: Kind, items: Vec<Thing>) -> Element {
    let mut groups: Vec<(String, String, Vec<Thing>)> = Vec::new();
    for i in items {
        match groups.last_mut() {
            Some(g) if g.0 == i.group => g.2.push(i),
            _ => groups.push((i.group.clone(), i.colour.clone(), vec![i])),
        }
    }
    // The preset it opens on, fixed when it opens: the one in use, else the first.
    let in_use = groups
        .iter()
        .find(|g| g.2.iter().any(|i| i.state.is_some()))
        .or_else(|| groups.first())
        .map(|g| g.0.clone());
    let mut picked = use_signal(|| in_use);
    let mut variations = use_signal(|| false);
    let width = use_signal(|| None::<f64>);
    let narrow = width().is_some_and(|w| w < COLUMNS_NARROW_W);
    let current = groups
        .iter()
        .find(|g| Some(&g.0) == picked().as_ref())
        .or_else(|| groups.first())
        .map(|g| g.0.clone());
    let preset = groups.iter().find(|g| Some(&g.0) == current.as_ref()).cloned();
    let show_presets = !narrow || !variations();
    let show_variations = !narrow || variations();
    let empty = groups.is_empty().then(|| format!("No {} presets yet", kind.label()));
    rsx! {
        div {
            style: "flex: 1; min-height: 0; display: flex; border-top: 1px solid {RULE};",
            onmounted: move |e| measure(e.data(), width),
            if let Some(t) = empty {
                div { style: "flex: 1; padding: 28px 16px; text-align: center; font-size: 15px; font-weight: 560; color: {INK_3};", "{t}" }
            }
            if show_presets && !groups.is_empty() {
                div { style: "position: relative; width: {pick(narrow, \"100%\", \"38%\")}; max-width: {pick(narrow, \"none\", \"240px\")}; flex-shrink: 0; overflow-y: auto; border-right: {pick(narrow, \"none\", RULE_LINE)};",
                    for g in groups.iter().cloned() {
                        {
                            let on = Some(&g.0) == current.as_ref();
                            let lit = on && !narrow;
                            let plays = g.2.iter().any(|i| i.state == Some(State::Playing));
                            let name = g.0.clone();
                            let mark = slug(&g.0);
                            rsx! {
                                button {
                                    key: "{g.0}",
                                    "data-browser-preset": "{mark}",
                                    style: "position: relative; width: 100%; min-height: 46px; display: flex; align-items: center; justify-content: flex-start; gap: 8px; padding: 0 12px 0 16px; border: none; text-align: left; background: {pick(lit, UP, CLEAR)}; color: {INK}; font-family: {FONT}; cursor: pointer;",
                                    onclick: move |_| {
                                        picked.set(Some(name.clone()));
                                        variations.set(true);
                                    },
                                    span { style: "flex: 1; min-width: 0; font-size: 15px; font-weight: {pick(on, 700, 560)}; color: {pick(on, INK, INK_2)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{g.0}" }
                                    span { style: "flex-shrink: 0; font-size: 12px; color: {INK_3};", "{g.2.len()}" }
                                    if plays { span { style: "width: 7px; height: 7px; border-radius: 999px; background: {LIVE};" } }
                                    if narrow {
                                        svg { width: "7", height: "12", view_box: "0 0 7 12", style: "flex-shrink: 0;",
                                            path { d: "M1 1l5 5-5 5", fill: "none", stroke: INK_3, stroke_width: "1.5", stroke_linecap: "round", stroke_linejoin: "round" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if show_variations {
                if let Some((name, colour, vars)) = preset.clone() {
                    div { style: "position: relative; flex: 1; min-width: 0; overflow-y: auto;",
                        div { style: "position: sticky; top: 0; z-index: 1; display: flex; align-items: center; gap: 10px; min-height: 48px; padding: 8px 16px 6px; background: {MAIN}; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                            if narrow {
                                button {
                                    "aria-label": "All presets",
                                    "data-browser-back": "",
                                    style: "width: {HIT}px; height: 44px; margin-left: -8px; flex-shrink: 0; border: none; background: transparent; display: flex; align-items: center; justify-content: center; cursor: pointer;",
                                    onclick: move |_| variations.set(false),
                                    svg { width: "9", height: "15", view_box: "0 0 9 15",
                                        path { d: "M7.5 1.5 1.5 7.5l6 6", fill: "none", stroke: INK_2, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round" }
                                    }
                                }
                            }
                            span { style: "width: 10px; height: 10px; border-radius: 3px; background: {colour}; flex-shrink: 0;" }
                            span { style: "flex: 1; min-width: 0; font-size: 17px; font-weight: 750; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{name}" }
                        }
                        for v in vars.into_iter() {
                            Variation { key: "{v.id}", kind: kind.clone(), item: v.clone(), colour: colour.clone() }
                        }
                    }
                }
            }
        }
    }
}

/// One variation: a state glyph and its name. The one in use sits lifted,
/// a bar down its edge.
#[component]
fn Variation(kind: Kind, item: Thing, colour: String) -> Element {
    let rig = use_context::<Rig>();
    let on = item.state.is_some();
    let bg = if on { UP.to_string() } else { CLEAR.to_string() };
    let thing = slug(&item.id);
    let (k2, i2) = (kind.clone(), item.clone());
    rsx! {
        button {
            "data-browser-thing": "{thing}",
            "data-browser-playing": if on { "true" } else { "" },
            style: "position: relative; width: 100%; display: flex; align-items: flex-start; justify-content: flex-start; gap: 12px; min-height: 52px; padding: 12px 16px; border: none; border-bottom: 1px solid {RULE}; text-align: left; background: {bg}; color: {INK}; font-family: {FONT}; cursor: pointer;",
            onclick: move |_| apply(&rig, &k2, &i2),
            if on {
                span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: {LIVE};" }
            }
            span { style: "width: 16px; height: 20px; flex-shrink: 0; display: flex; align-items: center; justify-content: center;",
                if on {
                    span { style: "width: 9px; height: 9px; border-radius: 999px; background: {LIVE};" }
                } else {
                    span { style: "width: 9px; height: 9px; border-radius: 999px; border: 1.5px solid {DIM}; box-sizing: border-box;" }
                }
            }
            span { style: "flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 10px;",
                span { style: "flex: 1; min-width: 0; font-size: 16px; font-weight: {pick(on, 700, 600)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{item.name}" }
                if on {
                    span { style: "font-size: 12px; font-weight: 700; color: {LIVE}; white-space: nowrap;", "Playing" }
                }
            }
        }
    }
}

#[component]
fn SearchResults(disk: Disk, kinds: Vec<Kind>, q: String, raw: String) -> Element {
    let rig = use_context::<Rig>();
    let found: Vec<(Kind, Thing)> = kinds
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
                let sub = match (&k, i.from.is_empty()) {
                    (Kind::Module(m), _) => format!("{m} · {}", i.group),
                    (_, true) => k.label(),
                    (_, false) => format!("{} · {}", k.label(), i.from),
                };
                rsx! { Row { key: "{n}", kind: k.clone(), item: i.clone(), sub } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk() -> Disk {
        Disk {
            captures: vec![
                ("Deluxe".into(), "/c/Deluxe/clean.nam".into()),
                ("King of Tone".into(), "/c/King of Tone/kot.nam".into()),
                ("Loose".into(), "/c/Loose/x.nam".into()),
            ],
            modules: vec![(
                "Time".into(),
                vec!["Ambience · Hall".into(), "Ambience · Room".into(), "Lead · Quarter".into()],
            )],
            blocks: vec![("delay".into(), vec!["Slap".into()]), ("reverb".into(), vec!["Plate".into()])],
            folders: BTreeMap::from([("Deluxe".into(), "Amp".into()), ("King of Tone".into(), "Drive".into())]),
            ..Disk::default()
        }
    }

    #[test]
    fn the_kinds_are_the_modules_the_block_kinds_and_the_capture_folders_by_module() {
        let ids: Vec<String> = kinds(&disk()).iter().map(Kind::id).collect();
        assert_eq!(
            ids,
            [
                "patches",
                "profiles",
                "Time",
                "new",
                "block-delay",
                "block-reverb",
                "captures-amp",
                "captures-drive",
                "captures-captures"
            ]
        );
        assert_eq!(Kind::Captures("Captures".into()).label(), "Other");
        assert_eq!(Kind::Block("eq".into()).label(), "EQ");
    }

    #[test]
    fn a_routing_pick_opens_its_capture_folders_module_or_its_kinds_presets() {
        let disk = disk();
        let mut pedal = signal::Block::signal("drive-1", "nam");
        pedal.state = Some("/c/King of Tone/kot.nam".into());
        assert_eq!(focus_for(&pedal, &disk), Some(Kind::Captures("Drive".into())));
        assert_eq!(
            focus_for(&signal::Block::signal("delay", "delay"), &disk),
            Some(Kind::Block("delay".into()))
        );
        assert_eq!(focus_for(&signal::Block::signal("eq", "eq"), &disk), None);
    }
}
