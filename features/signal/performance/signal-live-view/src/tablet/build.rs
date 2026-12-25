//! Build: the profile made on the screen. The sidebar is the stacks layer
//! (each stack and its patches, each with its ⋯: rename, new, duplicate,
//! move, copy, the patch it opens on, delete); the main area is the patch
//! playing, module by module in the profile's layout (the Worship
//! guitar's when it has none), each module's presets to load and each
//! block a tap from the FX row. Every change is a
//! [`signal_performance::ProfileEdit`] through [`Rig::edit_profile`]:
//! ruled, kept and undoable.
//!
//! What each menu offers and what a pick does are plain functions of the
//! profile ([`stack_items`], [`stack_picked`], [`patch_items`],
//! [`patch_picked`], [`new_preset_items`], [`new_preset_picked`]), tested
//! as gestures.

use dioxus::prelude::*;
use signal_performance::{PatchFrom, Profile, ProfileEdit, free_name, layout};

use super::menu::{Item, MoreButton, Picked, open_naming_under};
use super::routing::{Holds, Place, places};
use super::tokens::*;
use crate::adapter::{NewProfile, Rig};

/// The colours new stacks take in turn (the switches' stack colours).
const STACK_COLOURS: [&str; 6] = ["#38bdf8", "#2563eb", "#f97316", "#ef4444", "#06b6d4", "#a78bfa"];

/// The ids menu items carry.
const RENAME: &str = "rename";
const NEW_PATCH: &str = "new_patch";
const UP: &str = "up";
const DOWN: &str = "down";
const DELETE: &str = "delete";
const DUPLICATE: &str = "duplicate";
const OPENS: &str = "opens";
const MOVE_TO: &str = "move_to:";
const COPY_TO: &str = "copy_to:";
const EMPTY: &str = "empty";
const COPY: &str = "copy";

/// A stack's ⋯ menu.
#[must_use]
pub fn stack_items(profile: &Profile, at: usize) -> Vec<Item> {
    let Some(stack) = profile.stacks.get(at) else { return Vec::new() };
    let others: Vec<String> = profile
        .stacks
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != at)
        .map(|(_, s)| s.name.clone())
        .collect();
    let patches: Vec<&str> = stack.patches.iter().map(|p| p.name.as_str()).collect();
    let stacks: Vec<&str> = profile.stacks.iter().map(|s| s.name.as_str()).collect();
    vec![
        Item::head(stack.name.clone()),
        Item::name(RENAME, "Rename…", stack.name.clone(), "Rename", others),
        Item::name(
            NEW_PATCH,
            "New patch…",
            free_name("New Patch", &patches),
            "Make",
            patches.iter().map(|p| (*p).to_owned()).collect(),
        ),
        Item::name(
            DUPLICATE,
            "Duplicate…",
            free_name(&stack.name, &stacks),
            "Duplicate",
            stacks.iter().map(|s| (*s).to_owned()).collect(),
        ),
        Item::run(UP, "Move up").unless((at == 0).then(|| "It's first".to_owned())),
        Item::run(DOWN, "Move down").unless((at + 1 == profile.stacks.len()).then(|| "It's last".to_owned())),
        Item::Sep,
        Item::delete(DELETE, "Delete stack").unless((profile.stacks.len() < 2).then(|| "A profile keeps one stack".to_owned())),
    ]
}

/// What a pick in stack `at`'s menu does.
#[must_use]
pub fn stack_picked(profile: &Profile, at: usize, picked: &Picked) -> Option<ProfileEdit> {
    let stack = profile.stacks.get(at)?.id.clone();
    Some(match picked.id.as_str() {
        RENAME => ProfileEdit::RenameStack {
            stack,
            name: picked.text.clone(),
        },
        NEW_PATCH => ProfileEdit::NewPatch {
            stack,
            name: picked.text.clone(),
            from: PatchFrom::Empty,
        },
        DUPLICATE => ProfileEdit::DuplicateStack {
            stack,
            name: picked.text.clone(),
        },
        UP => ProfileEdit::MoveStack {
            stack,
            to: at.checked_sub(1)?,
        },
        DOWN => ProfileEdit::MoveStack { stack, to: at + 1 },
        DELETE => ProfileEdit::DeleteStack { stack },
        _ => return None,
    })
}

