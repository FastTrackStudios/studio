//! The sidebar in Profile mode — old Studio's `perform-ui`
//! `sidebar_views::ProfileView`, with its `setlist::StackRow` and
//! `StackPatches`, on this rig's profile. Kept: the loaded profile's header
//! (icon, LOADED, its name, the counts), every stack as a row (its tape,
//! its name, the patch it plays, its rotation dots and what plays next),
//! the playing stack open on its patches, the live bar and dots.
//! Cut: every ⋯ and row menu (rename, add, move, delete), dragging stacks
//! into order, the song's own patches and borrowed ones (no setlist here),
//! the Profiles drawer at the foot.

use dioxus::prelude::*;
use signal_performance::{PatchId, Stack, StackId};

use super::colors::{name_colour, tape_for, tape_mark};
use super::marks::ProfileIcon;
use super::tokens::*;
use crate::adapter::Rig;

#[component]
pub fn ProfileView() -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let name = profile.name.clone();
    let count = profile.stacks.len();
    let patches: usize = profile.stacks.iter().map(|stack| stack.patches.len()).sum();
    let colour = name_colour(&name).to_string();
    rsx! {
        section { style: "position: relative; height: 100%; display: flex; flex-direction: column; min-height: 0; overflow: hidden; background: {SHEET}; font-family: {FONT}; color: {INK};",
            div { style: "flex: 1; min-height: 0; display: flex; flex-direction: column; background: {ROW_ON};",
                div { style: "flex-shrink: 0; display: flex; align-items: center; gap: 10px; padding: 14px 6px 8px 16px; border-bottom: 1px solid {RULE};",
                    ProfileIcon { name: name.clone(), colour: colour.clone(), size: 24 }
                    div { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px;",
                        span { style: "font-size: 12px; font-weight: 800; letter-spacing: 0.1em; color: {LIVE};", "LOADED" }
                        span { style: "font-size: 22px; font-weight: 750; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{name}" }
                        span { style: "font-size: 13px; color: {INK_3};", "{count} stacks · {patches} patches" }
                    }
                }
                div { style: "flex: 1; min-height: 0; overflow-y: scroll;",
                    div { style: "position: relative; padding: 0 0 8px 0;",
                        div { style: "background: rgba(0,0,0,0.18); display: flex; flex-direction: column; border-bottom: 1px solid {RULE};",
                            for stack in profile.stacks.iter().cloned() {
                                {
                                    let on = stack.id == profile.playing.stack;
                                    let cursor = if on {
                                        stack.patches.iter().position(|patch| patch.id == profile.playing.patch).unwrap_or(stack.playing_patch)
                                    } else {
                                        stack.playing_patch
                                    };
                                    rsx! {
                                        div { key: "{stack.id.0}", style: "position: relative; display: flex; flex-direction: column;",
                                            StackRow { stack: stack.clone(), on, cursor, song_colour: colour.clone() }
                                            if on {
                                                StackPatches { stack: stack.clone(), cursor }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One stack: a tap plays it (pressed again, the next patch in it).
#[component]
fn StackRow(stack: Stack, on: bool, cursor: usize, song_colour: String) -> Element {
    let rig = use_context::<Rig>();
    let n = stack.patches.len();
    let pos = cursor;
    let showing = stack.patches.get(pos).map(|patch| patch.name.clone());
    let next_patch = (n > 1).then(|| stack.patches[(pos + 1) % n].name.clone());
    let tape = tape_for(&stack.name);
    let fill = if on { format!("background: {LIVE};") } else { String::new() };
    let label = showing.clone().unwrap_or_else(|| "Empty".to_string());
    let id: StackId = stack.id.clone();
    let _ = tape_mark;
    rsx! {
        div {
            style: "position: relative; display: flex; align-items: stretch; border-top: 1px solid {RULE}; background: {pick(on, tint(&song_colour, 18), CLEAR.to_string())};",
            if on {
                span { style: "position: absolute; left: 0; top: 6px; bottom: 6px; width: 3px; border-radius: 0 2px 2px 0; z-index: 1; pointer-events: none; {fill}" }
            }
            button {
                disabled: n == 0,
                style: "position: relative; flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 10px; min-height: 44px; padding: 0 4px 0 10px; text-align: left; background: transparent; border: none; color: inherit; font: inherit; cursor: pointer;",
                onclick: move |_| rig.play_stack(&id),
                span { style: "width: 88px; flex-shrink: 0; display: flex; align-items: center; gap: 6px;",
                    span { style: "width: 8px; height: 8px; border-radius: 2px; flex-shrink: 0; background: {tape};" }
                    span { style: "font-size: 12px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; white-space: nowrap; overflow: hidden; color: {pick(on, INK, INK_3)};", "{stack.name}" }
                }
                span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px;",
                    span { style: "font-size: 14px; font-weight: {pick(on, 700, 560)}; color: {pick(on, INK, INK_2)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                        "{label}"
                    }
                    if n > 1 {
                        span { style: "display: flex; align-items: center; gap: 4px; min-width: 0;",
                            for (k, patch) in stack.patches.iter().enumerate() {
                                RotationDot { key: "{patch.id.0}", lit: k == pos }
                            }
                            if on && let Some(nx) = next_patch.clone() {
                                span { style: "margin-left: 6px; min-width: 0; font-size: 12px; font-weight: 600; color: {INK_3}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                                    "next › "
                                    span { style: "color: {INK_2};", "{nx}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A patch in a stack's rotation: the profile's own, open; filled when it
/// is the one up.
#[component]
fn RotationDot(lit: bool) -> Element {
    let style = if lit {
        format!("background: {INK_2};")
    } else {
        format!("border: 1.25px solid {INK_3}; box-sizing: border-box;")
    };
    rsx! {
        span { style: "width: {pick(lit, 12, 5)}px; height: 5px; border-radius: 999px; flex-shrink: 0; {style}" }
    }
}

/// Every patch in the stack playing: tap one to play it.
#[component]
fn StackPatches(stack: Stack, cursor: usize) -> Element {
    let rig = use_context::<Rig>();
    let tape = tape_mark(&stack.name);
    rsx! {
        div { style: "background: rgba(0,0,0,0.25); padding-bottom: 2px;",
            for (k, patch) in stack.patches.iter().enumerate() {
                {
                    let on = k == cursor;
                    let (rig, id, patch_id): (Rig, StackId, PatchId) = (rig.clone(), stack.id.clone(), patch.id.clone());
                    rsx! {
                        div { key: "{patch.id.0}",
                            style: "position: relative; display: flex; align-items: center; min-height: 44px; background: {pick(on, \"rgba(255,255,255,0.06)\", CLEAR)};",
                            button {
                                style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 10px; min-height: 44px; padding: 0 4px 0 52px; text-align: left; border: none; background: transparent; color: {INK}; font-family: {FONT}; cursor: pointer;",
                                onclick: move |_| rig.play_patch(&id, &patch_id),
                                span { style: "width: 8px; height: 8px; border-radius: 999px; flex-shrink: 0; box-sizing: border-box; {state_dot(on, tape)}" }
                                span { style: "flex: 1; min-width: 0; font-size: 15px; font-weight: {pick(on, 700, 560)}; color: {pick(on, INK, INK_2)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{patch.name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
