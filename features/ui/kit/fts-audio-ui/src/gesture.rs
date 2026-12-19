//! The one gesture layer every value control goes through.
//!
//! Spec: `docs/spec/fx/controls.md` (`fx.control.*`). A widget says *what*
//! it edits — a [`ParamHandle`], a [`DragAxis`], a sensitivity — and calls
//! these helpers from its event handlers. It never decides for itself what a
//! modifier means, what resets, or how a wheel notch maps to a value; two
//! widgets disagreeing on that is the defect this module exists to prevent
//! (`primitives.drift-is-a-bug`).
//!
//! | gesture | helper |
//! |---|---|
//! | pointer-down on the body | [`press`] — right-click reports a menu, else `click.reset` or `click.grab` (starts the drag) |
//! | double-click on the body | [`double_click`] — `double_click.reset` |
//! | wheel | [`wheel`] — `wheel.step` (coarse / fine / ultra-fine), one step for stepped params |
//! | key on a focused control | [`key`] — the `control` context's actions (`control.step_up`, `control.reset`…) |
//! | typed text | [`parse_typed`] — `1k`, `A4`, `2x`, `50%`, unit-optional |
//!
//! What a gesture with which keys held does is the plug-in's, not the
//! widget's: its mouse map (places `control.knob`, `control.slider`,
//! `control.pad`, each with `.click`, `.double_click` and `.wheel`) and its
//! keymap (the `control` context), from the `plugin_input::SharedInput` its
//! editor provides, or the factory's where it provides none. Every action
//! run opens `plugin_input::traced`'s span.
//!
//! The live drag itself (capture, modifier ratio, re-anchoring, detent) lives
//! in [`crate::drag::DragProvider`], which reads [`drag_fineness`] from here.

use crate::drag::{begin_drag_axis, DragAxis, DragState};
use crate::param::ParamHandle;
use dioxus::prelude::*;
use dioxus_html::input_data::MouseButton;
use plugin_input::controls::{self, Control, ControlDoes, ControlKey, ControlPlace, Fineness, Trigger};
use plugin_input::{traced, Held, KeyDown, Named, Offered, PluginInput, SharedInput, Source};

// ── Constants ─────────────────────────────────────────────────────────────

/// Pixels of drag for a full 0→1 sweep on a knob.
// r[impl fx.control.drag.sensitivity]
pub const KNOB_SENSITIVITY: f64 = 150.0;
/// Pixels of drag for a full sweep on a linear slider.
pub const SLIDER_SENSITIVITY: f64 = 200.0;

/// Fine ratio: what the factory's mouse map gives Ctrl/Cmd (REAPER, Pro
/// Tools) and Shift (FabFilter, Logic).
// r[impl fx.control.fine]
pub const FINE: f64 = controls::FINE;
/// Ctrl+Shift together.
pub const ULTRA_FINE: f64 = controls::ULTRA_FINE;

/// Coarse wheel step, normalized (≈2 % of range).
// r[impl fx.control.wheel]
pub const WHEEL_STEP: f64 = 0.02;
/// Keyboard Page Up / Page Down step.
pub const PAGE_STEP: f64 = 0.10;

/// Width of the soft detent at a bipolar parameter's default, in pixels of
/// drag (`fx.control.bipolar`).
pub const DETENT_PX: f64 = 6.0;

// ── The plug-in's maps ────────────────────────────────────────────────────

/// The keys held, as the plug-in's maps hold them (Cmd is Ctrl).
fn held(mods: Modifiers) -> Held {
    Held { ctrl: mods.ctrl() || mods.meta(), shift: mods.shift(), alt: mods.alt() }
}

/// The plug-in's bindings, where its editor provides them.
fn shared() -> Option<SharedInput> {
    try_consume_context::<SharedInput>()
}

/// The plug-in's name for its spans (`plugin` where the editor provides no
/// bindings).
fn plugin() -> String {
    shared().map_or_else(|| "plugin".to_owned(), |input| input.read().plugin().to_owned())
}

/// What a gesture on `control` with `mods` held does, by the plug-in's
/// mouse map (`control.knob`, `control.slider.wheel`…), or the factory's
/// where the editor provides none.
#[must_use]
pub fn does(control: Control, trigger: Trigger, mods: Modifiers) -> Option<ControlDoes> {
    let place = ControlPlace::new(control, trigger);
    match shared() {
        Some(input) => input.read().controls().does(place, held(mods)),
        None => controls::factory_does(place, held(mods)),
    }
}