/// Patch `p` of stack `s`'s ⋯ menu.
#[must_use]
pub fn patch_items(profile: &Profile, s: usize, p: usize) -> Vec<Item> {
    let Some(stack) = profile.stacks.get(s) else { return Vec::new() };
    let Some(patch) = stack.patches.get(p) else { return Vec::new() };
    let others: Vec<String> = stack
        .patches
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != p)
        .map(|(_, q)| q.name.clone())
        .collect();
    let all: Vec<&str> = stack.patches.iter().map(|q| q.name.as_str()).collect();
    let alone = (stack.patches.len() < 2).then(|| "A stack keeps one patch".to_owned());
    let mut items = vec![
        Item::head(patch.name.clone()),
        Item::name(RENAME, "Rename…", patch.name.clone(), "Rename", others),
        Item::name(
            DUPLICATE,
            "Duplicate…",
            free_name(&patch.name, &all),
            "Duplicate",
            all.iter().map(|q| (*q).to_owned()).collect(),
        ),
        Item::run(OPENS, format!("{} opens on it", stack.name)).checked(stack.playing_patch == p),
        Item::run(UP, "Move up").unless((p == 0).then(|| "It's first".to_owned())),
        Item::run(DOWN, "Move down").unless((p + 1 == stack.patches.len()).then(|| "It's last".to_owned())),
    ];
    let elsewhere: Vec<_> = profile.stacks.iter().enumerate().filter(|(i, _)| *i != s).collect();
    if !elsewhere.is_empty() {
        items.push(Item::head("Move or copy to"));
        for (_, other) in &elsewhere {
            items.push(Item::run(format!("{MOVE_TO}{}", other.id.0), format!("Move to {}", other.name)).unless(alone.clone()));
            items.push(Item::run(format!("{COPY_TO}{}", other.id.0), format!("Copy to {}", other.name)));
        }
    }
    items.push(Item::Sep);
    items.push(Item::delete(DELETE, "Delete patch").unless(alone));
    items
}

/// What a pick in patch `p` of stack `s`'s menu does.
#[must_use]
pub fn patch_picked(profile: &Profile, s: usize, p: usize, picked: &Picked) -> Option<ProfileEdit> {
    let st = profile.stacks.get(s)?;
    let (stack, patch) = (st.id.clone(), st.patches.get(p)?.id.clone());
    let to_stack = |prefix: &str| picked.id.strip_prefix(prefix).map(|id| signal_performance::StackId(id.to_owned()));
    Some(match picked.id.as_str() {
        RENAME => ProfileEdit::RenamePatch {
            stack,
            patch,
            name: picked.text.clone(),
        },
        DUPLICATE => ProfileEdit::NewPatch {
            stack: stack.clone(),
            name: picked.text.clone(),
            from: PatchFrom::Copy { stack, patch },
        },
        OPENS => ProfileEdit::OpensOn { stack, patch },
        UP => ProfileEdit::MovePatch {
            stack: stack.clone(),
            patch,
            into: stack,
            to: p.checked_sub(1)?,
            copy: false,
        },
        DOWN => ProfileEdit::MovePatch {
            stack: stack.clone(),
            patch,
            into: stack,
            to: p + 1,
            copy: false,
        },
        DELETE => ProfileEdit::DeletePatch { stack, patch },
        id if id.starts_with(MOVE_TO) => ProfileEdit::MovePatch {
            stack,
            patch,
            into: to_stack(MOVE_TO)?,
            to: usize::MAX,
            copy: false,
        },
        id if id.starts_with(COPY_TO) => ProfileEdit::MovePatch {
            stack,
            patch,
            into: to_stack(COPY_TO)?,
            to: usize::MAX,
            copy: true,
        },
        _ => return None,
    })
}

/// The New preset menu, for the patch playing: an empty one beside it (the
/// layout's modules, no blocks), or a copy of it.
#[must_use]
pub fn new_preset_items(profile: &Profile) -> Vec<Item> {
    let Some((s, p)) = playing_at(profile) else { return Vec::new() };
    let stack = &profile.stacks[s];
    let names: Vec<&str> = stack.patches.iter().map(|q| q.name.as_str()).collect();
    let taken: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    let playing = &stack.patches[p].name;
    vec![
        Item::head(format!("New preset in {}", stack.name)),
        Item::name(EMPTY, "Empty…", free_name("New Patch", &names), "Make", taken.clone()),
        Item::name(COPY, format!("Copy of {playing}…"), free_name(playing, &names), "Make", taken),
    ]
}

/// What a pick in the New preset menu does.
#[must_use]
pub fn new_preset_picked(profile: &Profile, picked: &Picked) -> Option<ProfileEdit> {
    let (s, p) = playing_at(profile)?;
    let stack = profile.stacks[s].id.clone();
    let from = match picked.id.as_str() {
        EMPTY => PatchFrom::Empty,
        COPY => PatchFrom::Copy {
            stack: stack.clone(),
            patch: profile.stacks[s].patches[p].id.clone(),
        },
        _ => return None,
    };
    Some(ProfileEdit::NewPatch {
        stack,
        name: picked.text.clone(),
        from,
    })
}

/// Where the playing patch is: its stack's place and its own.
fn playing_at(profile: &Profile) -> Option<(usize, usize)> {
    let s = profile.stacks.iter().position(|st| st.id == profile.playing.stack)?;
    let p = profile.stacks[s].patches.iter().position(|q| q.id == profile.playing.patch)?;
    Some((s, p))
}

