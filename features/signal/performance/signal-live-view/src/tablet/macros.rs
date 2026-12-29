//! The macro bar, for fingers — old Signal's tablet `macros.rs`
//! (`TouchMacroBar`, `Cell`) on the playing patch's macros
//! (`signal::Chain::macros`): two rows of eight flush cells; each reads
//! one of three ways:
//!
//!   level     0–100%, 0 is off. Gate, Comp, Pitch, Drive, Boost.
//!   wet       0–200%, its normal level in the middle (none tonight).
//!   relative  ± around its rest. Output.
//!
//! Slide sideways anywhere on a cell to turn it (a full sweep is 2.5
//! cells); double-tap puts it back to rest (the starter's value for that
//! scene, else the middle); Alt and a double-click, its value typed. A glow rises behind a knob while its effect
//! works, from the rig's output peak.
//!
//! Cut: the sub-macro panels (▾), the live level of a level knob's param
//! (`level_of`: the knob's own value is drawn), the input-side readings
//! (the gate's meter shows its threshold only).

use std::time::Duration;

use dioxus::prelude::*;
use signal_widgets::PopupHost;
use signal_widgets::drag_bus::{DragBus, DragEvent};

use super::menu::{Item, Picked, open_naming};
use super::tokens::*;
use crate::adapter::Rig;

/// The bar's height with the rule under it: two 44pt rows, the hairline
/// between, plus 1. The setlist's header matches it.
pub const MACRO_BAR_H: u32 = 44 * 2 + 1 + 1;
// The header rows line up with the bar (old `tokens.rs`'s check).
const _: () = assert!(HEADER_H == MACRO_BAR_H);

/// Cells in the bar: two rows of eight.
const CELLS: usize = 16;

/// One knob as the bar draws it (old `MacroKnobView`'s fields it read).
#[derive(Clone, PartialEq, Debug)]
struct Knob {
    /// The macro's name (what turning it sends).
    name: String,
    /// Lower case: what `reaction` keys on.
    id: String,
    color: String,
    value: f64,
    rest: f64,
    scale: String,
    /// Every block it moves is off: a level knob reads 0 (old `level_of`).
    off: bool,
}

/// A knob's colour and reading, by its name (the rig set them before).
fn look(id: &str) -> (&'static str, &'static str) {
    match id {
        // Old Studio's guitar macro bar's colours (its `macros.rs`).
        "gate" => ("#94A3B8", "level"),
        "pre-comp" | "pre comp" | "comp" => ("#E5E7EB", "level"),
        "pitch" => ("#FACC15", "level"),
        "drive" => ("#F97316", "level"),
        "gain" => ("#D6B36A", "relative"),
        "tone" => ("#22C55E", "relative"),
        "mod" => ("#7DD3FC", "wet"),
        "motion" => ("#34D399", "level"),
        "boost" => ("#FAFAF9", "level"),
        "delay" => ("#3B82F6", "wet"),
        "reverb" => ("#8B5CF6", "wet"),
        "space" => ("#6366F1", "wet"),
        "width" => ("#A3E635", "relative"),
        // Input, Output and anything else.
        _ => ("#6B7280", "relative"),
    }
}

/// What the rig is hearing, as the bar reacts to it (0..1 each).
#[derive(Clone, Copy, PartialEq, Default)]
struct Heard {
    input: f64,
    output: f64,
    squash: f64,
    /// Delay, reverb, modulation, tremolo: what each adds now.
    delay: f64,
    reverb: f64,
    modulation: f64,
    tremolo: f64,
}

/// A knob's glow while its effect works, and the gate's meter.
fn reaction(id: &str, v: f64, h: Heard) -> (f64, Option<(f64, f64)>) {
    // A wet knob's normal level sits at the middle.
    let wet = (v * 2.0).min(1.0);
    match id {
        "gate" => (0.0, Some((h.input, v))),
        "pre-comp" | "comp" => (h.squash * v, None),
        "drive" => (h.input * v, None),
        "boost" | "pitch" => (if v > 0.0 { h.input * 0.7 } else { 0.0 }, None),
        "gain" => (h.input * 0.35, None),
        "output" => (h.output * 0.3, None),
        "delay" => (h.delay * wet, None),
        "reverb" => (h.reverb * wet, None),
        "space" => (h.reverb * 0.6 * wet, None),
        "clarity" => (h.delay * v, None),
        "mod" => (if v > 0.0 { h.modulation * wet * 0.7 } else { 0.0 }, None),
        "motion" => (if v > 0.0 { h.tremolo * v } else { 0.0 }, None),
        _ => (0.0, None),
    }
}

