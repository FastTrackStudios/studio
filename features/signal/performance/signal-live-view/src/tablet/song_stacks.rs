//! The setlist sidebar's stacks under the section playing, and the patch
//! picker its menus open: old Studio's `perform-ui/src/setlist.rs`
//! (`Stacks`, `StackRow`, `RotationDot`) and `panels.rs` (`PatchList`,
//! `Tape`, `Cell`), ported as they were onto this rig's profile.
//!
//! Bound to the new model: the stacks are the profile's (`Stack`), the one
//! on is `profile.playing`, a tap is `Rig::play_stack` / `play_patch`; the
//! section's own patch ("default", "Keep for …", "Back to …") is the cue
//! sheet's, through `on_section_patch`.
//!
//! Left out (no contract for them here): a song's own and borrowed patches
//! (`Src::Song`, `Src::Other`: every patch is the profile's), and the stack
//! menu's Add a patch, Rename patch, Rename stack, Move up / down and Remove
//! patch (the profile isn't edited from the set).

use dioxus::prelude::*;
use signal_performance::{Profile, Stack, StackId};

use super::colors::{TAPE_GAFFER, tape_for};
use super::menu::{Item, MoreButton, Picked, RowMenu};
use super::tokens::*;
use crate::adapter::Rig;

/// One stack as the list shows it: where its rotation is and whether it
/// plays.
#[derive(Clone, PartialEq, Debug)]
pub struct StackView {
    pub stack: Stack,
    pub on: bool,
    /// The rotation's place among its patches.
    pub cursor: usize,
}

/// The profile's stacks that hold patches (old `song_stacks`).
#[must_use]
pub fn song_stacks(profile: &Profile) -> Vec<StackView> {
    profile
        .stacks
        .iter()
        .filter(|stack| !stack.patches.is_empty())
        .map(|stack| {
            let on = stack.id == profile.playing.stack;
            let cursor = if on {
                stack
                    .patches
                    .iter()
                    .position(|patch| patch.id == profile.playing.patch)
                    .unwrap_or(stack.playing_patch)
            } else {
                stack.playing_patch
            };
            StackView {
                stack: stack.clone(),
                on,
                cursor: cursor % stack.patches.len(),
            }
        })
        .collect()
}

/// The profile the rig plays, by name (empty outside the rig's screen).
#[must_use]
pub fn profile_name() -> String {
    try_consume_context::<Rig>()
        .map(|rig| rig.profile.read().name.clone())
        .unwrap_or_default()
}

/// Which of `stack`'s patches a cue saying `own` plays, if it's one of them.
fn patch_of(profile: &Profile, stack: &Stack, own: &str) -> Option<usize> {
    stack.patches.iter().position(|patch| {
        let this = signal_performance::Playing {
            stack: stack.id.clone(),
            patch: patch.id.clone(),
        };
        signal_cues::is_played(profile, own, &this)
    })
}

/// The patch playing, by name.
fn playing(profile: &Profile) -> Option<String> {
    profile
        .stacks
        .iter()
        .find(|stack| stack.id == profile.playing.stack)
        .and_then(|stack| stack.patches.iter().find(|patch| patch.id == profile.playing.patch))
        .map(|patch| patch.name.clone())
}

/// Something other than the section's patch plays: picked by hand.
#[must_use]
pub fn is_live(profile: &Profile, own: Option<&str>) -> bool {
    matches!((own, playing(profile)), (Some(own), Some(now)) if !own.eq_ignore_ascii_case(&now))
}

/// The song's stacks under the section playing (under the song when it has
/// none): a tap plays a stack (a tap on the one playing steps it); each
/// shows the patch a tap plays, its rotation, and what the next tap plays.
/// `own`: the section's patch; `where_`: the section, by name;
/// `on_section_patch`: a patch made the section's.
#[component]
pub fn Stacks(
    left: u32,
    song_colour: String,
    #[props(default)] own: Option<String>,
    #[props(default)] where_: String,
    #[props(default)] on_section_patch: Option<EventHandler<String>>,
) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let views = song_stacks(&profile);
    let live = is_live(&profile, own.as_deref());
    rsx! {
        div { "data-signal-stacks": "", style: "position: relative; padding: 2px 0 8px {left}px;",
            div { style: "background: rgba(0,0,0,0.18); display: flex; flex-direction: column; border-bottom: 1px solid {RULE};",
                for view in views.iter() {
                    StackRow {
                        key: "{view.stack.id.0}",
                        view: view.clone(),
                        own: own.clone(),
                        live,
                        where_: where_.clone(),
                        song_colour: song_colour.clone(),
                        on_section_patch,
                    }
                }
            }
        }
    }
}