/// What a pick in the profile's menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfilePick {
    Rename(String),
    /// A new profile from this, named so, loaded at once.
    New(NewProfile, String),
}

const NEW_FACTORY: &str = "new_factory";
const NEW_EMPTY: &str = "new_empty";
const NEW_COPY: &str = "new_copy";

/// The profile's menu: rename it, or a new profile (from the factory rig,
/// empty, or a copy of this one), named apart from every one kept
/// (`taken`).
#[must_use]
pub fn profile_items(name: &str, taken: &[String]) -> Vec<Item> {
    let names: Vec<&str> = taken.iter().map(String::as_str).collect();
    let others: Vec<String> = taken.iter().filter(|t| !t.eq_ignore_ascii_case(name)).cloned().collect();
    vec![
        Item::head(name.to_owned()),
        Item::name(RENAME, "Rename profile…", name.to_owned(), "Rename", others),
        Item::Sep,
        Item::head("New profile"),
        Item::name(
            NEW_FACTORY,
            "From the Worship rig…",
            free_name("New Rig", &names),
            "Make and load",
            taken.to_vec(),
        ),
        Item::name(NEW_EMPTY, "Empty…", free_name("New Rig", &names), "Make and load", taken.to_vec()),
        Item::name(
            NEW_COPY,
            format!("Copy of {name}…"),
            free_name(name, &names),
            "Make and load",
            taken.to_vec(),
        ),
    ]
}

/// What a pick in the profile's menu does.
#[must_use]
pub fn profile_picked(picked: &Picked) -> Option<ProfilePick> {
    let text = picked.text.clone();
    Some(match picked.id.as_str() {
        RENAME => ProfilePick::Rename(text),
        NEW_FACTORY => ProfilePick::New(NewProfile::Factory, text),
        NEW_EMPTY => ProfilePick::New(NewProfile::Empty, text),
        NEW_COPY => ProfilePick::New(NewProfile::Copy, text),
        _ => return None,
    })
}

/// An empty patch beside the one playing, in its stack, named apart
/// (⌘N): played at once.
pub fn new_empty_patch(rig: &Rig) {
    let profile = rig.profile.peek().clone();
    let Some((s, _)) = playing_at(&profile) else { return };
    let names: Vec<&str> = profile.stacks[s].patches.iter().map(|q| q.name.as_str()).collect();
    act(
        rig,
        new_preset_picked(
            &profile,
            &Picked {
                id: EMPTY.into(),
                text: free_name("New Patch", &names),
            },
        ),
    );
}

/// The patch playing copied beside it, named apart (⌘D): played at once.
pub fn duplicate_playing(rig: &Rig) {
    let profile = rig.profile.peek().clone();
    let Some((s, p)) = playing_at(&profile) else { return };
    let names: Vec<&str> = profile.stacks[s].patches.iter().map(|q| q.name.as_str()).collect();
    let name = free_name(&profile.stacks[s].patches[p].name, &names);
    act(
        rig,
        new_preset_picked(
            &profile,
            &Picked {
                id: COPY.into(),
                text: name,
            },
        ),
    );
}

/// A new stack, last, named apart, in the next colour (⌥⌘N): its empty
/// patch played.
pub fn new_stack(rig: &Rig) {
    let profile = rig.profile.peek().clone();
    let names: Vec<&str> = profile.stacks.iter().map(|s| s.name.as_str()).collect();
    let colour = STACK_COLOURS[profile.stacks.len() % STACK_COLOURS.len()].to_owned();
    act(
        rig,
        Some(ProfileEdit::NewStack {
            name: free_name("New Stack", &names),
            colour,
            from: PatchFrom::Empty,
        }),
    );
}

/// The edit `picked` makes (if any) done; a new patch played.
fn act(rig: &Rig, edit: Option<ProfileEdit>) {
    let Some(edit) = edit else { return };
    if let Ok(made) = rig.edit_profile(edit)
        && let (Some(stack), Some(patch)) = (made.stack, made.patch)
    {
        rig.play_patch(&stack, &patch);
    }
}

// ── The stacks layer ───────────────────────────────────────────────────────