/// How many times finer than plain a drag on `control` with `mods` moves:
/// its `drag.*` behaviour's ([`FINE`], [`ULTRA_FINE`] by the factory's),
/// none when that drag is bound to nothing.
// r[impl fx.control.fine]
#[must_use]
pub fn drag_fineness(control: Control, mods: Modifiers) -> Option<f64> {
    does(control, Trigger::Drag, mods).map(ControlDoes::fineness)
}

// ── Pointer-down ──────────────────────────────────────────────────────────

/// What a pointer-down on a control's body turned into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A drag was started on the handle.
    Drag,
    /// `click.reset` (Alt-click by the factory's): reset to its default.
    Reset,
    /// Secondary button: the widget should show its context menu (or, if it
    /// has no readout, open text entry). Nothing was changed.
    Menu,
    /// The control is disabled / inert, or the press is bound to nothing.
    Ignored,
}

/// Handle a pointer-down on a control body.
///
/// Right-click is reported as [`Press::Menu`] and never starts a drag
/// (`fx.control.context-menu`); otherwise the plug-in's mouse map says
/// (`control.<kind>.click`): `click.reset` resets (`fx.control.reset`),
/// `click.grab` begins a drag on `handle` along `axis` with the given
/// sensitivity (`fx.control.capture`).
// r[impl fx.control.reset]
// r[impl fx.control.context-menu]
// r[impl fx.control.capture]
pub fn press(
    evt: &MouseEvent,
    drag: &mut Signal<DragState>,
    handle: &ParamHandle,
    control: Control,
    axis: DragAxis,
    sensitivity: f64,
) -> Press {
    if evt.trigger_button() == Some(MouseButton::Secondary) {
        evt.prevent_default();
        return Press::Menu;
    }
    match does(control, Trigger::Click, evt.modifiers()) {
        Some(ControlDoes::ClickReset) => {
            evt.prevent_default();
            traced(&plugin(), "control.reset", Source::Mouse, || handle.reset_to_default());
            Press::Reset
        }
        Some(ControlDoes::Grab) => {
            // Screen coordinates, not client. Two reasons, and the second is
            // the one that bites: client coords are relative to the viewport,
            // so a host that clamps an out-of-window pointer back inside it —
            // which `nice-plug-dioxus` must, or Blitz's hit test drops the
            // event entirely — freezes the delta at the edge. The knob stops
            // the moment your hand reaches the top of the plugin window, which
            // is well before it reaches the top of the parameter. Screen
            // coords carry the true position.
            let p = evt.screen_coordinates();
            begin_drag_axis(drag, handle.clone(), axis, p.x, p.y, sensitivity);
            drag.write().control = control;
            Press::Drag
        }
        Some(
            ControlDoes::Adjust
            | ControlDoes::AdjustFine
            | ControlDoes::AdjustFinest
            | ControlDoes::DoubleClickReset
            | ControlDoes::DoubleClickType
            | ControlDoes::Step
            | ControlDoes::StepFine
            | ControlDoes::StepFinest,
        )
        | None => Press::Ignored,
    }
}

/// Vertical-axis shorthand for [`press`] (knobs, levers drawn vertically).
pub fn press_vertical(
    evt: &MouseEvent,
    drag: &mut Signal<DragState>,
    handle: &ParamHandle,
    control: Control,
    sensitivity: f64,
) -> Press {
    press(evt, drag, handle, control, DragAxis::Vertical, sensitivity)
}

/// Double-click on a control body: what the plug-in's mouse map says
/// (`control.<kind>.double_click`; `double_click.reset` by the factory's,
/// to the parameter's default as one edit gesture). Any drag the second
/// press started is abandoned first so the reset is the gesture the host
/// records.
// r[impl fx.control.reset]
pub fn double_click(evt: &MouseEvent, drag: &mut Signal<DragState>, handle: &ParamHandle, control: Control) -> KeyOutcome {
    let does = does(control, Trigger::DoubleClick, evt.modifiers());
    if !matches!(does, Some(ControlDoes::DoubleClickReset | ControlDoes::DoubleClickType)) {
        return KeyOutcome::Unhandled;
    }
    if drag.read().active {
        drag.set(DragState::default());
    }
    if does == Some(ControlDoes::DoubleClickType) {
        // The value typed: the control's readout opens as a field.
        return KeyOutcome::OpenTextEntry;
    }
    traced(&plugin(), "control.reset", Source::Mouse, || handle.reset_to_default());
    KeyOutcome::Edited
}

