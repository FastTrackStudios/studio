//! The rig on stage: what's playing read from across a stage, every patch
//! of its stack and all ten switches under a finger, the tempo, the tuner
//! and Panic. The whole page while it's up; Edit (or Escape) goes back.

use dioxus::prelude::*;
use signal_performance::{PatchId, Profile, StackId};

use super::switches::{PhoneSwitches, TouchSwitches, ink_on};
use super::tokens::*;
use crate::adapter::Rig;

/// Under this width the patches go two to a row, and the name is smaller.
const NARROW: f64 = 700.0;
/// Under this height the name, the patches and the switches are cut down.
const SHORT: f64 = 500.0;

/// A patch by where it is, with its name.
#[derive(Clone, Debug, PartialEq)]
struct At {
    stack: StackId,
    patch: PatchId,
    name: String,
}

/// The patch `by` along from the one playing, through the stacks in order;
/// none past the first and the last.
fn along(profile: &Profile, by: isize) -> Option<At> {
    let all: Vec<At> = profile
        .stacks
        .iter()
        .flat_map(|stack| {
            stack.patches.iter().map(|patch| At {
                stack: stack.id.clone(),
                patch: patch.id.clone(),
                name: patch.name.clone(),
            })
        })
        .collect();
    let on = all
        .iter()
        .position(|at| at.stack == profile.playing.stack && at.patch == profile.playing.patch)?;
    all.into_iter().nth(on.checked_add_signed(by)?)
}

/// What a finger that went `dx`, `dy` pt across the name asked for: the
/// next patch (to the left), the one before, or none (a tap, a scroll).
fn swiped(dx: f64, dy: f64) -> Option<isize> {
    (dx.abs() >= 60.0 && dx.abs() > dy.abs() * 1.5).then_some(if dx < 0.0 { 1 } else { -1 })
}

fn go(rig: &Rig, by: isize) {
    let to = along(&rig.profile.peek(), by);
    if let Some(At { stack, patch, .. }) = to {
        rig.play_patch(&stack, &patch);
    }
}

/// A button of the Stage's head, `height` pt high.
fn button(height: u32) -> String {
    format!(
        "height: {height}px; padding: 0 16px; border: none; border-radius: {R_MD}; background: {FILL_ON}; color: {INK}; font-family: {FONT}; font-size: 17px; font-weight: 650; white-space: nowrap; cursor: pointer;"
    )
}

/// The patch playing, its name `name_px` high, between the arrows to the
/// ones beside it (`arrow` wide); a swipe across it does the same.
/// `alone`: without its stack's name over it, where there's no room.
#[component]
fn Name(name_px: u32, arrow: u32, alone: bool) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let mut from = use_signal(|| None::<(f64, f64)>);
    let Some(stack) = profile.stacks.iter().find(|stack| stack.id == profile.playing.stack) else {
        return rsx! {};
    };
    let (before, next) = (along(&profile, -1), along(&profile, 1));
    let step = format!(
        "flex: 0 0 auto; width: {arrow}px; align-self: stretch; box-sizing: border-box; padding: 0; border: none; border-radius: {R_MD}; background: {FILL}; cursor: pointer; display: flex; align-items: center; justify-content: center;"
    );
    let small = if alone { 15 } else { 20 };
    let (swipes, back, on) = (rig.clone(), rig.clone(), rig.clone());
    rsx! {
        button { "data-stage": "before", "aria-label": "The patch before", disabled: before.is_none(), style: "{step} opacity: {pick(before.is_some(), 1.0, 0.3)};", onclick: move |_| go(&back, -1), super::preset_bar::Chevron { left: true } }
        div {
            style: "flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: {pick(alone, 0, 6)}px; overflow: hidden; border-radius: {R_MD}; background: {stack.colour}; color: {ink_on(&stack.colour)}; text-align: center; touch-action: none;",
            onpointerdown: move |e: PointerEvent| from.set(Some((e.client_coordinates().x, e.client_coordinates().y))),
            onpointerup: move |e: PointerEvent| {
                let up = e.client_coordinates();
                if let Some(by) = from.take().and_then(|(x, y)| swiped(up.x - x, up.y - y)) {
                    go(&swipes, by);
                }
            },
            onpointerleave: move |_| from.set(None),
            if !alone {
                span { style: "flex-shrink: 0; font-size: 20px; font-weight: 650; opacity: 0.75;", "{stack.name}" }
            }
            span { style: "flex-shrink: 0; max-width: 100%; overflow: hidden; white-space: nowrap; font-size: {name_px}px; font-weight: 800; line-height: 1.05;", "{profile.playing_patch().name}" }
            if let Some(next) = &next {
                span { "data-stage-next": "{next.name}", style: "flex-shrink: 0; font-size: {small}px; opacity: 0.75;", "{next.name}" }
            }
        }
        button { "data-stage": "next", "aria-label": "The next patch", disabled: next.is_none(), style: "{step} opacity: {pick(next.is_some(), 1.0, 0.3)};", onclick: move |_| go(&on, 1), super::preset_bar::Chevron { left: false } }
    }
}

/// Tap tempo, the tuner and Panic, `height` pt high; `wide`: sharing the
/// whole width.
#[component]
fn Tools(height: u32, wide: bool) -> Element {
    let rig = use_context::<Rig>();
    let bpm = rig.profile.read().tempo_bpm.round();
    let each = format!(
        "{} {}",
        button(height),
        if wide { "flex: 1; min-width: 0;" } else { "flex-shrink: 0;" }
    );
    let (tuner, tap, panic) = (rig.clone(), rig.clone(), rig.clone());
    rsx! {
        button { "data-stage": "tap", "aria-label": "Tap the tempo", style: "{each}", onpointerdown: move |_| tap.tap_tempo(), "{bpm} BPM" }
        button { "data-stage": "tuner", style: "{each}", onclick: move |_| tuner.show_tuner(true), "Tuner" }
        button { "data-stage": "panic", style: "{each} background: {VOID}; color: {DANGER_INK};", onpointerdown: move |_| super::panic_all(&panic), "Panic" }
    }
}

