//! One macro as a tile, the whole of it the control: all of how it looks is
//! here, for the rig's screens and a track's macros alike.

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::cells::Cells;
use crate::gesture::Press;
use crate::knob::{Knob, NORMAL, Reads};

/// Cells a pointer crosses for the whole way.
const ACROSS: f64 = 2.5;
/// A cell narrower than this (a tablet upright's eight across) keeps its name
/// whole with less room around it, px.
const NARROW: f64 = 80.0;

// The page's colours, else Signal's.
const INK: &str = "var(--cell-ink, #e5e7eb)";
const INK_2: &str = "var(--cell-ink-2, #a6aab3)";
const INK_3: &str = "var(--cell-ink-3, #8b9099)";
const GROUND: &str = "var(--cell-ground, #1d1e22)";
const GROUND_HELD: &str = "var(--cell-ground-held, rgba(255,255,255,0.1))";
const RING: &str = "var(--cell-ring, rgba(255,255,255,0.5))";
const TICK: &str = "var(--cell-tick, #363940)";
const METER_OPEN: &str = "var(--cell-meter-open, #22a559)";
const METER_SHUT: &str = "var(--cell-meter-shut, #52525b)";

/// How much room a cell has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Size {
    /// Flush with its neighbours in a bar: a row of 44 px.
    #[default]
    Row,
    /// A tile, two beside each other on a phone; as tall as what holds it.
    Wide,
    /// A tile, four beside each other on a phone; as tall as what holds it.
    Small,
}

/// What a [`Size`] comes to, px.
struct Fit {
    round: u32,
    /// Beside the words.
    room: u32,
    /// Between the name's letters, em.
    tracking: f64,
    value: u32,
    /// Its place, along the foot.
    tick: u32,
    /// The tick of its middle, if that isn't a wet knob's normal level.
    middle: u32,
}

impl Size {
    fn fit(self, width: f64) -> Fit {
        let wide = Fit {
            round: 14,
            room: 8,
            tracking: 0.06,
            value: 13,
            tick: 10,
            middle: 8,
        };
        match self {
            Self::Row if width < NARROW => Fit {
                round: 0,
                room: 5,
                tracking: 0.02,
                ..wide
            },
            Self::Row => Fit { round: 0, ..wide },
            Self::Wide => wide,
            Self::Small => Fit {
                round: 11,
                room: 7,
                tracking: 0.035,
                value: 14,
                tick: 7,
                middle: 6,
            },
        }
    }
}

