//! The macro bar, for fingers — old Signal's tablet `macros.rs`
//! (`TouchMacroBar`) on the playing patch's macros (`signal::Chain::macros`):
//! two rows of eight flush cells (`macro_cells`, which a phone's macro page
//! draws too), and a phone's two wide columns of them. Here is what is the
//! rig's: each knob's colour and reading by its name, and its glow while its
//! effect works, from the rig's output peak.
//!
//! Cut: the sub-macro panels (▾), the live level of a level knob's param
//! (`level_of`: the knob's own value is drawn), the input-side readings
//! (the gate's meter shows its threshold only).

use dioxus::prelude::*;
use macro_cells::{Follow, Knob, MacroCell, MacroCells, Reads, Size, Turn};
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

/// A knob's colour and reading by its (lower case) name: a rig's own macros
/// say neither.
fn named(id: &str) -> (&'static str, Reads) {
    match id {
        // Old Studio's guitar macro bar's colours (its `macros.rs`).
        "gate" => ("#94A3B8", Reads::Level),
        "pre-comp" | "pre comp" | "comp" => ("#E5E7EB", Reads::Level),
        "pitch" => ("#FACC15", Reads::Level),
        "drive" => ("#F97316", Reads::Level),
        "gain" => ("#D6B36A", Reads::Relative),
        "tone" => ("#22C55E", Reads::Relative),
        "mod" => ("#7DD3FC", Reads::Wet),
        "motion" => ("#34D399", Reads::Level),
        "boost" => ("#FAFAF9", Reads::Level),
        "delay" => ("#3B82F6", Reads::Wet),
        "reverb" => ("#8B5CF6", Reads::Wet),
        "space" => ("#6366F1", Reads::Wet),
        "width" => ("#A3E635", Reads::Relative),
        // Input, Output and anything else.
        _ => ("#6B7280", Reads::Relative),
    }
}