/// The colours the bar draws grey (its label in ink, not lifted).
fn greyish(colour: &str) -> bool {
    matches!(
        colour.to_ascii_uppercase().as_str(),
        "#6B7280" | "#94A3B8" | "#E5E7EB" | "#FAFAF9" | "#F3F4F6" | "#D1D5DB" | "#F9FAFB" | "#E2E8F0" | "#F1F5F9" | "#CBD5E1"
    )
}

/// The playing patch's macros, as the bar draws them.
fn knobs(rig: &Rig) -> Vec<Knob> {
    let profile = rig.profile.read().clone();
    let chain = &profile.playing_patch().chain;
    let bypassed = |id: &str| chain.lanes.iter().flat_map(|l| &l.blocks).any(|b| b.id == id && b.bypass);
    chain
        .macros
        .iter()
        .map(|m| {
            let id = m.name.to_lowercase();
            let (color, scale) = look(&id);
            let off = !m.targets.is_empty() && m.targets.iter().all(|t| bypassed(&t.block));
            Knob {
                name: m.name.clone(),
                id,
                color: color.into(),
                value: m.value.get(),
                rest: rig.macro_rest(&m.name),
                scale: scale.into(),
                off,
            }
        })
        .collect()
}

/// The macros on a phone held upright: two wide columns (a macro turns by
/// sliding sideways, so each takes half the screen), as many rows as they
/// need, filling the height they're given; rounded and apart, as the
/// performer screen's switches are.
#[component]
pub fn PhoneMacros() -> Element {
    let rig = use_context::<Rig>();
    let knobs = knobs(&rig);
    // Each patch its own cells: one held as the patch changes is let go, or
    // it would put this patch's macro where the last one's was.
    let playing = rig.profile.read().playing_id();
    let out = rig.health.read().level();
    let heard = Heard {
        output: out,
        input: out,
        ..Heard::default()
    };
    let rows = knobs.len().div_ceil(2).max(1);
    rsx! {
        div { "data-signal-macros": "phone",
            style: "flex: 1; min-height: 0; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-rows: repeat({rows}, minmax(44px, 104px)); align-content: start; gap: 8px;",
            if knobs.is_empty() {
                div { style: "grid-column: 1 / 3; display: flex; align-items: center; justify-content: center; color: #8b8b94; font-family: {FONT}; font-size: 14px;",
                    "This patch has no macros."
                }
            }
            for k in knobs.into_iter() {
                div { key: "{playing}/{k.id}", style: "min-height: 0; border-radius: 14px; overflow: hidden; display: flex; flex-direction: column;",
                    Cell {
                        id: k.id.clone(),
                        name: k.name.clone(),
                        label: k.name.clone(),
                        colour: k.color.clone(),
                        value: k.value,
                        rest: k.rest,
                        scale: k.scale.clone(),
                        level: (k.off && k.scale == "level").then_some(0.0),
                        more: false,
                        open: false,
                        heard,
                        tall: true,
                        on_tap: move |()| {},
                    }
                }
            }
        }
    }
}