/// One macro, in a [`MacroCells`](crate::MacroCells).
#[component]
pub fn MacroCell(knob: Knob, #[props(default)] size: Size) -> Element {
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
    let ground = if held.is_some() { GROUND_HELD } else { GROUND };
    let height = match size {
        Size::Row => "height: 44px; min-height: 44px;",
        Size::Wide | Size::Small => "flex: 1; min-height: 44px;",
    };
    let fit = size.fit(width());
    let pans = if cells.scrolls { "pan-y" } else { "none" };
    let from = held.unwrap_or(knob.value).clamp(0.0, 1.0);
    rsx! {
        div {
            role: "slider",
            "aria-label": "{knob.label}",
            "aria-valuetext": "{reading}",
            "data-macro": "{knob.name}",
            "data-macro-value": "{reading}",
            style: "position: relative; {height} border-radius: {fit.round}px; overflow: hidden; background: {ground}; touch-action: {pans}; user-select: none; cursor: ew-resize;",
            onresize: move |event| {
                if let Ok(size) = event.get_border_box_size()
                    && size.width > 0.0
                {
                    width.set(size.width.max(40.0));
                }
            },
            onpointerdown: move |event: PointerEvent| {
                // (A finger is that button too.)
                if event.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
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
            {painted(&knob, at, held.is_some(), &fit)}
            {words(&knob, at, held.is_some(), &fit)}
            if knob.open {
                span { style: "position: absolute; left: 0; right: 0; top: 0; bottom: 0; box-sizing: border-box; border: 1.5px solid {RING}; border-radius: {fit.round}px; pointer-events: none;" }
            }
        }
    }
}

/// What is under the words: the effect at work, the fill, the ticks.
fn painted(knob: &Knob, at: f64, held: bool, fit: &Fit) -> Element {
    let colour = &knob.colour;
    let glow = mixed(colour, (knob.glow * 26.0).round());
    let filled = mixed(colour, if held { 32.0 } else { 22.0 });
    let swept = mixed(colour, 60.0);
    let hatched = hatch(colour, held);
    let fill = knob.fill(at);
    let (tick_height, tick_colour) = match knob.reads {
        Reads::Wet => (fit.tick, INK_3),
        Reads::Level | Reads::Relative | Reads::Value => (fit.middle, TICK),
    };
    rsx! {
        // Its effect at work: a glow that rises and falls with it.
        if knob.glow > 0.01 {
            span { style: "position: absolute; left: 0; right: 0; top: 0; bottom: 0; background: {glow};" }
        }
        if let Some((level, threshold)) = knob.meter {
            {gate(level, if held { at } else { threshold })}
        }
        // Along the foot, clear of the words.
        if let Some(tick) = knob.tick() {
            span { style: "position: absolute; bottom: 0; height: {tick_height}px; left: {percent(tick)}%; width: 1px; background: {tick_colour};" }
        }
        span { style: "position: absolute; top: 0; bottom: 0; left: {percent(fill.from)}%; width: {percent(fill.to - fill.from)}%; background: {filled};" }
        if let Some(past) = fill.past {
            span { style: "position: absolute; top: 0; bottom: 0; left: {percent(fill.to)}%; width: {percent(past - fill.to)}%; background: {hatched};" }
        }
        if let Some((one, other)) = knob.sweep {
            span { style: "position: absolute; bottom: 0; height: 2px; left: {percent(one.min(other))}%; width: {percent((other - one).abs())}%; background: {swept};" }
        }
        // Where it is: a tick too (a line the cell's height ran through its name).
        if !knob.is_idle(at) {
            span { style: "position: absolute; bottom: 0; height: {fit.tick}px; left: calc({percent(at)}% - 1px); width: 2px; background: {colour};" }
        }
    }
}

/// A gate's meter along the foot: the level, the threshold, green while open.
fn gate(level: f64, threshold: f64) -> Element {
    let colour = if level >= threshold { METER_OPEN } else { METER_SHUT };
    rsx! {
        span { style: "position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(0,0,0,0.55);",
            span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: {percent(level)}%; background: {colour};" }
            span { style: "position: absolute; top: -2px; bottom: 0; left: calc({percent(threshold)}% - 1px); width: 2px; background: {INK};" }
        }
    }
}

/// The name over what it reads, that larger while a pointer has it.
fn words(knob: &Knob, at: f64, held: bool, fit: &Fit) -> Element {
    let name_ink = if knob.quiet || is_grey(&knob.colour) {
        INK_2.to_owned()
    } else {
        lifted(&knob.colour)
    };
    let value_ink = if knob.is_idle(at) {
        INK_3.to_owned()
    } else if knob.reads == Reads::Wet && at > NORMAL {
        lifted(&knob.colour)
    } else {
        INK.to_owned()
    };
    // A control's value is what it is about.
    let value = if knob.quiet { 16 } else { fit.value };
    let size = if held { value + 3 } else { value };
    let arrow = if knob.open { "transform: rotate(180deg);" } else { "" };
    rsx! {
        span { style: "position: relative; height: 100%; display: flex; flex-direction: column; justify-content: center; gap: 3px; padding: 0 {fit.room}px; box-sizing: border-box;",
            span { style: "min-width: 0; display: flex; align-items: center; gap: 3px; font-size: 11px; font-weight: 700; letter-spacing: {fit.tracking}em; text-transform: uppercase; color: {name_ink}; white-space: nowrap; overflow: hidden;",
                span { style: "overflow: hidden; text-overflow: ellipsis;", "{knob.label}" }
                if knob.more {
                    svg { key: "{knob.open}", width: "8", height: "5", view_box: "0 0 8 5", style: "flex-shrink: 0; opacity: 0.8; {arrow}",
                        path { d: "M1 1l3 3 3-3", fill: "none", stroke: "currentColor", stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                }
            }
            span { style: "font-size: {size}px; line-height: 1; font-weight: 700; color: {value_ink}; font-variant-numeric: tabular-nums;",
                "{knob.reading(at)}"
            }
        }
    }
}

/// `colour` over the ground, `percent` of it.
fn mixed(colour: &str, percent: f64) -> String {
    format!("color-mix(in oklab, {colour} {percent}%, transparent)")
}

/// A wet knob's stretch past its normal level.
fn hatch(colour: &str, held: bool) -> String {
    let (strong, weak) = if held { (46.0, 24.0) } else { (36.0, 16.0) };
    let (strong, weak) = (mixed(colour, strong), mixed(colour, weak));
    format!("repeating-linear-gradient(135deg, {strong} 0px, {strong} 4px, {weak} 4px, {weak} 8px)")
}

/// A colour as ink: toward white, so the darker ones still read on the ground.
fn lifted(colour: &str) -> String {
    format!("color-mix(in oklab, {colour} 78%, white)")
}

/// The colours that are greys: a name in one is in the page's ink.
fn is_grey(colour: &str) -> bool {
    matches!(
        colour.to_ascii_uppercase().as_str(),
        "#6B7280" | "#94A3B8" | "#E5E7EB" | "#FAFAF9" | "#F3F4F6" | "#D1D5DB" | "#F9FAFB" | "#E2E8F0" | "#F1F5F9" | "#CBD5E1"
    )
}

/// 0 to 1 as a percentage, to a tenth, for a style.
fn percent(share: f64) -> f64 {
    (share.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}
