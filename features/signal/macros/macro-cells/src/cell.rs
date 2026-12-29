//! One macro as a flat cell, the whole of it the control: all of how it looks
//! is here.

use dioxus::prelude::*;

use crate::cells::Cells;
use crate::gesture::Press;
use crate::knob::Knob;

/// Cells a pointer crosses for the whole way.
const ACROSS: f64 = 2.5;
/// A cell narrower than this (a tablet upright's eight across) keeps its name
/// whole with less room around it, px.
const NARROW: f64 = 80.0;

// The page's colours, else Signal's.
const INK: &str = "var(--cell-ink, #ffffff)";
const INK_2: &str = "var(--cell-ink-2, rgba(255,255,255,0.56))";
const INK_3: &str = "var(--cell-ink-3, #6c6e75)";
const LINE: &str = "var(--cell-line, rgba(255,255,255,0.11))";
const MIDDLE: &str = "var(--cell-middle, rgba(255,255,255,0.4))";
const METER_OPEN: &str = "var(--cell-meter-open, #22a559)";
const METER_SHUT: &str = "var(--cell-meter-shut, #52525b)";

/// One macro, in a [`MacroCells`](crate::MacroCells).
#[component]
pub fn MacroCell(
    knob: Knob,
    /// As tall as what holds it (a phone's grid), not a bar's 44 px row.
    #[props(default)]
    tall: bool,
) -> Element {
    let cells = use_context::<Cells>();
    let id = knob.told_by().to_owned();
    // What a turn is told to answers a moment later: shown where the pointer
    // has it until then.
    let turning = use_memo(use_reactive!(|id| cells.turning(&id)));
    let mut width = use_signal(|| 120.0_f64);
    let leaves = use_callback({
        let id = id.clone();
        move |()| cells.leaves(&id)
    });
    use_drop(move || leaves.call(()));
    let held = turning();
    let at = knob.shown(held);
    let reading = knob.reading(at);
    let height = if tall {
        "flex: 1; min-height: 44px;"
    } else {
        "height: 44px; min-height: 44px;"
    };
    let room = if width() < NARROW { 5 } else { 8 };
    let pans = if cells.scrolls { "pan-y" } else { "none" };
    let from = held.unwrap_or(knob.value).clamp(0.0, 1.0);
    rsx! {
        div {
            role: "slider",
            "aria-label": "{knob.label}",
            "aria-valuetext": "{reading}",
            "data-macro": "{knob.name}",
            "data-macro-value": "{reading}",
            style: "position: relative; {height} overflow: hidden; touch-action: {pans}; user-select: none; cursor: ew-resize;",
            onresize: move |event| {
                if let Ok(size) = event.get_border_box_size()
                    && size.width > 0.0
                {
                    width.set(size.width.max(40.0));
                }
            },
            onpointerdown: move |event: PointerEvent| {
                // Only a finger scrolls what it drags.
                let scrolls = cells.scrolls && event.pointer_type() != "mouse";
                if !scrolls {
                    event.prevent_default();
                }
                event.stop_propagation();
                let at = event.client_coordinates();
                cells.press(Press {
                    pointer: event.pointer_id(),
                    id: id.clone(),
                    from,
                    at: (at.x, at.y),
                    way: *width.peek() * ACROSS,
                    scrolls,
                    types: event.modifiers().alt(),
                });
            },
            {words(&knob, at, held.is_some(), room)}
            {line(&knob, at, held.is_some(), room)}
        }
    }
}