/// The sidebar in Build: the profile's name, its stacks and their patches.
#[component]
pub fn BuildSide() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let mut adding: Signal<Option<std::rc::Rc<MountedData>>> = use_signal(|| None);
    let stack_names: Vec<String> = profile.stacks.iter().map(|s| s.name.clone()).collect();
    let names: Vec<&str> = stack_names.iter().map(String::as_str).collect();
    let next_colour = STACK_COLOURS[profile.stacks.len() % STACK_COLOURS.len()];
    let taken_profiles = rig.live.files.profiles();
    let profile_menu = profile_items(&profile.name, &taken_profiles);
    let on_profile = {
        let rig = rig.clone();
        EventHandler::new(move |picked: Picked| match profile_picked(&picked) {
            Some(ProfilePick::Rename(name)) => act(&rig, Some(ProfileEdit::RenameProfile { name })),
            Some(ProfilePick::New(from, name)) => {
                if let Ok(made) = rig.new_profile(from, &name) {
                    match try_consume_context::<super::LoadRig>() {
                        Some(load) => load.0.call(made.name),
                        None => rig.say(format!("{} made: load it from Rigs", made.name)),
                    }
                }
            }
            None => {}
        })
    };
    let add_stack = {
        let (rig, taken, new_name) = (rig.clone(), stack_names.clone(), free_name("New Stack", &names));
        move |_| {
            let rig = rig.clone();
            open_naming_under(
                signal_widgets::PopupHost::try_use(),
                adding(),
                Item::name("stack", "New stack", new_name.clone(), "Make", taken.clone()),
                EventHandler::new(move |picked: Picked| {
                    act(
                        &rig,
                        Some(ProfileEdit::NewStack {
                            name: picked.text,
                            colour: next_colour.to_owned(),
                            from: PatchFrom::Empty,
                        }),
                    )
                }),
            );
        }
    };
    rsx! {
        div { "data-build": "stacks", style: "flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column;",
            div { style: "display: flex; align-items: center; gap: 8px; padding: 12px 8px 12px 16px; border-bottom: 1px solid {RULE};",
                div { style: "flex: 1; min-width: 0;",
                    div { style: "font-size: 12px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3};", "PROFILE" }
                    div { style: "font-size: 20px; font-weight: 750; white-space: nowrap; overflow: hidden;", "{profile.name}" }
                }
                MoreButton { label: "Profile".to_owned(), items: profile_menu, on_pick: on_profile }
            }
            for (s, stack) in profile.stacks.iter().enumerate() {
                StackRow { key: "{stack.id.0}", s, profile: profile.clone() }
            }
            button {
                "data-build-add": "stack",
                style: "min-height: {HIT}px; display: flex; align-items: center; gap: 8px; padding: 0 16px; border: none; border-bottom: 1px solid {RULE}; background: transparent; color: {INK_2}; font-size: 15px; font-weight: 650; font-family: {FONT}; cursor: pointer; text-align: left;",
                onmounted: move |e| adding.set(Some(e.data())),
                onclick: add_stack,
                "＋ Stack"
            }
        }
    }
}

/// One stack and its patches.
#[component]
fn StackRow(s: usize, profile: Profile) -> Element {
    let rig = use_context::<Rig>();
    let stack = profile.stacks[s].clone();
    let on_stack = {
        let (rig, profile) = (rig.clone(), profile.clone());
        EventHandler::new(move |picked: Picked| act(&rig, stack_picked(&profile, s, &picked)))
    };
    rsx! {
        div { "data-build-stack": "{stack.id.0}", style: "display: flex; align-items: center; gap: 10px; min-height: 52px; padding: 0 8px 0 16px; border-bottom: 1px solid {RULE}; background: rgba(255,255,255,0.02);",
            span { style: "width: 10px; height: 10px; border-radius: 2px; flex-shrink: 0; background: {stack.colour};" }
            span { style: "font-size: 14px; font-weight: 800; letter-spacing: 0.06em; text-transform: uppercase; white-space: nowrap; overflow: hidden;", "{stack.name}" }
            span { style: "flex: 1; font-size: 13px; color: {INK_3}; white-space: nowrap;", "{stack.patches.len()}" }
            MoreButton { label: format!("Stack {}", stack.name), items: stack_items(&profile, s), on_pick: on_stack }
        }
        for (p, patch) in stack.patches.iter().enumerate() {
            {
                let playing = profile.playing.stack == stack.id && profile.playing.patch == patch.id;
                let (edit_rig, profile_p) = (rig.clone(), profile.clone());
                let on_patch = EventHandler::new(move |picked: Picked| act(&edit_rig, patch_picked(&profile_p, s, p, &picked)));
                let (play, sid, pid) = (rig.clone(), stack.id.clone(), patch.id.clone());
                rsx! {
                    div { key: "{patch.id.0}", "data-build-patch": "{patch.id.0}", "aria-current": "{playing}",
                        style: "display: flex; align-items: center; gap: 8px; min-height: 48px; padding: 0 8px 0 38px; border-bottom: 1px solid {RULE}; background: {pick(playing, FILL_ON, CLEAR)}; cursor: pointer;",
                        onclick: move |_| play.play_patch(&sid, &pid),
                        span { style: "flex: 1; min-width: 0; font-size: 15px; font-weight: {pick(playing, 700, 550)}; white-space: nowrap; overflow: hidden;", "{patch.name}" }
                        if stack.playing_patch == p {
                            span { title: "{stack.name} opens on it", style: "font-size: 11px; font-weight: 800; letter-spacing: 0.06em; padding: 2px 6px; border-radius: 4px; background: rgba(255,255,255,0.06); color: {INK_2};", "OPENS" }
                        }
                        MoreButton { label: format!("Patch {}", patch.name), items: patch_items(&profile, s, p), on_pick: on_patch }
                    }
                }
            }
        }
    }
}

