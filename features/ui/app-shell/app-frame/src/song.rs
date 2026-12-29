//! The song's display in the control bar, as a score's head reads: the
//! tempo as its metronome mark (the note it counts, "=", the beats a
//! minute, dragged or typed), the meter stacked (typed) and the key in a
//! chip (typed). Session's and Keyflow's alike (the owner, 2026-12-18):
//! the face draws what it's told and says what was asked; the app does it.

use dioxus::prelude::*;

use crate::bar::{Divider, Group};
use crate::look::{DIM, FAINT, INK, RAISED};

/// The note a tempo is counted in: the BPM shows as so many of these a
/// minute (the transport's tempo is in quarter notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteValue {
    Half,
    Quarter,
    DottedQuarter,
    Eighth,
}

impl NoteValue {
    pub const ALL: [NoteValue; 4] = [NoteValue::Half, NoteValue::Quarter, NoteValue::DottedQuarter, NoteValue::Eighth];

    /// How many of this note a quarter note is.
    #[must_use]
    pub fn per_quarter(self) -> f64 {
        match self {
            NoteValue::Half => 0.5,
            NoteValue::Quarter => 1.0,
            NoteValue::DottedQuarter => 2.0 / 3.0,
            NoteValue::Eighth => 2.0,
        }
    }

    /// The note a meter is counted in: a dotted quarter in 6/8, 9/8 and
    /// 12/8, a quarter in the others.
    #[must_use]
    pub fn counted_in(numerator: u16, denominator: u16) -> Self {
        if denominator == 8 && numerator > 3 && numerator.is_multiple_of(3) {
            NoteValue::DottedQuarter
        } else {
            NoteValue::Quarter
        }
    }

    /// The note drawn (the font has no music symbols): a head, a stem,
    /// an eighth's flag, a dotted note's dot.
    pub fn drawn(self, ink: &'static str) -> Element {
        let hollow = self == NoteValue::Half;
        rsx! {
            svg { width: "14", height: "18", view_box: "0 0 14 18", style: "width:14px; height:18px;",
                ellipse { cx: "5", cy: "14", rx: "3.4", ry: "2.5", fill: if hollow { "none" } else { ink }, stroke: ink, stroke_width: "1.3", transform: "rotate(-20 5 14)" }
                path { d: "M8 13.5V2", stroke: ink, stroke_width: "1.3" }
                if self == NoteValue::Eighth {
                    path { d: "M8 2c0 3 4 3.5 4 7", fill: "none", stroke: ink, stroke_width: "1.3", stroke_linecap: "round" }
                }
                if self == NoteValue::DottedQuarter {
                    circle { cx: "11.5", cy: "14", r: "1.2", fill: ink }
                }
            }
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            NoteValue::Half => "Half note",
            NoteValue::Quarter => "Quarter note",
            NoteValue::DottedQuarter => "Dotted quarter",
            NoteValue::Eighth => "Eighth note",
        }
    }
}

/// The tempo as `note` counts it, a quarter-note `bpm` said so.
#[must_use]
pub fn shown_bpm(bpm: f64, note: NoteValue) -> f64 {
    bpm * note.per_quarter()
}

/// The tempo a double click goes back to: the song's (`song_bpm`, quarter
/// notes a minute), or 120 when it has none that plays.
#[must_use]
pub fn home_bpm(song_bpm: f64) -> f64 {
    if song_bpm.is_finite() && song_bpm > 0.0 { song_bpm } else { 120.0 }
}

/// A tempo typed in `note`s back to quarter notes, if it's one.
#[must_use]
pub fn typed_bpm(text: &str, note: NoteValue) -> Option<f64> {
    let bpm = text.trim().parse::<f64>().ok()? / note.per_quarter();
    (20.0..=400.0).contains(&bpm).then_some(bpm)
}

/// A time signature typed as `7/8`, if it's one.
#[must_use]
pub fn typed_meter(text: &str) -> Option<(u16, u16)> {
    let (top, bottom) = text.trim().split_once('/')?;
    let (top, bottom) = (top.trim().parse::<u16>().ok()?, bottom.trim().parse::<u16>().ok()?);
    ((1..=64).contains(&top) && [1, 2, 4, 8, 16, 32, 64].contains(&bottom)).then_some((top, bottom))
}