/// The Stage on a phone held upright: what plays, the tempo, the tuner and
/// Panic over its ten switches.
#[component]
pub(super) fn PhoneStage() -> Element {
    let rig = use_context::<Rig>();
    let playing = rig.profile.read().playing_patch().name.clone();
    rsx! {
        div { "data-signal-stage": "{playing}",
            style: "position: relative; flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; gap: 8px; color: {INK}; font-family: {FONT};",
            div { style: "flex-shrink: 0; height: 84px; display: flex; gap: 8px;", Name { name_px: 34, arrow: 56, alone: true } }
            div { style: "flex-shrink: 0; display: flex; gap: 8px;", Tools { height: 48, wide: true } }
            div { style: "flex: 1; min-height: 0; display: flex;", PhoneSwitches {} }
            if rig.tuner.read().shown {
                super::tuner::TunerOverlay {}
            }
        }
    }
}

#[component]
pub(super) fn Stage(on_close: EventHandler<()>) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let (width, height) = try_consume_context::<super::shell::WindowSize>().map_or((f64::MAX, f64::MAX), |size| *size.0.read());
    // A phone on its side; a window not measured yet (0) is a whole one.
    let short = height > 0.0 && height < SHORT;
    let Some(stack) = profile.stacks.iter().find(|stack| stack.id == profile.playing.stack).cloned() else {
        return rsx! {};
    };
    let playing = profile.playing_patch().name.clone();
    let columns = if width < NARROW { 2 } else { stack.patches.len().clamp(1, 6) };
    let (gap, head, patch_h) = if short { (6, 44, 44) } else { (10, 56, 64) };
    let name_px = if short {
        38
    } else if width < NARROW {
        44
    } else {
        84
    };
    let button = button(head);
    rsx! {
        div { "data-signal-stage": "{playing}",
            style: "position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; gap: {gap}px; box-sizing: border-box; padding: {gap}px; background: {DESK}; color: {INK}; font-family: {FONT};",
            div { style: "flex-shrink: 0; display: flex; align-items: center; gap: {gap}px;",
                button { "data-stage": "close", style: "{button}", onclick: move |_| on_close.call(()), "Edit" }
                div { style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: center; gap: 10px;",
                    if let Some(song) = super::song_now() {
                        span { "data-stage": "song", style: "min-width: 0; overflow: hidden; white-space: nowrap; font-size: 20px; font-weight: 700;", {song.title.clone().unwrap_or_default()} }
                        button { "data-stage": "next-song", "aria-label": "The next song", style: "{button} flex-shrink: 0; min-width: 56px;", onclick: move |_| song.next.call(()), super::preset_bar::Chevron { left: false } }
                    }
                }
                Tools { height: head, wide: false }
            }
            div { style: "flex: {pick(short, 2, 1)} 1 0; min-height: 0; display: flex; gap: {gap}px;", Name { name_px, arrow: if width < NARROW { 48 } else { 88 }, alone: short } }
            if stack.patches.len() > 1 {
                div { style: "flex-shrink: 0; display: grid; grid-template-columns: repeat({columns}, minmax(0, 1fr)); gap: {gap}px;",
                    for patch in stack.patches.clone() {
                        {
                            let on = patch.id == profile.playing.patch;
                            let (rig, stack) = (rig.clone(), stack.id.clone());
                            let id = patch.id.clone();
                            rsx! {
                                button { key: "{patch.id.0}", "data-stage-patch": "{patch.name}", "aria-pressed": "{on}",
                                    style: "min-width: 0; height: {patch_h}px; overflow: hidden; padding: 0 10px; border: none; border-radius: {R_MD}; background: {pick(on, INK, FILL_ON)}; color: {pick(on, DESK, INK)}; font-family: {FONT}; font-size: 18px; font-weight: 700; cursor: pointer;",
                                    onclick: move |_| rig.play_patch(&stack, &id),
                                    "{patch.name}"
                                }
                            }
                        }
                    }
                }
            }
            div { style: "flex: {pick(short, 3, 1)} 1 0; min-height: 0; display: flex; overflow: hidden; border-radius: {R_MD};", TouchSwitches { fill: true, compact: short } }
            if rig.tuner.read().shown {
                super::tuner::TunerOverlay {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_patches_run_on_from_stack_to_stack_and_stop_at_the_ends() {
        let mut profile = signal_performance::worship_guitar("/c");
        assert_eq!(along(&profile, -1), None, "the first");
        let mut walked = 1;
        while let Some(next) = along(&profile, 1) {
            assert_eq!(
                profile
                    .stacks
                    .iter()
                    .find(|stack| stack.id == next.stack)
                    .map(|stack| stack.patches.iter().any(|patch| patch.id == next.patch)),
                Some(true)
            );
            profile.playing = signal_performance::Playing {
                stack: next.stack,
                patch: next.patch,
            };
            walked += 1;
        }
        assert_eq!(
            walked,
            profile.stacks.iter().map(|stack| stack.patches.len()).sum::<usize>(),
            "every patch, once"
        );
    }

    #[test]
    fn a_swipe_goes_to_the_next_and_a_tap_or_a_scroll_nowhere() {
        assert_eq!(swiped(-80.0, 10.0), Some(1));
        assert_eq!(swiped(80.0, -10.0), Some(-1));
        assert_eq!((swiped(5.0, 3.0), swiped(-70.0, 90.0)), (None, None));
    }
}