// ── The patch, module by module ────────────────────────────────────────────

/// The main area in Build: the patch playing, its name and New preset,
/// Undo and Redo, then its modules.
#[component]
pub fn BuildMain() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let (can_undo, can_redo) = rig.can_undo_redo();
    let Some((s, p)) = playing_at(&profile) else {
        return rsx! { div { style: "flex: 1; display: flex; align-items: center; justify-content: center; color: {INK_3};", "No patch is playing." } };
    };
    let (stack, patch) = (&profile.stacks[s], &profile.stacks[s].patches[p]);
    let modules = places(&profile);
    let new_preset = {
        let (rig, profile) = (rig.clone(), profile.clone());
        EventHandler::new(move |picked: Picked| act(&rig, new_preset_picked(&profile, &picked)))
    };
    let (undo, redo) = (rig.clone(), rig.clone());
    rsx! {
        div { "data-build": "patch", style: "flex: 1; min-height: 0; overflow-y: auto; background: {DESK};",
            div { style: "display: flex; align-items: center; gap: 8px; padding: 14px 14px 10px; flex-wrap: wrap;",
                div { style: "flex: 1; min-width: 160px;",
                    div { style: "font-size: 12px; font-weight: 800; letter-spacing: 0.08em; color: {INK_3}; text-transform: uppercase;", "{stack.name} · patch" }
                    div { style: "font-size: 24px; font-weight: 750; white-space: nowrap; overflow: hidden;", "{patch.name}" }
                }
                ToolButton { label: "Undo", on: can_undo, onclick: move |_| { undo.undo(); } }
                ToolButton { label: "Redo", on: can_redo, onclick: move |_| { redo.redo(); } }
                span { style: "display: flex; align-items: center; height: {HIT}px; padding-left: 10px; border-radius: {R_MD}; background: {FILL_ON}; color: {INK}; font-size: 14px; font-weight: 700;",
                    "New preset"
                    MoreButton { label: super::with_keys("New preset", super::keys::Command::NewPatch), items: new_preset_items(&profile), on_pick: new_preset }
                }
            }
            div { style: "display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 8px; padding: 0 14px 14px;",
                for (module, places) in modules {
                    ModuleCard { key: "{module.name}", module, places }
                }
            }
        }
    }
}

/// A plain button of the Build header, dim while it can't.
#[component]
fn ToolButton(label: &'static str, on: bool, onclick: EventHandler<MouseEvent>) -> Element {
    let title = match label {
        "Undo" => super::with_keys(label, super::keys::Command::Undo),
        "Redo" => super::with_keys(label, super::keys::Command::Redo),
        _ => label.to_owned(),
    };
    rsx! {
        button {
            "data-build-tool": "{label}",
            title: "{title}",
            disabled: !on,
            style: "height: {HIT}px; padding: 0 14px; border: 1px solid {RULE_STRONG}; border-radius: {R_MD}; background: transparent; color: {pick(on, INK, INK_3)}; font-size: 14px; font-weight: 650; font-family: {FONT}; cursor: pointer;",
            onclick: move |e| onclick.call(e),
            "{label}"
        }
    }
}