/// The name over what it reads, that larger while a pointer has it.
fn words(knob: &Knob, at: f64, held: bool, room: u32) -> Element {
    let name_ink = if held || knob.open { INK } else { INK_2 };
    let value_ink = if knob.is_idle(at) { INK_3 } else { INK };
    let size = if held { 19 } else { 16 };
    let arrow = if knob.open { "transform: rotate(180deg);" } else { "" };
    rsx! {
        span { style: "position: relative; height: 100%; display: flex; flex-direction: column; justify-content: center; gap: 1px; padding: 0 {room}px 9px; box-sizing: border-box;",
            span { style: "min-width: 0; display: flex; align-items: center; gap: 3px; font-size: 12px; line-height: 14px; font-weight: 500; letter-spacing: -0.01em; color: {name_ink}; white-space: nowrap; overflow: hidden;",
                span { style: "overflow: hidden; text-overflow: ellipsis;", "{knob.label}" }
                if knob.more {
                    svg { key: "{knob.open}", width: "8", height: "5", view_box: "0 0 8 5", style: "flex-shrink: 0; opacity: 0.8; {arrow}",
                        path { d: "M1 1l3 3 3-3", fill: "none", stroke: "currentColor", stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                }
            }
            // As high whatever its size, so that nothing beside it moves.
            span { style: "height: 18px; font-size: {size}px; line-height: 18px; font-weight: 600; letter-spacing: -0.01em; color: {value_ink}; white-space: nowrap; font-variant-numeric: tabular-nums;",
                "{knob.reading(at)}"
            }
        }
    }
}

/// The line under the words: how far it is turned, from where, and what else
/// there is to know of it. It only shows: the whole cell is what turns.
fn line(knob: &Knob, at: f64, held: bool, room: u32) -> Element {
    let colour = &knob.colour;
    // Its effect at work: the line behind glows.
    let glow = mixed(colour, (knob.glow * 60.0).round());
    let hatched = hatch(colour);
    let swept = mixed(colour, 34.0);
    let fill = knob.fill(at);
    // A gate's tick is its threshold.
    let tick = knob.meter.filter(|_| !held).map_or(at, |(_, threshold)| threshold);
    rsx! {
        span { style: "position: absolute; left: {room}px; right: {room}px; bottom: 6px; height: 3px; border-radius: 2px; background: {LINE};",
            if knob.glow > 0.01 {
                span { style: "position: absolute; left: 0; right: 0; top: 0; bottom: 0; border-radius: 2px; background: {glow};" }
            }
            if let Some((one, other)) = knob.sweep {
                span { style: "position: absolute; top: 0; bottom: 0; left: {percent(one.min(other))}%; width: {percent((other - one).abs())}%; border-radius: 2px; background: {swept};" }
            }
            if let Some((level, _)) = knob.meter {
                span { style: "position: absolute; top: 0; bottom: 0; left: 0; width: {percent(level)}%; border-radius: 2px; background: {if level >= tick { METER_OPEN } else { METER_SHUT }};" }
            } else {
                span { style: "position: absolute; top: 0; bottom: 0; left: {percent(fill.from)}%; width: {percent(fill.to - fill.from)}%; border-radius: 2px; background: {colour};" }
            }
            if let Some(past) = fill.past {
                span { style: "position: absolute; top: 0; bottom: 0; left: {percent(fill.to)}%; width: {percent(past - fill.to)}%; background: {hatched};" }
            }
            if let Some(middle) = knob.tick() {
                span { style: "position: absolute; top: -2px; bottom: -2px; left: {percent(middle)}%; width: 1px; background: {MIDDLE};" }
            }
            if !knob.reads_off(at) {
                span { style: "position: absolute; top: -3px; bottom: -3px; left: calc({percent(tick)}% - 1.5px); width: 3px; border-radius: 2px; background: {INK};" }
            }
        }
    }
}

/// `colour` over the ground, `percent` of it.
fn mixed(colour: &str, percent: f64) -> String {
    format!("color-mix(in oklab, {colour} {percent}%, transparent)")
}

/// A wet knob's stretch past its normal level.
fn hatch(colour: &str) -> String {
    let (strong, weak) = (mixed(colour, 36.0), mixed(colour, 16.0));
    format!("repeating-linear-gradient(135deg, {strong} 0px, {strong} 4px, {weak} 4px, {weak} 8px)")
}

/// 0 to 1 as a percentage, to a tenth, for a style.
fn percent(share: f64) -> f64 {
    (share.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}
