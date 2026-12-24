//! The rig on stage: what's playing read from across a stage, every patch
//! of its stack and all ten switches under a finger, the tempo, the tuner
//! and Panic. The whole page while it's up; Edit (or Escape) goes back.

use dioxus::prelude::*;
use signal_performance::{PatchId, Profile, StackId};

use super::switches::{TouchSwitches, ink_on};
use super::tokens::*;
use crate::adapter::Rig;

/// Under this width the patches go two to a row, and the name is smaller.
const NARROW: f64 = 700.0;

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
        .flat_map(|stack| stack.patches.iter().map(|patch| At { stack: stack.id.clone(), patch: patch.id.clone(), name: patch.name.clone() }))
        .collect();
    let on = all.iter().position(|at| at.stack == profile.playing.stack && at.patch == profile.playing.patch)?;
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

#[component]
pub(super) fn Stage(on_close: EventHandler<()>) -> Element {
    let rig = use_context::<Rig>();
    let profile = rig.profile.read().clone();
    let narrow = try_consume_context::<super::shell::WindowSize>().is_some_and(|size| size.0.read().0 < NARROW);
    let stack = profile.stacks.iter().find(|stack| stack.id == profile.playing.stack).cloned();
    let Some(stack) = stack else { return rsx! {} };
    let playing = profile.playing_patch().name.clone();
    let (before, next) = (along(&profile, -1), along(&profile, 1));
    let mut from = use_signal(|| None::<(f64, f64)>);
    let (name_px, columns) = if narrow { (44, 2) } else { (84, stack.patches.len().clamp(1, 6)) };
    let button = format!("height: 56px; padding: 0 20px; border: none; border-radius: {R_MD}; background: {FILL_ON}; color: {INK}; font-family: {FONT}; font-size: 17px; font-weight: 650; cursor: pointer;");
    let step = format!("flex: 0 0 auto; width: {}px; align-self: stretch; border: none; border-radius: {R_MD}; background: {FILL}; cursor: pointer; display: flex; align-items: center; justify-content: center;", if narrow { 48 } else { 88 });
    let (swipes, back, on, tuner, tap, panic) = (rig.clone(), rig.clone(), rig.clone(), rig.clone(), rig.clone(), rig.clone());
    rsx! {
        div { "data-signal-stage": "{playing}",
            style: "position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 10px; box-sizing: border-box; padding: 10px; background: {DESK}; color: {INK}; font-family: {FONT};",
            div { style: "flex-shrink: 0; display: flex; align-items: center; gap: 10px;",
                button { "data-stage": "close", style: "{button}", onclick: move |_| on_close.call(()), "Edit" }
                div { style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: center; gap: 10px;",
                    if let Some(song) = super::song_now() {
                        span { "data-stage": "song", style: "min-width: 0; overflow: hidden; white-space: nowrap; font-size: 20px; font-weight: 700;", {song.title.clone().unwrap_or_default()} }
                        button { "data-stage": "next-song", "aria-label": "The next song", style: "{button}", onclick: move |_| song.next.call(()), super::preset_bar::Chevron { left: false } }
                    }
                }
                button { "data-stage": "tap", "aria-label": "Tap the tempo", style: "{button} min-width: 128px;", onpointerdown: move |_| tap.tap_tempo(), "{profile.tempo_bpm.round()} BPM" }
                button { "data-stage": "tuner", style: "{button}", onclick: move |_| tuner.show_tuner(true), "Tuner" }
                button { "data-stage": "panic", style: "{button} background: {VOID}; color: {DANGER_INK};", onpointerdown: move |_| super::panic_all(&panic), "Panic" }
            }
            div { style: "flex: 1 1 0; min-height: 0; display: flex; gap: 10px;",
                button { "data-stage": "before", "aria-label": "The patch before", disabled: before.is_none(), style: "{step} opacity: {pick(before.is_some(), 1.0, 0.3)};", onclick: move |_| go(&back, -1), super::preset_bar::Chevron { left: true } }
                div {
                    style: "flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; overflow: hidden; border-radius: {R_MD}; background: {stack.colour}; color: {ink_on(&stack.colour)}; text-align: center; touch-action: none;",
                    onpointerdown: move |e: PointerEvent| from.set(Some((e.client_coordinates().x, e.client_coordinates().y))),
                    onpointerup: move |e: PointerEvent| {
                        let up = e.client_coordinates();
                        if let Some(by) = from.take().and_then(|(x, y)| swiped(up.x - x, up.y - y)) {
                            go(&swipes, by);
                        }
                    },
                    onpointerleave: move |_| from.set(None),
                    span { style: "font-size: 20px; font-weight: 650; opacity: 0.75;", "{stack.name}" }
                    span { style: "max-width: 100%; overflow: hidden; font-size: {name_px}px; font-weight: 800; line-height: 1.05;", "{playing}" }
                    if let Some(next) = &next {
                        span { "data-stage-next": "{next.name}", style: "font-size: 20px; opacity: 0.75;", "{next.name}" }
                    }
                }
                button { "data-stage": "next", "aria-label": "The next patch", disabled: next.is_none(), style: "{step} opacity: {pick(next.is_some(), 1.0, 0.3)};", onclick: move |_| go(&on, 1), super::preset_bar::Chevron { left: false } }
            }
            if stack.patches.len() > 1 {
                div { style: "flex-shrink: 0; display: grid; grid-template-columns: repeat({columns}, minmax(0, 1fr)); gap: 8px;",
                    for patch in stack.patches.clone() {
                        {
                            let on = patch.id == profile.playing.patch;
                            let (rig, stack) = (rig.clone(), stack.id.clone());
                            let id = patch.id.clone();
                            rsx! {
                                button { key: "{patch.id.0}", "data-stage-patch": "{patch.name}", "aria-pressed": "{on}",
                                    style: "min-width: 0; height: 64px; overflow: hidden; padding: 0 10px; border: none; border-radius: {R_MD}; background: {pick(on, INK, FILL_ON)}; color: {pick(on, DESK, INK)}; font-family: {FONT}; font-size: 18px; font-weight: 700; cursor: pointer;",
                                    onclick: move |_| rig.play_patch(&stack, &id),
                                    "{patch.name}"
                                }
                            }
                        }
                    }
                }
            }
            div { style: "flex: 1 1 0; min-height: 0; display: flex; overflow: hidden; border-radius: {R_MD};", TouchSwitches { fill: true } }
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
            assert_eq!(profile.stacks.iter().find(|stack| stack.id == next.stack).map(|stack| stack.patches.iter().any(|patch| patch.id == next.patch)), Some(true));
            profile.playing = signal_performance::Playing { stack: next.stack, patch: next.patch };
            walked += 1;
        }
        assert_eq!(walked, profile.stacks.iter().map(|stack| stack.patches.len()).sum::<usize>(), "every patch, once");
    }

    #[test]
    fn a_swipe_goes_to_the_next_and_a_tap_or_a_scroll_nowhere() {
        assert_eq!(swiped(-80.0, 10.0), Some(1));
        assert_eq!(swiped(80.0, -10.0), Some(-1));
        assert_eq!((swiped(5.0, 3.0), swiped(-70.0, 90.0)), (None, None));
    }
}