/// One module of the patch: its name in its colour, its blocks (a tap opens
/// one in the FX row), its slots nothing fills (dashed: a tap fills one),
/// and its presets to load.
#[component]
fn ModuleCard(module: layout::Module, places: Vec<Place>) -> Element {
    let rig = use_context::<Rig>();
    let presets = module_presets(&rig, &module.name);
    let playing_preset = rig.modules_applied.read().get(&module.name).cloned();
    let items = module_items(&module.name, &presets, playing_preset.as_deref());
    let on_pick = {
        let (rig, module) = (rig.clone(), module.clone());
        EventHandler::new(move |picked: Picked| match module_picked(&picked) {
            Some(ModulePick::Load { folder, name }) => rig.apply_module_preset(&folder, &name),
            Some(ModulePick::Save(name)) => rig.save_module_preset(&module, &name),
            Some(ModulePick::Rename { from, to }) => rig.rename_module_preset(&module.name, &from, &to),
            Some(ModulePick::Delete(name)) => rig.delete_module_preset(&module.name, &name),
            None => {}
        })
    };
    rsx! {
        div { "data-build-module": "{module.name}", style: "min-width: 0; display: flex; flex-direction: column; gap: 8px; padding: 10px 10px 6px; border: 1px solid {RULE_STRONG}; border-radius: 10px; background: {SHEET};",
            div { style: "display: flex; align-items: center; gap: 6px;",
                span { style: "flex: 1; font-size: 12px; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; color: {module.colour};", "{module.name}" }
                MoreButton { label: format!("{} presets", module.name), items, on_pick }
            }
            if let Some(name) = playing_preset {
                span { style: "font-size: 14px; font-weight: 700; white-space: nowrap; overflow: hidden;", "{name}" }
            }
            div { style: "display: flex; flex-wrap: wrap; gap: 4px;",
                for (at, Place { name, holds }) in places.into_iter().enumerate() {
                    {
                        let (id, lit) = match &holds {
                            Holds::Block { id, on } => (id.clone(), *on),
                            Holds::Nothing(_) => (String::new(), false),
                        };
                        let selected = !id.is_empty() && rig.selected.read().as_deref() == Some(id.as_str());
                        let (edge, title) = match &holds {
                            Holds::Block { .. } => ("solid", "Open in the FX row"),
                            Holds::Nothing(Some(_)) => ("dashed", "Add"),
                            Holds::Nothing(None) => ("dashed", "This patch has nothing here"),
                        };
                        let (rig, module) = (rig.clone(), module.name.clone());
                        rsx! {
                            button { key: "{at}", "data-build-slot": "{name}", "data-build-block": "{id}",
                                disabled: holds == Holds::Nothing(None),
                                title,
                                style: "min-height: {HIT}px; padding: 5px 10px; border: 1px {edge} {pick(selected, INK, RULE_STRONG)}; border-radius: 6px; background: {pick(lit, FILL_ON, CLEAR)}; color: {pick(lit, INK, INK_3)}; font-size: 12px; font-weight: 650; font-family: {FONT}; cursor: pointer;",
                                onclick: move |_| match &holds {
                                    Holds::Block { id, .. } => rig.select(Some(id.clone())),
                                    Holds::Nothing(Some(slot)) => rig.fill_slot(&module, slot),
                                    Holds::Nothing(None) => {}
                                },
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What a pick in a module's menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModulePick {
    /// Preset `name` of folder `folder` laid on the patch.
    Load {
        folder: String,
        name: String,
    },
    /// The module as the patch has it kept as a preset of this name.
    Save(String),
    Rename {
        from: String,
        to: String,
    },
    Delete(String),
}

const LOAD: &str = "load:";
const SAVE: &str = "save";
const RENAME_PRESET: &str = "rename_preset:";
const DELETE_PRESET: &str = "delete_preset:";

/// Module `module`'s menu: its presets to load (`(folder, name)`, its own
/// folder's first), keeping it as a new one, and renaming or deleting the
/// one it plays (`playing`, when that's one of its own folder's).
#[must_use]
pub fn module_items(module: &str, presets: &[(String, String)], playing: Option<&str>) -> Vec<Item> {
    let own: Vec<String> = presets
        .iter()
        .filter(|(folder, _)| folder == module)
        .map(|(_, name)| name.clone())
        .collect();
    let mut items = vec![Item::head(module.to_owned())];
    let own_names: Vec<&str> = own.iter().map(String::as_str).collect();
    items.push(Item::name(
        SAVE,
        "Save as module preset…",
        free_name(playing.unwrap_or(module), &own_names),
        "Save",
        own.clone(),
    ));
    if let Some(name) = playing.filter(|name| own.iter().any(|o| o == name)) {
        let others: Vec<String> = own.iter().filter(|o| *o != name).cloned().collect();
        items.push(Item::name(
            format!("{RENAME_PRESET}{name}"),
            format!("Rename {name}…"),
            name.to_owned(),
            "Rename",
            others,
        ));
        items.push(Item::delete(format!("{DELETE_PRESET}{name}"), format!("Delete {name}")));
    }
    if !presets.is_empty() {
        items.push(Item::head(format!("Load into {module}")));
    }
    items.extend(presets.iter().map(|(folder, name)| {
        let label = if folder == module {
            name.clone()
        } else {
            format!("{folder} · {name}")
        };
        Item::run(format!("{LOAD}{folder}/{name}"), label).checked(folder == module && playing == Some(name.as_str()))
    }));
    items
}

/// What a pick in a module's menu does.
#[must_use]
pub fn module_picked(picked: &Picked) -> Option<ModulePick> {
    let id = picked.id.as_str();
    if let Some((folder, name)) = id.strip_prefix(LOAD).and_then(|rest| rest.split_once('/')) {
        return Some(ModulePick::Load {
            folder: folder.to_owned(),
            name: name.to_owned(),
        });
    }
    if id == SAVE {
        return Some(ModulePick::Save(picked.text.clone()));
    }
    if let Some(from) = id.strip_prefix(RENAME_PRESET) {
        return Some(ModulePick::Rename {
            from: from.to_owned(),
            to: picked.text.clone(),
        });
    }
    id.strip_prefix(DELETE_PRESET).map(|name| ModulePick::Delete(name.to_owned()))
}

/// Module `module`'s presets as `(folder, name)`: its own folder's first
/// (a folder of its name), then the rest, grouped by folder.
fn module_presets(rig: &Rig, module: &str) -> Vec<(String, String)> {
    let files = &rig.live.files;
    let mut folders = files.modules();
    folders.sort_by_key(|folder| !folder.eq_ignore_ascii_case(module));
    folders
        .into_iter()
        .flat_map(|folder| files.module_presets(&folder).into_iter().map(move |name| (folder.clone(), name)))
        .collect()
}

#[cfg(test)]
mod tests {
    use signal_performance::worship_guitar;

    use super::*;

    fn rig() -> Profile {
        worship_guitar("/c")
    }

    fn picked(id: &str, text: &str) -> Picked {
        Picked {
            id: id.to_owned(),
            text: text.to_owned(),
        }
    }

    fn ids(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Run { id, disabled: None, .. } | Item::Name { id, .. } | Item::Delete { id, disabled: None, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Each pick does what it says, and the profile takes it.
    fn done(profile: &Profile, edit: Option<ProfileEdit>) -> Profile {
        let mut next = profile.clone();
        next.edit(edit.expect("an edit")).expect("done");
        next
    }

    #[test]
    fn a_stacks_menu_renames_adds_a_patch_moves_and_deletes_it() {
        let p = rig();
        assert!(!ids(&stack_items(&p, 0)).contains(&UP.to_owned()), "the first can't go up");
        assert!(ids(&stack_items(&p, 0)).contains(&DOWN.to_owned()));
        assert_eq!(done(&p, stack_picked(&p, 0, &picked(RENAME, "Glass"))).stacks[0].name, "Glass");
        let added = done(&p, stack_picked(&p, 0, &picked(NEW_PATCH, "Fresh")));
        assert_eq!(added.stacks[0].patches.last().map(|q| q.name.as_str()), Some("Fresh"));
        assert_eq!(done(&p, stack_picked(&p, 0, &picked(DOWN, ""))).stacks[1].id, p.stacks[0].id);
        assert_eq!(done(&p, stack_picked(&p, 1, &picked(UP, ""))).stacks[0].id, p.stacks[1].id);
        assert_eq!(done(&p, stack_picked(&p, 0, &picked(DELETE, ""))).stacks.len(), p.stacks.len() - 1);
        let twin = done(&p, stack_picked(&p, 0, &picked(DUPLICATE, "Glass")));
        assert_eq!(
            (twin.stacks[1].name.as_str(), twin.stacks[1].patches.len()),
            ("Glass", p.stacks[0].patches.len()),
            "duplicated just after it"
        );
        assert_eq!(stack_picked(&p, 0, &picked(UP, "")), None, "the first stack has no up");
        assert_eq!(stack_picked(&p, 0, &picked("other", "")), None);
    }

    #[test]
    fn a_patchs_menu_renames_duplicates_opens_moves_copies_and_deletes_it() {
        let p = rig();
        let (s0, s1) = (&p.stacks[0], &p.stacks[1]);
        assert_eq!(
            done(&p, patch_picked(&p, 0, 1, &picked(RENAME, "Wide"))).stacks[0].patches[1].name,
            "Wide"
        );
        let dup = done(&p, patch_picked(&p, 0, 0, &picked(DUPLICATE, "Twin")));
        assert_eq!(
            dup.stacks[0].patches.last().map(|q| (q.name.as_str(), &q.chain.lanes)),
            Some(("Twin", &s0.patches[0].chain.lanes))
        );
        assert_eq!(done(&p, patch_picked(&p, 0, 1, &picked(OPENS, ""))).stacks[0].playing_patch, 1);
        let moved = done(&p, patch_picked(&p, 0, 0, &picked(&format!("{MOVE_TO}{}", s1.id.0), "")));
        assert_eq!(moved.stacks[1].patches.last().map(|q| &q.name), Some(&s0.patches[0].name));
        assert_eq!(moved.stacks[0].patches.len(), s0.patches.len() - 1);
        let copied = done(&p, patch_picked(&p, 0, 0, &picked(&format!("{COPY_TO}{}", s1.id.0), "")));
        assert_eq!(copied.stacks[0].patches.len(), s0.patches.len(), "a copy leaves it");
        assert_eq!(
            done(&p, patch_picked(&p, 0, 0, &picked(DOWN, ""))).stacks[0].patches[1].id,
            s0.patches[0].id
        );
        assert_eq!(
            done(&p, patch_picked(&p, 0, 1, &picked(DELETE, ""))).stacks[0].patches.len(),
            s0.patches.len() - 1
        );
        let menu = ids(&patch_items(&p, 0, 0));
        assert!(
            menu.contains(&format!("{MOVE_TO}{}", s1.id.0)) && menu.contains(&format!("{COPY_TO}{}", s1.id.0)),
            "every other stack offered"
        );
    }

    #[test]
    fn a_lone_patch_or_stack_offers_no_delete_and_no_move() {
        let mut p = rig();
        p.stacks[0].patches.truncate(1);
        p.stacks[0].playing_patch = 0;
        let menu = ids(&patch_items(&p, 0, 0));
        assert!(!menu.contains(&DELETE.to_owned()));
        assert!(!menu.iter().any(|id| id.starts_with(MOVE_TO)), "it can only be copied away");
        assert!(menu.iter().any(|id| id.starts_with(COPY_TO)));
    }

    #[test]
    fn a_modules_menu_loads_saves_and_renames_or_deletes_the_one_it_plays() {
        let presets = vec![
            ("Time".to_owned(), "Hall".to_owned()),
            ("Time".to_owned(), "Plate".to_owned()),
            ("Delay".to_owned(), "Dotted".to_owned()),
        ];
        let items = module_items("Time", &presets, Some("Hall"));
        let menu = ids(&items);
        assert!(menu.contains(&format!("{LOAD}Time/Hall")) && menu.contains(&format!("{LOAD}Delay/Dotted")));
        assert!(menu.contains(&format!("{RENAME_PRESET}Hall")) && menu.contains(&format!("{DELETE_PRESET}Hall")));
        assert!(
            !ids(&module_items("Time", &presets, Some("Dotted")))
                .iter()
                .any(|id| id.starts_with(DELETE_PRESET)),
            "another folder's isn't its to delete"
        );
        assert_eq!(
            module_picked(&picked(&format!("{LOAD}Delay/Dotted"), "")),
            Some(ModulePick::Load {
                folder: "Delay".into(),
                name: "Dotted".into()
            })
        );
        assert_eq!(module_picked(&picked(SAVE, "Hall 2")), Some(ModulePick::Save("Hall 2".into())));
        assert_eq!(
            module_picked(&picked(&format!("{RENAME_PRESET}Hall"), "Big Hall")),
            Some(ModulePick::Rename {
                from: "Hall".into(),
                to: "Big Hall".into()
            })
        );
        assert_eq!(
            module_picked(&picked(&format!("{DELETE_PRESET}Hall"), "")),
            Some(ModulePick::Delete("Hall".into()))
        );
        let save = items.iter().find_map(|item| match item {
            Item::Name { id, initial, .. } if id == SAVE => Some(initial.clone()),
            _ => None,
        });
        assert_eq!(save.as_deref(), Some("Hall 2"), "a name apart from Hall");
    }

    #[test]
    fn the_profiles_menu_renames_it_or_makes_a_new_one_three_ways() {
        let taken = vec!["Worship".to_owned(), "New Rig".to_owned()];
        assert_eq!(ids(&profile_items("Worship", &taken)), [RENAME, NEW_FACTORY, NEW_EMPTY, NEW_COPY]);
        assert_eq!(
            profile_picked(&picked(RENAME, "Sunday")),
            Some(ProfilePick::Rename("Sunday".into()))
        );
        assert_eq!(
            profile_picked(&picked(NEW_FACTORY, "A")),
            Some(ProfilePick::New(NewProfile::Factory, "A".into()))
        );
        assert_eq!(
            profile_picked(&picked(NEW_EMPTY, "B")),
            Some(ProfilePick::New(NewProfile::Empty, "B".into()))
        );
        assert_eq!(
            profile_picked(&picked(NEW_COPY, "C")),
            Some(ProfilePick::New(NewProfile::Copy, "C".into()))
        );
        let first = profile_items("Worship", &taken).into_iter().find_map(|item| match item {
            Item::Name { id, initial, .. } if id == NEW_EMPTY => Some(initial),
            _ => None,
        });
        assert_eq!(first.as_deref(), Some("New Rig 2"));
    }

    #[test]
    fn new_preset_makes_an_empty_patch_or_a_copy_of_the_one_playing_in_its_stack() {
        let p = rig();
        let (s, q) = playing_at(&p).expect("playing");
        let empty = done(&p, new_preset_picked(&p, &picked(EMPTY, "Blank")));
        let made = empty.stacks[s].patches.last().expect("made");
        assert_eq!(made.name, "Blank");
        assert!(made.chain.lanes.iter().all(|lane| lane.blocks.is_empty()));
        let copy = done(&p, new_preset_picked(&p, &picked(COPY, "Again")));
        assert_eq!(
            copy.stacks[s].patches.last().map(|m| &m.chain.lanes),
            Some(&p.stacks[s].patches[q].chain.lanes)
        );
        assert_eq!(ids(&new_preset_items(&p)), [EMPTY, COPY]);
    }
}