// ── Wheel ─────────────────────────────────────────────────────────────────

/// Wheel over a control: one step per notch, as fine as the plug-in's
/// mouse map says (`control.<kind>.wheel`: coarse, fine, ultra-fine),
/// exactly one step for a stepped parameter, wheel-up increases. Each
/// notch is its own edit gesture.
// r[impl fx.control.wheel]
// r[impl fx.control.stepped]
pub fn wheel(evt: &WheelEvent, handle: &ParamHandle, control: Control) {
    evt.prevent_default();
    let dy = evt.delta().strip_units().y;
    let Some(step) = does(control, Trigger::Wheel, evt.modifiers()).filter(|_| dy != 0.0) else {
        return;
    };
    let direction = if dy < 0.0 { 1.0 } else { -1.0 };
    traced(&plugin(), step.name(), Source::Wheel, || {
        nudge(handle, direction, (WHEEL_STEP / step.fineness()) as f32);
    });
}

/// Move `handle` one notch: a stepped parameter snaps one step, a continuous
/// one moves by `step` (normalized). One edit gesture.
pub fn nudge(handle: &ParamHandle, direction: f32, step: f32) {
    let cur = handle.normalized();
    let next = handle.stepped_from(cur, direction, step);
    if next != cur {
        handle.set_as_gesture(next);
    }
}

// ── Keyboard ──────────────────────────────────────────────────────────────

/// What a key press on a focused control asked for beyond a value change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// The key was not one of ours.
    Unhandled,
    /// The value was changed (or reset).
    Edited,
    /// `control.type_value`: the widget should open text entry.
    OpenTextEntry,
}

/// Keyboard on a focused control: the plug-in's keymap in the `control`
/// context says which action a key runs (`control.step_up`,
/// `control.page_down`, `control.reset`, `control.type_value`…; by the
/// factory's ↑/→ increase, ↓/← decrease, fine with Ctrl or Shift, Page
/// Up/Down ±10 %, Home/End min/max, Backspace/Delete reset, Enter opens
/// text entry), under its span.
// r[impl fx.control.keyboard]
pub fn key(evt: &KeyboardEvent, handle: &ParamHandle) -> KeyOutcome {
    let input = shared().unwrap_or_else(|| SharedInput::new(PluginInput::factory(Offered::new("plugin"))));
    let mods = evt.modifiers();
    let held = key_bindings::Modifiers { ctrl: mods.ctrl(), alt: mods.alt(), shift: mods.shift(), meta: mods.meta() };
    let KeyDown::Run(call) = input.key_down(&controls::context(), &evt.key().to_string(), held) else {
        return KeyOutcome::Unhandled;
    };
    let Some(asked) = ControlKey::named(&call.name) else {
        return KeyOutcome::Unhandled;
    };
    evt.prevent_default();
    let plugin = input.read().plugin().to_owned();
    traced(&plugin, &call.name, Source::Key, || run_key(asked, handle))
}

/// A focused control's key action, run on `handle`.
fn run_key(asked: ControlKey, handle: &ParamHandle) -> KeyOutcome {
    let step = |fineness: Fineness| (WHEEL_STEP / fineness.ratio()) as f32;
    match asked {
        ControlKey::StepUp(fineness) => nudge(handle, 1.0, step(fineness)),
        ControlKey::StepDown(fineness) => nudge(handle, -1.0, step(fineness)),
        ControlKey::PageUp => nudge(handle, 1.0, PAGE_STEP as f32),
        ControlKey::PageDown => nudge(handle, -1.0, PAGE_STEP as f32),
        ControlKey::ToMin => handle.set_as_gesture(0.0),
        ControlKey::ToMax => handle.set_as_gesture(1.0),
        ControlKey::Reset => handle.reset_to_default(),
        ControlKey::TypeValue => return KeyOutcome::OpenTextEntry,
    }
    KeyOutcome::Edited
}

// ── Typed values ──────────────────────────────────────────────────────────