#[component]
fn StackRow(
    view: StackView,
    /// The section's patch.
    own: Option<String>,
    /// Something else plays by hand.
    live: bool,
    where_: String,
    song_colour: String,
    on_section_patch: Option<EventHandler<String>>,
) -> Element {
    let rig = use_context::<Rig>();
    let on = view.on;
    let stack = view.stack.clone();
    let n = stack.patches.len();
    // The section's own patch, while another stack plays by hand: home.
    let saved = own.as_ref().and_then(|own| patch_of(&rig.profile.read(), &stack, own));
    let home = !on && live && saved.is_some();
    let by_hand = on && live;
    let pos = if on {
        view.cursor
    } else {
        saved.filter(|_| home).unwrap_or(view.cursor)
    };
    let showing = stack.patches.get(pos).cloned();
    let showing_name = showing.as_ref().map(|patch| patch.name.clone()).unwrap_or_default();
    let is_default = saved.is_some_and(|s| s == pos);
    let next = stack.patches.get((pos + 1) % n.max(1)).filter(|_| n > 1).cloned();
    let next_patch = next.as_ref().map(|patch| patch.name.clone());
    let tape = tape_for(&stack.name);
    let in_song = on_section_patch.is_some();

    let head = if showing.is_some() {
        format!("{} · {showing_name}", stack.name)
    } else {
        format!("{} · empty", stack.name)
    };
    let mut items = vec![Item::head(head)];
    for (k, patch) in stack.patches.iter().enumerate() {
        items.push(
            Item::run(format!("p{k}"), patch.name.clone())
                .detail(format!("from {}, passed through", rig.profile.peek().name))
                .checked(k == pos && on),
        );
    }
    if by_hand && in_song {
        items.push(Item::Sep);
        items.push(Item::run("keep", format!("Keep for {where_}")));
        items.push(Item::run("back", format!("Back to {where_}'s patch")));
    }
    // The section playing gets this patch as its own.
    if in_song && showing.is_some() {
        items.push(Item::Sep);
        items.push(
            Item::run("default", format!("Make “{showing_name}” default for {where_}"))
                .unless(is_default.then(|| format!("It's {where_}'s already"))),
        );
    }

    // Green bar: what plays (amber when picked by hand). A ring: the
    // section's own patch, while something else plays — tap it to go back.
    let fill = if on {
        format!("background: {};", pick(by_hand, MODIFIED, LIVE))
    } else {
        String::new()
    };
    let ring = if home {
        format!("border: 1.25px solid {LIVE}; box-sizing: border-box;")
    } else {
        String::new()
    };
    // The section's own patch, played: back to it.
    let back_home = {
        let (rig, stack, own) = (rig.clone(), stack.clone(), own.clone());
        move || {
            // Looked up first: playing it writes the profile.
            let at = own.as_deref().and_then(|own| patch_of(&rig.profile.peek(), &stack, own));
            if let Some(patch) = at.and_then(|at| stack.patches.get(at)) {
                rig.play_patch(&stack.id, &patch.id);
            }
        }
    };
    let pick_handler = EventHandler::new({
        let (rig, stack, showing_name, back_home) = (rig.clone(), stack.clone(), showing_name.clone(), back_home.clone());
        move |p: Picked| match p.id.as_str() {
            "keep" | "default" => {
                if let Some(give) = on_section_patch {
                    give.call(showing_name.clone());
                }
            }
            "back" => back_home(),
            other => {
                // Land the stack on that patch and play it.
                if let Some(patch) = other
                    .strip_prefix('p')
                    .and_then(|k| k.parse::<usize>().ok())
                    .and_then(|k| stack.patches.get(k))
                {
                    rig.play_patch(&stack.id, &patch.id);
                }
            }
        }
    });
    let label = if showing.is_some() {
        showing_name.clone()
    } else {
        "Empty".to_string()
    };
    let id: StackId = stack.id.clone();
    rsx! {
        RowMenu {
            items: items.clone(),
            on_pick: pick_handler,
            style: "position: relative; display: flex; align-items: stretch; border-top: 1px solid {RULE}; background: {pick(on, tint(&song_colour, 18), CLEAR.to_string())};",
            // Playing (or home): a bar at the row's very left.
            if on || home {
                span { style: "position: absolute; left: 0; top: 6px; bottom: 6px; width: 3px; border-radius: 0 2px 2px 0; z-index: 1; pointer-events: none; {fill} {ring}" }
            }
            button {
                "data-signal-stack": "{stack.name}",
                "data-signal-stack-on": if on { "on" } else { "off" },
                disabled: n == 0,
                style: "position: relative; flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 10px; min-height: 44px; padding: 0 4px 0 10px; text-align: left; background: transparent; border: none; color: inherit; font: inherit; cursor: pointer;",
                onclick: {
                    let (rig, back_home) = (rig.clone(), back_home.clone());
                    move |_| {
                        // Home: back to the section's own patch. The stack
                        // playing: its next patch. Else: play the stack.
                        match &next {
                            _ if home => back_home(),
                            Some(next) if on => rig.play_patch(&id, &next.id),
                            _ => rig.play_stack(&id),
                        }
                    }
                },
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
                            // What the next tap plays, on the stack that's playing.
                            if on && let Some(nx) = next_patch.clone() {
                                span { style: "margin-left: 6px; min-width: 0; font-size: 12px; font-weight: 600; color: {INK_3}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                                    "next › "
                                    span { style: "color: {INK_2};", "{nx}" }
                                }
                            }
                        }
                    }
                }
                if is_default {
                    span { style: "flex-shrink: 0; font-size: 12px; font-weight: 650; color: {INK_3};", "Default" }
                }
            }
            MoreButton {
                items: items.clone(),
                label: format!("{} actions", stack.name),
                on_pick: pick_handler,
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

/// What a section plays: "Keep what plays", then the profile's stacks, each
/// with its patches. A pick is what a cue calls the patch: its name, or its
/// stack and patch where another has that name (`None`: keep what plays).
/// `current`: the section's patch now.
#[component]
pub fn PatchList(current: Option<String>, default_label: &'static str, on_pick: EventHandler<Option<String>>) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let stacks: Vec<(String, Vec<(String, String, bool)>)> = song_stacks(&profile)
        .into_iter()
        .map(|view| {
            (
                view.stack.name.clone(),
                view.stack
                    .patches
                    .iter()
                    .map(|patch| {
                        let this = signal_performance::Playing {
                            stack: view.stack.id.clone(),
                            patch: patch.id.clone(),
                        };
                        let on = current.as_deref().is_some_and(|c| signal_cues::is_played(&profile, c, &this));
                        (patch.name.clone(), signal_cues::picked(&profile, &this), on)
                    })
                    .collect(),
            )
        })
        .collect();
    let grid = "display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 6px;";
    rsx! {
        div { style: "padding: 10px 14px 16px; display: flex; flex-direction: column; gap: 12px;",
            Cell { title: default_label.to_string(), on: current.is_none(), onclick: move |()| on_pick.call(None) }
            for (st, patches) in stacks {
                div { key: "{st}",
                    div { style: "display: flex; align-items: center; gap: 8px; margin-bottom: 6px;",
                        Tape { stack: st.clone() }
                    }
                    div { style: "{grid}",
                        for (name, picked, on) in patches {
                            {
                                rsx! {
                                    Cell {
                                        key: "{picked}",
                                        title: name.clone(),
                                        on,
                                        onclick: move |()| on_pick.call(Some(picked.clone())),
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

/// A stack's name on its tape (the prototype's `Tape`): gaffer pressed
/// dark, any other a wash of its colour with a swatch.
#[component]
fn Tape(stack: String) -> Element {
    let tape = tape_for(&stack);
    let pressed = tape == TAPE_GAFFER;
    let bg = if pressed {
        "rgba(0,0,0,0.5)".to_string()
    } else {
        format!("color-mix(in srgb, {tape} 20%, transparent)")
    };
    rsx! {
        span { style: "display: inline-flex; align-items: center; gap: 6px; padding: 4px 9px; border-radius: 4px; font-size: 12px; font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase; white-space: nowrap; color: {pick(pressed, \"#fafafa\", INK)}; background: {bg};",
            if !pressed {
                span { style: "width: 8px; height: 8px; border-radius: 2px; flex-shrink: 0; background: {tape};" }
            }
            "{stack}"
        }
    }
}

/// A choice in a list of them: the one on is ringed; `children` is its mark.
#[component]
fn Cell(title: String, on: bool, onclick: EventHandler<()>, #[props(default)] children: Element) -> Element {
    rsx! {
        button {
            "data-signal-patch-cell": "{title}",
            style: "min-height: 48px; padding: 6px 12px; text-align: left; border-radius: {R}; background: {pick(on, UP, SHEET)}; border: {ring(on, 1.5)}; color: {INK}; font-size: 15px; font-weight: {pick(on, 700, 560)}; font-family: {FONT}; display: flex; align-items: center; justify-content: flex-start; gap: 8px; box-sizing: border-box; cursor: pointer;",
            onclick: move |_| onclick.call(()),
            span { style: "flex: 1; min-width: 0;", "{title}" }
            {children}
        }
    }
}