#[component]
pub fn TouchMacroBar() -> Element {
    let rig = use_context::<Rig>();
    let knobs = knobs(&rig);
    // Each patch its own cells: one held as the patch changes is let go, or
    // it would put this patch's macro where the last one's was.
    let playing = rig.profile.read().playing_id();
    let out = rig.health.read().level();
    let heard = Heard {
        output: out,
        input: out,
        ..Heard::default()
    };
    let pad = CELLS.saturating_sub(knobs.len());
    rsx! {
        div {
            style: "position: relative;",
            div { style: "display: grid; grid-template-columns: repeat(8, minmax(0, 1fr)); gap: 1px; background: #000;",
                for k in knobs.iter().cloned() {
                    Cell {
                        key: "{playing}/{k.id}",
                        id: k.id.clone(),
                        name: k.name.clone(),
                        label: k.name.clone(),
                        colour: k.color.clone(),
                        value: k.value,
                        rest: k.rest,
                        scale: k.scale.clone(),
                        level: (k.off && k.scale == "level").then_some(0.0),
                        more: false,
                        open: false,
                        heard,
                        on_tap: move |()| {},
                    }
                }
                // An empty slot: the bar's ground, as the old panel padded a row.
                for n in 0..pad {
                    span { key: "pad{n}", style: "height: 44px; background: {SHEET_2};" }
                }
            }
        }
    }
}
/// One macro: the whole cell is the control, drawn by its scale — a level
/// fills from the left (0 is off); a wet knob fills from the left with its
/// normal level marked in the middle and the stretch past it hatched; a
/// relative knob fills from the centre (its rest).
#[component]
fn Cell(
    id: String,
    /// The macro's name, as turning it sends it.
    name: String,
    label: String,
    colour: String,
    value: f64,
    rest: f64,
    scale: String,
    level: Option<f64>,
    more: bool,
    open: bool,
    heard: Heard,
    /// As tall as what holds it (a phone's grid), not the bar's 44pt row.
    #[props(default)]
    tall: bool,
    on_tap: EventHandler<()>,
) -> Element {
    let rig = use_context::<Rig>();
    let bus = DragBus::try_use();
    let popups = PopupHost::try_use();
    let height = if tall { "flex: 1; min-height: 44px;" } else { "height: 44px;" };
    let active = use_signal(|| false);
    // While a finger turns it, the cell shows where the finger is (the rig
    // answers a moment later).
    let mut live = use_signal(|| None::<f64>);
    let mut width = use_signal(|| 120.0_f64);
    // A press came down in the last 300 ms: the next is a double-tap. Each
    // press its own window (a later one's timer leaves it be).
    let mut recent = use_signal(|| false);
    let mut presses = use_signal(|| 0u32);
    // A level reads what the patch sets: its first param's live value
    // (0 when its block is off), not the knob's offset from rest.
    let v = match (scale == "level", live(), level) {
        (_, Some(x), None) | (false, Some(x), _) => x,
        (true, _, Some(l)) => l,
        _ => value,
    }
    .clamp(0.0, 1.0);
    let (wet, relative) = (scale == "wet", scale == "relative");
    let offset = ((v - rest) * 200.0).round() as i32;
    let pct = (v * if wet { 200.0 } else { 100.0 }).round() as i32;
    let readout = if relative {
        if offset > 0 { format!("+{offset}") } else { format!("{offset}") }
    } else if pct == 0 {
        "off".to_string()
    } else if wet && pct == 200 {
        "wet".to_string()
    } else {
        format!("{pct}%")
    };
    let quiet = if relative { offset == 0 } else { pct == 0 };
    let (lo, hi) = if relative { (v.min(rest), v.max(rest)) } else { (0.0, v) };
    let fill_hi = if wet { hi.min(0.5) } else { hi };
    let (glow, meter) = reaction(&id, v, heard);
    let label_ink = if greyish(&colour) { INK_2.to_string() } else { lift(&colour) };
    let value_ink = if quiet {
        INK_3.to_string()
    } else if wet && v > 0.5 {
        lift(&colour)
    } else {
        INK.to_string()
    };
    let bg = if open {
        UP
    } else if active() {
        FILL_ON
    } else {
        SHEET_2
    };
    let fill = format!("color-mix(in oklab, {colour} {}%, transparent)", if active() { 32 } else { 22 });
    let hatch = format!(
        "repeating-linear-gradient(135deg, color-mix(in oklab, {colour} {a}%, transparent) 0px, color-mix(in oklab, {colour} {a}%, transparent) 4px, color-mix(in oklab, {colour} {b}%, transparent) 4px, color-mix(in oklab, {colour} {b}%, transparent) 8px)",
        a = if active() { 46 } else { 36 },
        b = if active() { 24 } else { 16 }
    );
    let glow_bg = format!("color-mix(in oklab, {colour} {}%, transparent)", (glow * 26.0).round() as i32);
    let mid_line = if wet { ("10px", INK_3) } else { ("8px", RULE_STRONG) };
    let send = {
        let rig = rig.clone();
        let name = name.clone();
        move |x: f64| rig.set_macro(&name, x)
    };
    // A narrow cell (a tablet upright's eight across) keeps its name whole:
    // less padding and tracking under 80pt.
    let (pad, tracking) = if width() < 80.0 { (5, 0.02) } else { (8, 0.06) };
    rsx! {
        div {
            role: "slider",
            "aria-label": "{label}",
            "aria-valuetext": "{readout}",
            "data-macro": "{name}",
            "data-macro-value": "{readout}",
            style: "position: relative; {height} overflow: hidden; background: {bg}; touch-action: none; user-select: none; cursor: ew-resize;",
            onmounted: move |e| {
                let el = e.data();
                spawn(async move {
                    if let Ok(r) = el.get_client_rect().await {
                        width.set(r.width().max(40.0));
                    }
                });
            },
            onpointerdown: {
                let send = send.clone();
                let rig = rig.clone();
                let (name, label, readout, scale) = (name.clone(), label.clone(), readout.clone(), scale.clone());
                move |e: PointerEvent| {
                    // The press is the cell's to drag: no panning under it.
                    e.prevent_default();
                    e.stop_propagation();
                    // A second press within 300 ms of the last: back to rest.
                    let mine = presses() + 1;
                    presses.set(mine);
                    // With Alt, its value typed.
                    if recent() {
                        recent.set(false);
                        live.set(None);
                        if e.modifiers().alt() {
                            let at = e.client_coordinates();
                            let item = Item::name("value", format!("{label} · {readout}"), "", "Set", Vec::new());
                            let (rig, name, scale) = (rig.clone(), name.clone(), scale.clone());
                            let typed = EventHandler::new(move |picked: Picked| {
                                if let Some(to) = typed_value(&picked.text, &scale, rest) {
                                    rig.set_macro(&name, to);
                                }
                            });
                            open_naming(popups, at.x, at.y, item, typed);
                        } else {
                            rig.set_macro(&name, rest);
                        }
                        return;
                    }
                    recent.set(true);
                    spawn(async move {
                        futures_timer::Delay::new(Duration::from_millis(300)).await;
                        if presses() == mine {
                            recent.set(false);
                        }
                    });
                    let x0 = e.client_coordinates().x;
                    // From the knob's own value (a level knob shows its
                    // param's level, but turns the knob).
                    let v0 = live().unwrap_or(value).clamp(0.0, 1.0);
                    let span = width() * 2.5;
                    let send = send.clone();
                    let Some(bus) = bus else { return };
                    let moved_cell = std::rc::Rc::new(std::cell::Cell::new(false));
                    let flag = moved_cell.clone();
                    bus.begin(move |ev| {
                    // Signals are handles: copied in, set through the copy.
                    let (mut active, mut live) = (active, live);
                    match ev {
                        DragEvent::Move { x, .. } => {
                            if !flag.get() && (x - x0).abs() < 4.0 {
                                return;
                            }
                            if !flag.get() {
                                active.set(true);
                            }
                            flag.set(true);
                            let nv = (v0 + (x - x0) / span).clamp(0.0, 1.0);
                            live.set(Some(nv));
                            send(nv);
                        }
                        DragEvent::End => {
                            active.set(false);
                            live.set(None);
                            if !flag.get() {
                                // A tap: its sub-macros, at once.
                                on_tap.call(());
                            }
                        }
                    }
                    });
                }
            },
            // Open: its colour along the foot (a bar — Blitz draws no inset shadow).
            if open {
                span { style: "position: absolute; left: 0; right: 0; bottom: 0; height: 2px; background: {colour};" }
            }
            // Its effect at work: a glow that rises and falls with it.
            if glow > 0.01 {
                span { style: "position: absolute; left: 0; right: 0; top: 0; bottom: 0; background: {glow_bg};" }
            }
            // The gate's meter along the foot: the level, the threshold, green while open.
            if let Some((level, mark)) = meter {
                span { style: "position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(0,0,0,0.55);",
                    span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: {pct_of(level)}%; background: {pick(level >= mark, LIVE, GATE_SHUT)};" }
                    span { style: "position: absolute; top: -2px; bottom: 0; left: calc({pct_of(mark)}% - 1px); width: 2px; background: {INK};" }
                }
            }
            // The middle: rest for a relative knob, the normal level for a
            // wet one — a tick along the foot, clear of the words.
            if scale != "level" {
                span { style: "position: absolute; bottom: 0; height: {mid_line.0}; left: 50%; width: 1px; background: {mid_line.1};" }
            }
            span { style: "position: absolute; top: 0; bottom: 0; left: {pct_of(lo)}%; width: {pct_of(fill_hi - lo)}%; background: {fill};" }
            if wet && v > 0.5 {
                span { style: "position: absolute; top: 0; bottom: 0; left: 50%; width: {pct_of(v - 0.5)}%; background: {hatch};" }
            }
            // Where it sits: the fill's edge, a tick along the foot (a line
            // the cell's height ran through its label).
            if !quiet {
                span { style: "position: absolute; bottom: 0; height: 10px; left: calc({pct_of(v)}% - 1px); width: 2px; background: {colour};" }
            }
            span { style: "position: relative; height: 100%; display: flex; flex-direction: column; justify-content: center; gap: 3px; padding: 0 {pad}px; box-sizing: border-box;",
                span { style: "min-width: 0; display: flex; align-items: center; gap: 3px; font-size: 11px; font-weight: 700; letter-spacing: {tracking}em; text-transform: uppercase; color: {label_ink}; white-space: nowrap; overflow: hidden;",
                    span { style: "overflow: hidden; text-overflow: ellipsis;", "{label}" }
                    if more {
                        svg { key: "{open}", width: "8", height: "5", view_box: "0 0 8 5", style: "flex-shrink: 0; opacity: 0.8; {pick(open, ROTATED, NOTHING)}",
                            path { d: "M1 1l3 3 3-3", fill: "none", stroke: "{label_ink}", stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                        }
                    }
                }
                span { style: "font-size: {pick(active(), 16, 13)}px; line-height: 1; font-weight: 700; color: {value_ink}; font-variant-numeric: tabular-nums;",
                    "{readout}"
                }
            }
        }
    }
}

/// What's typed for a macro of `scale` resting at `rest`, as the cell reads
/// it out ("50", "50%", "off", "wet", "-20"), as the knob's 0..1. None when
/// it's no value.
fn typed_value(text: &str, scale: &str, rest: f64) -> Option<f64> {
    let text = text.trim().trim_end_matches('%').trim();
    let number = match text.to_ascii_lowercase().as_str() {
        "off" => 0.0,
        "wet" if scale == "wet" => 200.0,
        // A minus as a phone's keyboard may write it.
        _ => text.replace('\u{2212}', "-").parse::<f64>().ok().filter(|n| n.is_finite())?,
    };
    let to = match scale {
        "relative" => rest + number / 200.0,
        "wet" => number / 200.0,
        _ => number / 100.0,
    };
    Some(to.clamp(0.0, 1.0))
}

/// 0..1 as a whole percentage, for a style.
fn pct_of(x: f64) -> f64 {
    (x.clamp(0.0, 1.0) * 1000.0).round() / 10.0
}

const ROTATED: &str = "transform: rotate(180deg);";
/// The gate's level while it is shut.
const GATE_SHUT: &str = "#52525b";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_typed_as_the_cell_reads_it_out() {
        assert_eq!(typed_value("50%", "level", 0.0), Some(0.5));
        assert_eq!(typed_value(" 140 ", "level", 0.0), Some(1.0), "no further than it turns");
        assert_eq!(typed_value("100", "wet", 0.5), Some(0.5), "its normal level is the middle");
        assert_eq!(typed_value("wet", "wet", 0.5), Some(1.0));
        assert_eq!(typed_value("off", "level", 0.3), Some(0.0));
        assert_eq!(typed_value("-20", "relative", 0.5), Some(0.4));
        assert_eq!(typed_value("+20", "relative", 0.5), Some(0.6));
        assert_eq!(typed_value("loud", "level", 0.0), None);
        assert_eq!(typed_value("", "level", 0.0), None);
        assert_eq!(typed_value("nan", "level", 0.0), None);
    }
}