/// Parse what the user typed into a readout, with the shared conventions,
/// then hand the normalized form to the parameter's own parser.
///
/// Conventions (`fx.control.text-entry.parse`):
/// - unit suffix optional, case-insensitive (`-6`, `-6dB`, `-6 db`);
/// - frequency: `1k` / `2.5k` / `1khz` → Hz; note names `A4`, `C#3`, `Bb2`,
///   `C#3+13` (cents) → Hz;
/// - dB: `2x` → +6.02 dB (ratio suffix);
/// - `N%` on a non-percent parameter → N % of the normalized range;
/// - out-of-range clamps (the handle's parser clamps).
///
/// Returns `None` only when nothing could be made of the text, so the caller
/// can flash the field rather than close it (`fx.control.text-entry`).
// r[impl fx.control.text-entry.parse]
pub fn parse_typed(handle: &ParamHandle, text: &str) -> Option<f32> {
    parse_typed_at(handle, text, None)
}

/// The host's tempo, beats a minute, for whatever under it reads a value
/// typed as a note (`1/8` on a time in ms): a face that has a tempo says so
/// with [`use_host_tempo`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostTempo(pub Option<f64>);

/// The face's tempo, `tempo`, for the controls under it: a note value
/// typed on a time reads at it. Kept current as the tempo changes.
pub fn use_host_tempo(tempo: Option<f64>) {
    let mut shared = use_context_provider(|| Signal::new(HostTempo(tempo)));
    use_effect(use_reactive!(|tempo| {
        if shared.peek().0 != tempo {
            shared.set(HostTempo(tempo));
        }
    }));
}

/// A note value as a time at `bpm`, seconds: `1/4` is a beat, `1/8` half
/// of one, `1` a whole note (four beats); dotted with `.` or `d` (`1/8.`,
/// `1/8d`, half again), triplet with `t` (`1/8t`, two thirds). None for
/// anything else, or no tempo.
#[must_use]
pub fn note_seconds(text: &str, bpm: f64) -> Option<f64> {
    if !(bpm.is_finite() && bpm > 0.0) {
        return None;
    }
    let t = text.trim().to_ascii_lowercase().replace(' ', "");
    let (t, flavour) = if let Some(rest) = t.strip_suffix('.').or_else(|| t.strip_suffix('d')) {
        (rest.to_owned(), 1.5)
    } else if let Some(rest) = t.strip_suffix('t') {
        (rest.to_owned(), 2.0 / 3.0)
    } else {
        (t, 1.0)
    };
    let (top, bottom) = t.split_once('/').unwrap_or((t.as_str(), "1"));
    let (top, bottom): (f64, f64) = (top.parse().ok()?, bottom.parse().ok()?);
    if !(top > 0.0 && bottom > 0.0) {
        return None;
    }
    // A whole note is four beats (a quarter note is the beat).
    let beats = 4.0 * top / bottom * flavour;
    Some(beats * 60.0 / bpm)
}

/// [`parse_typed`], a note value (`1/8`, `1/8.`, `1/8t`) read on a time in
/// ms or s at `tempo`.
pub fn parse_typed_at(handle: &ParamHandle, text: &str, tempo: Option<f64>) -> Option<f32> {
    let raw = text.trim();
    if raw.is_empty() {
        return None;
    }
    let unit = handle.unit().to_ascii_lowercase();
    let lower = raw.to_ascii_lowercase();

    // `N%` on a non-percent parameter = N % of the normalized range.
    if !unit.contains('%') {
        if let Some(num) = lower.strip_suffix('%') {
            if let Ok(pct) = num.trim().parse::<f32>() {
                return Some((pct / 100.0).clamp(0.0, 1.0));
            }
        }
    }

    // Stepped parameters: accept an index as well as the label.
    if let Some(n) = handle.step_count() {
        if let Ok(idx) = lower.parse::<usize>() {
            if idx <= n {
                return Some(idx as f32 / n as f32);
            }
        }
    }

    let is_freq = unit.contains("hz");
    let is_db = unit.contains("db");

    // Candidates in order: the text verbatim, then each expansion.
    let mut candidates: Vec<String> = vec![raw.to_string()];

    // A note value on a time, at the host's tempo.
    if let Some(seconds) = tempo.and_then(|bpm| note_seconds(raw, bpm)) {
        if unit.trim() == "ms" {
            candidates.insert(0, format!("{:.3}", seconds * 1000.0));
        } else if unit.trim() == "s" || unit.trim() == "sec" {
            candidates.insert(0, format!("{seconds:.4}"));
        }
    }

    if is_freq {
        if let Some(hz) = parse_khz(&lower) {
            candidates.push(format!("{hz}"));
        }
        if let Some(hz) = note_name_to_hz(raw) {
            candidates.push(format!("{hz:.3}"));
        }
    }
    if is_db {
        if let Some(num) = lower.strip_suffix('x') {
            if let Ok(ratio) = num.trim().parse::<f32>() {
                if ratio > 0.0 {
                    candidates.push(format!("{:.3}", 20.0 * ratio.log10()));
                }
            }
        }
    }
    // Strip the unit (any case, with or without a space) and retry bare.
    if !unit.is_empty() {
        if let Some(bare) = lower.strip_suffix(&unit) {
            candidates.push(bare.trim().to_string());
        }
    }
    // A bare number with a spurious unit the parser does not know — keep the
    // leading numeric run.
    let numeric: String = raw
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | ','))
        .collect();
    if !numeric.is_empty() && numeric != raw {
        candidates.push(numeric.replace(',', "."));
    }

    candidates
        .iter()
        .find_map(|c| handle.string_to_normalized(c))
}