/// A key's face: a chip, its root and "maj" or "min" small after it; with
/// none, the word alone (a dash on the chip read as a minus button).
pub fn key_face(name: &str) -> Element {
    if name.is_empty() {
        return rsx! { span { style: "font-size:12px; line-height:14px; font-weight:600; color:{DIM};", "Key" } };
    }
    let (root, quality) = match name.strip_suffix('m') {
        Some(root) if !root.is_empty() => (root, "min"),
        _ => (name, "maj"),
    };
    rsx! {
        div { style: "display:flex; align-items:baseline; gap:2px; padding:1px 7px; border-radius:6px; background:{RAISED};",
            span { style: "font-size:14px; line-height:18px; font-weight:600; color:{INK};", "{root}" }
            span { style: "font-size:9px; line-height:11px; font-weight:600; letter-spacing:0.04em; color:{DIM};", "{quality}" }
        }
    }
}

/// A number dragged up and down (Logic's): a press holds the pointer
/// (the window keeps sending it a press it prevented), and each `px` it
/// moves up is a step on, down a step back, counted from the press: told
/// `None` as it's pressed, then the steps each time they change. What a
/// drag or a double click with which keys held does at its `place` is the
/// value controls' mouse map's (`value_drag`): a plain drag adjusts, Shift
/// fine-adjusts ten times slower, a double click resets or types the value,
/// each rebindable with `key_bindings.bind_mouse`.
#[component]
pub fn DragNumber(
    mark: &'static str,
    place: value_drag::Place,
    px: f64,
    ondrag: EventHandler<Option<i32>>,
    #[props(default)] onreset: Option<EventHandler<()>>,
    #[props(default)] ontype: Option<EventHandler<()>>,
    /// Told when a drag begins (before its first `None`) and when it ends.
    #[props(default)]
    onheld: Option<EventHandler<bool>>,
    children: Element,
) -> Element {
    let values = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    let mut from = use_signal(|| None::<(f64, i32, value_drag::Does)>);
    let mut let_go = move || {
        let dragged = from.peek().is_some();
        from.set(None);
        if let Some(held) = onheld.filter(|_| dragged) {
            held.call(false);
        }
    };
    // The last press, to tell a double press: Blitz sends no `dblclick` for
    // a press it was told to prevent, and a browser's would come late.
    let mut last = use_signal(|| None::<Press>);
    let held = |modifiers: Modifiers| value_drag::Held {
        ctrl: modifiers.ctrl() || modifiers.meta(),
        shift: modifiers.shift(),
        alt: modifiers.alt(),
    };
    rsx! {
        div {
            "data-title-drag": "{mark}",
            "data-mouse-place": "{place.name()}",
            // Held and locked (Blitz's, as `requestPointerLock`): its moves
            // come wherever the pointer goes, the cursor hidden and kept
            // still, so a drag goes on past the window's and the screen's
            // edges (Logic's).
            "data-pointer-capture": "",
            "data-pointer-lock": "",
            style: "display:flex; align-items:center; cursor:ns-resize;",
            onpointerdown: move |event| {
                event.prevent_default();
                event.stop_propagation();
                let_go();
                let at = event.client_coordinates();
                let press = Press { at: (at.x, at.y), when: web_time::Instant::now(), dragged: false };
                let keys = held(event.modifiers());
                if double_press(*last.peek(), press) {
                    last.set(None);
                    let asked = match values.double_click(place, keys) {
                        Some(value_drag::Does::Reset) => onreset,
                        Some(value_drag::Does::TypeValue) => ontype,
                        Some(value_drag::Does::Adjust | value_drag::Does::AdjustFine | value_drag::Does::AdjustAlone) | None => None,
                    };
                    if let Some(asked) = asked {
                        asked.call(());
                        return;
                    }
                }
                last.set(Some(press));
                let Some(does) = values.drag(place, keys) else { return };
                from.set(Some((at.y, 0, does)));
                if let Some(held) = onheld {
                    held.call(true);
                }
                ondrag.call(None);
            },
            onpointermove: move |event| {
                let Some((y, steps_before, does)) = *from.peek() else { return };
                let steps = value_drag::steps(y - event.client_coordinates().y, px, does);
                if steps != steps_before {
                    from.set(Some((y, steps, does)));
                    if let Some(press) = last.write().as_mut() {
                        press.dragged = true;
                    }
                    ondrag.call(Some(steps));
                }
            },
            onpointerup: move |_| let_go(),
            onpointercancel: move |_| let_go(),
            onlostpointercapture: move |_| let_go(),
            onblur: move |_| let_go(),
            {children}
        }
    }
}

/// A press on a dragged number: where, when, and whether it went on to drag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub at: (f64, f64),
    pub when: web_time::Instant,
    pub dragged: bool,
}