/// A macro's colour and reading: what it says itself, else by its name.
fn look(knob: &signal::Macro) -> (&'static str, Reads) {
    let (colour, reads) = named(&knob.name.to_lowercase());
    let family = knob.family.as_str();
    (
        if signal::family::ALL.contains(&family) {
            macro_cells::colour(family)
        } else {
            colour
        },
        if knob.reads.is_empty() { reads } else { Reads::of(&knob.reads) },
    )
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

/// What a drag on macro `name` of `patch` is told by: another patch's of the
/// same name isn't it, when that is switched to under the finger.
fn id_of(patch: &str, name: &str) -> String {
    format!("{patch}/{name}")
}

/// The playing patch's macros, as the cells draw them.
fn knobs(rig: &Rig) -> Vec<Knob> {
    let profile = rig.profile.read().clone();
    let chain = &profile.playing_patch().chain;
    let bypassed = |id: &str| chain.lanes.iter().flat_map(|l| &l.blocks).any(|b| b.id == id && b.bypass);
    let out = rig.health.read().level();
    let heard = Heard {
        output: out,
        input: out,
        ..Heard::default()
    };
    chain
        .macros
        .iter()
        .map(|m| {
            let (colour, reads) = look(m);
            let off = !m.targets.is_empty() && m.targets.iter().all(|t| bypassed(&t.block));
            let value = m.value.get();
            // A level whose blocks are all off does nothing.
            let works = if off && reads == Reads::Level { 0.0 } else { value };
            let (glow, meter) = reaction(&m.name.to_lowercase(), works, heard);
            Knob {
                id: id_of(&profile.playing_id(), &m.name),
                name: m.name.clone(),
                label: m.name.clone(),
                colour: colour.into(),
                value,
                rest: rig.macro_rest(&m.name),
                reads,
                off,
                glow,
                meter,
                ..Knob::default()
            }
        })
        .collect()
}

/// A press on a cell, followed over the whole window: a drag that leaves the
/// bar goes on.
fn follow(bus: DragBus, press: Follow) {
    let Some(pointer) = press.pointer() else { return };
    bus.begin_of(pointer, move |event| match event {
        DragEvent::Move { x, y } => {
            if !press.to(x, y) {
                bus.end();
            }
        }
        DragEvent::End => press.up(),
    });
}

/// A field at `x` and `y` to type the value of macro `id` in.
fn type_value(rig: &Rig, popups: Option<PopupHost>, id: &str, x: f64, y: f64) {
    let Some(knob) = knobs(rig).into_iter().find(|knob| knob.id == id) else {
        return;
    };
    let says = format!("{} · {}", knob.label, macro_cells::readout(&knob));
    let item = Item::name("value", says, "", "Set", Vec::new());
    let rig = rig.clone();
    let typed = EventHandler::new(move |picked: Picked| {
        if let Some(to) = macro_cells::typed(&knob, &picked.text) {
            rig.set_macro(&knob.name, to);
        }
    });
    open_naming(popups, x, y, item, typed);
}

/// Cells that turn the rig's macros.
#[component]
fn RigCells(
    style: String,
    /// The page under them scrolls.
    #[props(default)]
    scrolls: bool,
    children: Element,
) -> Element {
    let rig = use_context::<Rig>();
    let popups = PopupHost::try_use();
    let bus = DragBus::try_use();
    let followed = use_callback(move |press: Follow| {
        if let Some(bus) = bus {
            follow(bus, press);
        }
    });
    let typing = rig.clone();
    rsx! {
        MacroCells {
            style,
            scrolls,
            on_turn: move |(id, turn): (String, Turn)| {
                let patch = id_of(&rig.profile.peek().playing_id(), "");
                let name = id.strip_prefix(&patch);
                match (turn, name) {
                    (Turn::Took, _) => rig.hold_knob(true),
                    (Turn::Let, _) => rig.hold_knob(false),
                    (Turn::To(to), Some(name)) => rig.set_macro(name, to),
                    (Turn::Rest, Some(name)) => rig.set_macro(name, rig.macro_rest(name)),
                    (_, None) => {}
                }
            },
            on_type: move |(id, x, y): (String, f64, f64)| type_value(&typing, popups, &id, x, y),
            on_follow: bus.map(|_| followed),
            {children}
        }
    }
}

/// The macros on a phone held upright: two wide columns (a macro turns by
/// sliding sideways, so each takes half the screen), as many rows as they
/// need, filling the height they're given; rounded and apart, as the
/// performer screen's switches are.
#[component]
pub fn PhoneMacros() -> Element {
    let rig = use_context::<Rig>();
    let knobs = knobs(&rig);
    let rows = knobs.len().div_ceil(2).max(1);
    rsx! {
        div { "data-signal-macros": "phone",
            style: "flex: 1; min-height: 0; display: flex; flex-direction: column;",
            RigCells {
                style: "flex: 1; min-height: 0; display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-rows: repeat({rows}, minmax(44px, 104px)); align-content: start; gap: 8px;",
                scrolls: true,
                if knobs.is_empty() {
                    div { style: "grid-column: 1 / 3; display: flex; align-items: center; justify-content: center; color: #8b8b94; font-family: {FONT}; font-size: 14px;",
                        "This patch has no macros."
                    }
                }
                for knob in knobs {
                    div { key: "{knob.name}", style: "min-height: 0; display: flex; flex-direction: column;",
                        MacroCell { knob, size: Size::Wide }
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
    let pad = CELLS.saturating_sub(knobs.len());
    rsx! {
        div {
            style: "position: relative;",
            RigCells {
                style: "display: grid; grid-template-columns: repeat(8, minmax(0, 1fr)); gap: 1px; background: #000;",
                for knob in knobs {
                    MacroCell { key: "{knob.name}", knob }
                }
                // An empty slot: the bar's ground, as the old panel padded a row.
                for n in 0..pad {
                    span { key: "pad{n}", style: "height: 44px; background: {SHEET_2};" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macro_that_says_how_it_looks_isnt_guessed_by_its_name() {
        let named = |family: &str, reads: &str| signal::Macro {
            name: "Drive".into(),
            family: family.into(),
            reads: reads.into(),
            ..Default::default()
        };
        assert_eq!(look(&named("", "")), ("#F97316", Reads::Level));
        assert_eq!(look(&named("space", "wet")), (macro_cells::colour("space"), Reads::Wet));
        assert_eq!(look(&named("brass", "")), ("#F97316", Reads::Level), "a word this app doesn't know");
    }
}