/// `1k`, `2.5k`, `1khz`, `1 khz` → Hz.
fn parse_khz(lower: &str) -> Option<f32> {
    let s = lower.replace(' ', "");
    let s = s.strip_suffix("khz").or_else(|| s.strip_suffix('k'))?;
    s.parse::<f32>().ok().map(|k| k * 1000.0)
}

/// `A4` → 440, `C#3`, `Db3`, `C#3+13` (cents), `a4-10`. Case-insensitive.
pub fn note_name_to_hz(text: &str) -> Option<f32> {
    let s = text.trim();
    let mut chars = s.chars().peekable();
    let letter = chars.next()?.to_ascii_uppercase();
    let base = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut semis: i32 = base;
    // Accidental.
    if let Some(&c) = chars.peek() {
        match c {
            '#' | '♯' => {
                semis += 1;
                chars.next();
            }
            'b' | '♭' => {
                semis -= 1;
                chars.next();
            }
            _ => {}
        }
    }
    let rest: String = chars.collect();
    if rest.is_empty() {
        return None;
    }
    // Octave, then optional +/- cents.
    let split = rest
        .char_indices()
        .skip(1)
        .find(|(_, c)| *c == '+' || *c == '-')
        .map(|(i, _)| i);
    let (oct_s, cents_s) = match split {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest.as_str(), ""),
    };
    let octave: i32 = oct_s.trim().parse().ok()?;
    let cents: f32 = if cents_s.is_empty() {
        0.0
    } else {
        cents_s.trim().parse().ok()?
    };
    let midi = (octave + 1) * 12 + semis;
    let hz = 440.0 * 2f32.powf((midi as f32 - 69.0 + cents / 100.0) / 12.0);
    Some(hz)
}

#[cfg(test)]
mod typed_tests {
    use super::{note_seconds, parse_khz};

    /// At 120 bpm a beat is half a second: a quarter note.
    #[test]
    fn a_note_value_is_a_time_at_the_tempo() {
        let at = |text: &str| note_seconds(text, 120.0).map(|s| (s * 1000.0).round());
        assert_eq!(at("1/4"), Some(500.0));
        assert_eq!(at("1/8"), Some(250.0));
        assert_eq!(at("1/8."), Some(375.0), "dotted: half again");
        assert_eq!(at("1/8d"), Some(375.0));
        assert_eq!(at("1/8t"), Some(167.0), "triplet: two thirds");
        assert_eq!(at("1/16 T"), Some(83.0));
        assert_eq!(at("1"), Some(2000.0), "a whole note, four beats");
        assert_eq!(at("2/1"), Some(4000.0));
        assert_eq!((at("abc"), at("0/4"), at("1/0")), (None, None, None));
        assert_eq!(note_seconds("1/4", 0.0), None, "no tempo, no time");
    }

    #[test]
    fn kilohertz_reads_as_hertz() {
        assert_eq!((parse_khz("1k"), parse_khz("2.5 khz"), parse_khz("440")), (Some(1000.0), Some(2500.0), None));
    }
}