/// How soon, and how near, a second press makes a double press.
const DOUBLE_PRESS: std::time::Duration = std::time::Duration::from_millis(400);
const DOUBLE_PRESS_PX: f64 = 4.0;

/// Whether `press` is the second of a double press after `last`: soon
/// enough, near enough, and the first press didn't drag the value.
pub fn double_press(last: Option<Press>, press: Press) -> bool {
    let Some(last) = last else { return false };
    let near = (press.at.0 - last.at.0).abs() <= DOUBLE_PRESS_PX && (press.at.1 - last.at.1).abs() <= DOUBLE_PRESS_PX;
    let soon = press.when.checked_duration_since(last.when).is_some_and(|gap| gap <= DOUBLE_PRESS);
    near && soon && !last.dragged
}

/// A cell of the display drawn its own way, typed in where it's pressed:
/// a field over the face takes the press (it has the focus at once), the
/// face hidden while typing. The field opens empty with the value as its
/// placeholder, so what's typed replaces it (Logic's); Enter or leaving it
/// takes what's typed, Escape leaves it as it was, and either lets go of the
/// keyboard. Nothing typed changes nothing.
#[component]
pub fn TypedFace(
    mark: &'static str,
    title: &'static str,
    shown: String,
    width: u32,
    ontake: EventHandler<String>,
    // Dragged (Logic's): a press holds the pointer, each `px` up a step on
    // (None as it's pressed); then a double press types it.
    #[props(default)] ondrag: Option<EventHandler<Option<i32>>>,
    /// Where it is in the value controls' mouse map, when it's dragged.
    #[props(default)]
    place: Option<value_drag::Place>,
    #[props(default = 3.0)] px: f64,
    /// What a double press asks when the mouse map says reset.
    #[props(default)]
    onreset: Option<EventHandler<()>>,
    /// Told when a drag begins and when it ends.
    #[props(default)]
    onheld: Option<EventHandler<bool>>,
    /// Told when Enter or Escape has let go of the keyboard.
    #[props(default)]
    onleft: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut take = move || {
        if let Some(text) = typed.peek().clone().filter(|text| !text.trim().is_empty()) {
            ontake.call(text);
        }
        typed.set(None);
    };
    let typing = typed().is_some();
    let value = typed().unwrap_or_else(|| shown.clone());
    let (face, ink) = if typing { ("hidden", INK) } else { ("visible", "transparent") };
    // Dragged, the field takes no press until a double press asks to type.
    let field_presses = if ondrag.is_some() && !typing { "none" } else { "auto" };
    let start_typing = {
        move || {
            typed.set(Some(String::new()));
            if let Some(field) = field.peek().clone() {
                spawn(async move {
                    let _ = field.set_focus(true).await;
                });
            }
        }
    };
    rsx! {
        div { "data-title-typed": "{mark}", title: "{title}", style: "position:relative; flex:none; width:{width}px; display:flex; align-items:center; justify-content:center; padding:0 8px;",
            onpointerdown: move |event| event.stop_propagation(),
            if let (Some(ondrag), Some(place)) = (ondrag, place) {
                DragNumber { mark, place, px, ondrag, onreset, onheld, ontype: EventHandler::new({
                    let mut start_typing = start_typing;
                    move |()| start_typing()
                }),
                    div { style: "visibility:{face}; display:flex; align-items:center; justify-content:center;", {children} }
                }
            } else {
                div { style: "visibility:{face}; display:flex; align-items:center; justify-content:center; pointer-events:none;", {children} }
            }
            input {
                onmounted: move |event| field.set(Some(event.data())),
                r#type: "text",
                value: "{value}",
                placeholder: if typing { "{shown}" } else { "" },
                style: "position:absolute; inset:0; width:100%; height:100%; padding:0; border:none; background:transparent; outline:none; color:{ink}; caret-color:{INK}; \
                        font-size:15px; font-weight:600; text-align:center; font-variant-numeric:tabular-nums; cursor:text; pointer-events:{field_presses};",
                onfocus: move |_| {
                    if typed.peek().is_none() {
                        typed.set(Some(String::new()));
                    }
                },
                oninput: move |event| typed.set(Some(event.value())),
                // A field's keys are its own: never the window's shortcuts
                // (a `6` typed is a six, not a half note).
                onkeydown: move |event| {
                    event.stop_propagation();
                    let key = event.key().to_string();
                    if key == "Escape" {
                        typed.set(None);
                    } else if key == "Enter" {
                        take();
                    } else {
                        return;
                    }
                    if let Some(field) = field.peek().clone() {
                        spawn(async move {
                            // Losing the focus only ends the typing, already ended.
                            let _ = field.set_focus(false).await;
                            if let Some(left) = onleft {
                                left.call(());
                            }
                        });
                    }
                },
                onblur: move |_| take(),
            }
        }
    }
}

/// What the display shows: the tempo in quarter notes a minute, the meter,
/// the key's name (`F#m`; empty: none) and the note the tempo is counted in.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub bpm: f64,
    /// The tempo a double click on it goes back to: the song's own.
    pub home_bpm: f64,
    pub numerator: u16,
    pub denominator: u16,
    pub key: String,
    pub note: NoteValue,
}

/// What the display asks for. `note`: the note pressed, at `x` across the
/// window (its menu's the app's); `tempo` in quarter notes a minute (a drag
/// asks at every step, between `held` told true and false: one change to
/// undo); `meter` and `key` as typed and read (`7/8`, `F#m`).
#[derive(Clone, Copy, PartialEq)]
pub struct Asks {
    pub note: Option<EventHandler<f64>>,
    pub tempo: EventHandler<f64>,
    pub held: Option<EventHandler<bool>>,
    pub meter: EventHandler<(u16, u16)>,
    pub key: EventHandler<String>,
    /// A cell's typing has ended by a key: the keyboard is free. None: it's
    /// left with nothing.
    pub typed: Option<EventHandler<()>>,
}

/// The tempo as its metronome mark, the meter stacked, the key in a chip:
/// one group of the control bar, dragged and typed in place.
#[component]
pub fn SongDisplay(song: Song, asks: Asks) -> Element {
    let Song {
        bpm,
        home_bpm,
        numerator,
        denominator,
        key,
        note,
    } = song;
    // The tempo a drag started from.
    let tempo_from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(120.0f64)));
    let tempo = value_drag::tempo_text(shown_bpm(bpm, note));
    // Six figures (127.25) are drawn smaller: the cell never changes its width.
    let tempo_size = if tempo.len() > 5 { 15 } else { 17 };
    rsx! {
        Group { mark: "song",
            div {
                "data-title-note": "{note.name()}",
                title: if asks.note.is_some() { "The note the tempo counts: press to change it" } else { "The note the tempo counts" },
                style: "display:flex; align-items:center; padding:0 3px 0 11px; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    if let Some(pressed) = asks.note {
                        pressed.call(event.client_coordinates().x);
                    }
                },
                {note.drawn(INK)}
            }
            span { style: "flex:none; align-self:center; font-size:13px; color:{FAINT}; padding:0 1px;", "=" }
            TypedFace {
                mark: "tempo",
                place: value_drag::Place::TitleTempo,
                title: "Drag to change tempo. Hold Shift for fine steps. Double-click to reset or Alt-double-click to type.",
                shown: tempo.clone(),
                width: 58,
                px: 3.0,
                ondrag: {
                    let from = tempo_from.clone();
                    move |steps: Option<i32>| match steps {
                        // Pressed: from the tempo as it is.
                        None => from.set(bpm),
                        Some(steps) => asks.tempo.call((from.get() + f64::from(steps) / note.per_quarter()).clamp(10.0, 999.0)),
                    }
                },
                ontake: move |text: String| {
                    if let Some(bpm) = typed_bpm(&text, note) {
                        asks.tempo.call(bpm);
                    }
                },
                onreset: EventHandler::new(move |()| asks.tempo.call(home_bpm)),
                onheld: asks.held,
                onleft: asks.typed,
                span { style: "font-size:{tempo_size}px; line-height:20px; font-weight:600; font-variant-numeric:tabular-nums; color:{INK};", "{tempo}" }
            }
            Divider {}
            TypedFace {
                mark: "meter",
                title: "Time signature: type it (7/8), Enter",
                shown: format!("{numerator}/{denominator}"),
                width: 26,
                onleft: asks.typed,
                ontake: move |text: String| {
                    if let Some(meter) = typed_meter(&text) {
                        asks.meter.call(meter);
                    }
                },
                div { style: "display:flex; flex-direction:column; align-items:center; font-size:12px; line-height:12px; font-weight:800; font-variant-numeric:tabular-nums; color:{INK};",
                    span { "{numerator}" }
                    span { "{denominator}" }
                }
            }
            TypedFace {
                mark: "key",
                title: "Key: type it (F#m), Enter",
                shown: key.clone(),
                width: 50,
                onleft: asks.typed,
                ontake: move |text: String| asks.key.call(text),
                {key_face(&key)}
            }
        }
    }
}
