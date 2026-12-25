//! The bar at the chart's foot while it's edited by finger: what a tap does
//! (Select, Notes, Chords), then that's keys, each a thumb's size and lit
//! when it's on. It takes its room from the chart, never lies over it.

use app_shell::ui::{Icon, IconView};
use chart::{Articulation, BarMark, ChartViewAction as V, Feel, NoteMark, Swell};
use dioxus::prelude::*;
use keyflow_lang::edit::Target;
use notation_view::gesture::in_words;

use crate::actions::{Action, Mark, NOTE_VALUES, SectionKind, value_name};
use crate::chord_pad::ChordPad;
use crate::degree_tints::{BREATH, PRESSED, Tint};
use crate::navigation;
use crate::parts::{ACCENT, ACCENT_TEXT, Glyph};
use crate::piano::Piano;
use crate::state::Keyflow;
use crate::supply::Saving;
use crate::touch_edit::{Choices, Pane};
use crate::turning::{TextLine, TurnSign, WayKey};

/// A key's height, and the least its width is on a phone's side: Apple's
/// touch target. All of it is the key: they stand edge to edge.
pub(crate) const SIDE: f64 = 44.0;
/// The degrees' own row: what is pressed most.
pub(crate) const DEGREE: f64 = 56.0;
/// What the keys stand on, and the line between two.
pub(crate) const GROUND: &str = "#1b1c20";
pub(crate) const HAIR: &str = "rgba(255,255,255,0.09)";
/// The bar's own height, held upright: its line, three rows of keys and the
/// modes, the same in every one of them.
pub(crate) const TALL: f64 = 5.0 * SIDE;

const COPY: Icon = Icon(&["M8 8h12v12H8z", "M16 8V4H4v12h4"]);
const CUT: Icon = Icon(&[
    "M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
    "M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
    "M20 4 8.1 15.9",
    "M14.5 14.5 20 20",
    "M8.1 8.1 12 12",
]);
const PASTE: Icon = Icon(&[
    "M9 3h6v4H9z",
    "M15 5h3a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h3",
    "M12 11v6",
    "M9 14l3 3 3-3",
]);
const ERASE: Icon = Icon(&["M20 5H9l-7 7 7 7h11a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1z", "m16 9-5 6", "m11 9 5 6"]);
pub(crate) const UP: Icon = Icon(&["m5 12 7-7 7 7", "M12 19V5"]);
pub(crate) const DOWN: Icon = Icon(&["m19 12-7 7-7-7", "M12 5v14"]);
pub(crate) const MORE: Icon = Icon(&[
    "M4 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
    "M11 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
    "M18 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
]);
pub(crate) const LEAVE: Icon = Icon(&["M18 6 6 18", "m6 6 12 12"]);
pub(crate) const WRITE: Icon = Icon(&["M20 6 9 17l-5-5"]);
pub(crate) const BACK: Icon = Icon(&["m15 18-6-6 6-6"]);
pub(crate) const ON: Icon = Icon(&["m9 18 6-6-6-6"]);
const FIND: Icon = Icon(&["M4 11a7 7 0 1 0 14 0a7 7 0 1 0-14 0", "m21 21-5-5"]);
const KEYS: Icon = Icon(&["M3 5h18v14H3z", "M9 5v9", "M15 5v9", "M9 14v5", "M15 14v5"]);
const EXTEND: Icon = Icon(&["M4 5v14", "M20 5v14", "M8 12h8", "m13 9 3 3-3 3", "m11 9-3 3 3 3"]);

/// How long a key that repeats is held before it does, and how often then,
/// milliseconds.
const HELD: u64 = 380;
const AGAIN: u64 = 110;
/// How far up or down a finger goes on a key for a flick, px.
const FLICK: f64 = 16.0;

/// Pressed, what's typed in keeps the keyboard. An app's window tells of a
/// finger down as `pointerdown` alone; in a browser it's `mousedown` that
/// moves the focus, and that isn't sent once this is refused.
pub(crate) fn keeps_keyboard(event: &Event<PointerData>) {
    if !cfg!(target_arch = "wasm32") {
        event.prevent_default();
    }
}

/// One key.
#[component]
pub(crate) fn Key(
    /// What scripts find it by.
    #[props(into)]
    mark: String,
    #[props(into)] says: String,
    lit: bool,
    onpress: EventHandler<()>,
    /// Smaller, under what it says.
    #[props(default, into)]
    under: String,
    /// A picture in place of the words, which then name it.
    #[props(default)]
    icon: Option<Icon>,
    #[props(default)] glyph: Option<Glyph>,
    /// Said large: a root.
    #[props(default)]
    strong: bool,
    /// Nothing here for it to do: said, and faint.
    #[props(default)]
    off: bool,
    /// Held, it goes on.
    #[props(default)]
    repeats: bool,
    /// On the bar itself, with no ground of its own.
    #[props(default)]
    plain: bool,
    #[props(default)] wide: f64,
    /// How high, where that isn't [`SIDE`].
    #[props(default)]
    high: f64,
    /// A degree's own colour.
    #[props(default)]
    tint: Option<Tint>,
    /// It turns: what the next press gives.
    #[props(default)]
    next: Option<&'static str>,
    /// Held: told where the key is and how high.
    #[props(default)]
    onhold: Option<EventHandler<((i32, i32), i32)>>,
    /// A flick on it up (1) or down (-1), in place of a press.
    #[props(default)]
    onflick: Option<EventHandler<i8>>,
) -> Element {
    let keyflow: Keyflow = use_context();
    let high = if high == 0.0 { SIDE } else { high };
    let holds = if onflick.is_some() { "none" } else { "manipulation" };
    // Only a length or a mark that is on is filled; a mode is underlined,
    // a degree keeps its own colour.
    let (ground, ink) = match (tint, lit, off) {
        (_, _, true) => ("transparent".to_owned(), "rgba(237,237,239,0.34)"),
        (Some(tint), ..) => (tint.ground(if lit { PRESSED } else { BREATH }), tint.ink),
        (_, true, _) if plain => ("transparent".to_owned(), "#ffffff"),
        (_, true, _) => (ACCENT.to_owned(), "#ffffff"),
        _ if plain && icon.is_none() => ("transparent".to_owned(), "rgba(237,237,239,0.72)"),
        _ => ("transparent".to_owned(), "#EDEDEF"),
    };
    let press = match tint {
        Some(tint) => tint.ground(PRESSED),
        None if lit && !plain => "#7f43e0".to_owned(),
        None => "rgba(255,255,255,0.16)".to_owned(),
    };
    let side = if plain { "transparent" } else { HAIR };
    let called = next.map_or_else(|| says.clone(), |next| format!("{says}. Next: {next}"));
    // A long word is smaller, to stay in its key.
    let sideways = keyflow.sideways();
    let font = match says.chars().count() {
        _ if next.is_some() => {
            if sideways {
                12
            } else {
                14
            }
        }
        // The modes on a phone's side.
        _ if wide > 1.0 && wide < 1.1 => 12,
        8 if wide > 1.0 => 12,
        _ if wide > 1.0 => 14,
        // The degrees, one size however they're called.
        0..=4 if strong => 21,
        _ if matches!(says.as_str(), "\u{266f}" | "\u{266d}" | "\u{266e}") => 21,
        0..=4 => 15,
        5 => 13,
        _ => 11,
    };
    let grows = if wide == 0.0 { 1.0 } else { wide };
    let least = if sideways { SIDE * grows } else { 0.0 };
    // Held: which press it is, and whether that one has gone on by itself
    // (its click is then not one more).
    let mut turn = use_signal(|| 0_u32);
    let mut went_on = use_signal(|| false);
    // Where a finger came down on it.
    let mut flick = use_signal(|| None::<f64>);
    let mut let_go = move || {
        let next = turn.peek().wrapping_add(1);
        turn.set(next);
    };
    rsx! {
        div {
            "data-touch-key": "{mark}",
            "data-lit": "{lit}",
            class: "kf-touch",
            role: "button",
            "data-now": next.is_some().then(|| says.clone()),
            "aria-label": "{called}",
            "aria-pressed": "{lit}",
            "aria-disabled": "{off}",
            // In the app: a finger that comes up over another key was this one's.
            "data-pointer-capture": onflick.is_some().then_some(""),
            style: "flex:{grows} 1 {least}px; min-width:0; height:{high}px; display:flex; align-items:center; justify-content:center; cursor:pointer; touch-action:{holds}; -webkit-touch-callout:none; -webkit-user-select:none; user-select:none;",
            onpointerdown: move |event| {
                flick.set(Some(event.client_coordinates().y));
                // A flick has no click after it in a browser: this press is another.
                went_on.set(false);
                if !repeats && onhold.is_none() {
                    return;
                }
                let_go();
                let mine = *turn.peek();
                if let Some(onhold) = onhold {
                    let (at, on) = (event.client_coordinates(), event.element_coordinates());
                    let corner = ((at.x - on.x) as i32, (at.y - on.y) as i32);
                    spawn(async move {
                        futures_timer::Delay::new(std::time::Duration::from_millis(HELD)).await;
                        if *turn.peek() == mine {
                            went_on.set(true);
                            onhold.call((corner, high as i32));
                        }
                    });
                    return;
                }
                spawn(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(HELD)).await;
                    while *turn.peek() == mine {
                        went_on.set(true);
                        onpress.call(());
                        futures_timer::Delay::new(std::time::Duration::from_millis(AGAIN)).await;
                    }
                });
            },
            onpointerup: move |event| {
                let_go();
                let from = flick.write().take();
                let up = from.map_or(0.0, |from| from - event.client_coordinates().y);
                if let Some(onflick) = onflick.filter(|_| up.abs() >= FLICK && !off) {
                    went_on.set(true);
                    onflick.call(if up > 0.0 { 1 } else { -1 });
                }
            },
            onpointercancel: move |_| let_go(),
            onpointerleave: move |_| let_go(),
            onclick: move |_| {
                if !std::mem::take(&mut *went_on.write()) && !off {
                    onpress.call(());
                }
            },
            // The face is the whole key: edge to edge, a hairline between two.
            div { style: "--press:{press}; position:relative; box-sizing:border-box; width:100%; height:100%; border-top:1px solid {HAIR}; border-right:1px solid {side}; display:flex; flex-direction:column; align-items:center; justify-content:center; background:{ground}; color:{ink}; font-size:{font}px; line-height:1.1; font-weight:600; white-space:nowrap;",
                if let Some(icon) = icon {
                    IconView { icon, size: 20.0 }
                } else if let Some(glyph) = glyph {
                    div { style: "transform:scale(1.3); pointer-events:none;", {glyph.drawn(ink)} }
                } else if next.is_some() {
                    div { style: "display:flex; align-items:center; gap:5px; pointer-events:none;", "{says}" TurnSign {} }
                } else {
                    "{says}"
                }
                if plain && lit && icon.is_none() {
                    div { style: "position:absolute; left:25%; right:25%; bottom:0; height:2px; background:{ACCENT_TEXT}; pointer-events:none;" }
                }

                if !under.is_empty() {
                    div { style: "margin-top:2px; font-size:11px; font-weight:500; opacity:0.72;", "{under}" }
                }
            }
        }
    }
}

/// A row of keys.
#[component]
pub(crate) fn Line(children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    // On its side a phone has the width: the keys follow on, as many a row as fit.
    if keyflow.sideways() {
        return rsx! { {children} };
    }
    rsx! {
        div { style: "display:flex; width:100%; height:{SIDE}px;", {children} }
    }
}

/// On a phone's side, the keys after it go on a row of their own.
#[component]
pub(crate) fn NextRow() -> Element {
    let keyflow: Keyflow = use_context();
    rsx! {
        if keyflow.sideways() {
            div { style: "flex:0 0 100%; height:0;" }
        }
    }
}

/// The chart over the bar. `room`: how high the keys may stand while words
/// are typed over a phone's keyboard, without the safe area; none is as high
/// as they are.
#[component]
pub fn OverBar(#[props(default)] room: Option<f64>, children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    let pane = use_memo(move || keyflow.touch_pane());
    let typing = use_memo(move || {
        let page = keyflow.page.read();
        page.typing.clone().filter(|_| keyflow.phone() || page.touched)
    });
    let refused = use_memo(move || keyflow.page.read().said.clone().filter(|_| keyflow.phone()));
    // A phone edited on its side has no bar at its top: the chart goes up to
    // the screen's own edge, clear of a notch.
    let top = if keyflow.sideways() && pane().is_some() {
        "padding-top:env(safe-area-inset-top, 0px);"
    } else {
        ""
    };
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column; min-height:0; box-sizing:border-box; {top}",
            div { style: "position:relative; flex:1 1 0; min-height:0;", {children} }
            // A phone's keyboard takes half the window: the keys give way to it.
            if let Some(typing) = typing() {
                // Why what was typed isn't taken: a phone's page has no line of its own for it.
                if let Some(why) = refused() {
                    div { "data-phone-said": "", role: "status", style: "flex:none; padding:8px 16px; background:#1b1c20; border-top:1px solid rgba(255,255,255,0.12); color:#FD7273; font-size:13px; line-height:1.3;", "{why}" }
                }
                crate::typing_line::TypingLine { typing, room }
            } else if keyflow.text_entry() {
                crate::text_mode::TextEntry {}
            } else if let Some(pane) = pane() {
                TouchBar { pane }
            }
        }
    }
}

/// What the line over the keys says: where the editing is and what's there,
/// then what goes with it; and whether it is why something wasn't done.
fn told(keyflow: Keyflow, pane: Pane) -> (String, String, bool) {
    if let Some(why) = keyflow.said.read().clone() {
        return (why, String::new(), true);
    }
    if pane == Pane::Duration {
        let page = keyflow.page.read();
        let (main, sub) = placed(&notation_view::touch::without_keys(&page.status));
        let hand = page.hand.as_deref().map(crate::theory::shown);
        return (main, hand.unwrap_or(sub), false);
    }
    if pane == Pane::Chords {
        let (main, sub) = crate::chord_pad::told(
            &keyflow.last_page.read(),
            keyflow.chord_at(),
            keyflow.wrote(),
            (keyflow.touch)().bass,
        );
        return (main, sub, false);
    }
    let status = keyflow.page.read().status.clone();
    let (main, sub) = placed(&notation_view::touch::without_keys(&status));
    // The note just put in, by its name: its length is the key that's lit.
    let input = &keyflow.page.read().input;
    let put = input.mode.is_input() && input.selected.is_some_and(|at| at != input.cursor);
    if pane == Pane::Notes && put && !input.rest {
        return (main, format!("{} put", input.pitch.name()), false);
    }
    (main, sub, false)
}

/// The page's own word (`Notes · Quarter note · 1.2.00`) with its
/// place first and the rest under it.
fn placed(status: &str) -> (String, String) {
    let mut words: Vec<&str> = status
        .split(" \u{b7} ")
        .filter(|word| !["Notes", "Chords", "Rhythms", "voice 1"].contains(word))
        .collect();
    let Some(at) = words
        .iter()
        .position(|word| notation_view::gesture::is_position(word) || word.to_lowercase().starts_with("bar"))
    else {
        return (words.join(", "), String::new());
    };
    let place = words.remove(at);
    let mut letters = place.chars();
    let main = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    (main, words.join(", "))
}

/// How wide what's told is on a phone's side, in keys: with it the chords'
/// keys and the modes are two rows on the narrowest phone made now.
pub(crate) const TOLD_SIDEWAYS: f64 = 2.4;

/// Where the editing is, between the keys that move it.
#[component]
fn Told(pane: Pane) -> Element {
    let keyflow: Keyflow = use_context();
    let (main, sub, wrong) = told(keyflow, pane);
    let kept = use_hook(|| std::rc::Rc::new(std::cell::Cell::new("")));
    let lost = {
        let saving = keyflow.saving.read();
        // While the next change is being kept, what was said of the last one stands: no flicker at each press.
        match &*saving {
            Saving::Saving => {}
            Saving::Here | Saving::HereForNow | Saving::Waiting(_) => kept.set(crate::notes::phone_line(&saving)),
            _ => kept.set(""),
        }
        matches!(*saving, Saving::Failed(_))
    };
    let kept = if wrong { "" } else { kept.get() };
    let ink = if wrong { "#FD7273" } else { "#EDEDEF" };
    let size = if wrong { 13 } else { 15 };
    // Why it wasn't done has both lines.
    let wraps = if wrong { "normal" } else { "nowrap" };
    let least = if keyflow.sideways() { SIDE * TOLD_SIDEWAYS } else { 0.0 };
    rsx! {
        div {
            "data-touch-told": if wrong { "wrong" } else { "here" },
            role: "status",
            style: "flex:3.4 1 {least}px; min-width:0; height:{SIDE}px; box-sizing:border-box; border-top:1px solid {HAIR}; display:flex; flex-direction:column; align-items:center; justify-content:center; overflow:hidden; line-height:1.2; text-align:center;",
            div { style: "max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:{wraps}; color:{ink}; font-size:{size}px; font-weight:650; font-variant-numeric:tabular-nums;", role: "img", aria_label: in_words(&main), "{main}" }
            if !sub.is_empty() || lost || !kept.is_empty() {
                div { style: "max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; font-variant-numeric:tabular-nums; color:rgba(237,237,239,0.66);",
                    span { role: "img", aria_label: in_words(&sub), "{sub}" }
                    if lost {
                        span { style: "color:#FD7273;", if sub.is_empty() { "Not saved" } else { " \u{b7} Not saved" } }
                    } else if !kept.is_empty() {
                        if !sub.is_empty() { " \u{b7} " }
                        "{kept}"
                    }
                }
            }
        }
    }
}

#[component]
fn TouchBar(pane: Pane) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let phone = keyflow.phone();
    // Into notes: the letters and rests are the staff's, not the symbols'.
    let mut staff = use_signal(|| false);
    use_effect(use_reactive!(|pane| staff.set(pane == Pane::Notes)));
    use_effect(move || {
        let page = keyflow.page.read();
        if staff() && page.input.mode.is_input() {
            staff.set(false);
            if page.input.target == Target::Chords {
                drop(page);
                keyflow.touch_does(V::SwitchNoteTarget);
            }
        }
    });
    let sideways = keyflow.sideways();
    let by_hand = phone || keyflow.page.read().touched;
    let now = touch();
    // An upright phone's piano stands in the keys' own place.
    let in_frame = phone && !sideways;
    let step = move |by: i32| {
        move |()| {
            // By how far the next chord goes, stopping on one off that.
            if pane == Pane::Chords {
                keyflow.step_chord(by);
                return;
            }
            touch.write().bass = false;
            keyflow.touch_does(V::StepChart { by });
        }
    };
    // On its side the modes end the second row, never start a third.
    let mode = if sideways { 1.05 } else { 1.15 };
    let panes = rsx! {
        for each in [Pane::Select, Pane::Chords, Pane::Marks] {
            Key { key: "{each.name()}", mark: "pane-{each.name()}", says: each.name(), lit: each == pane, plain: true, wide: mode, onpress: move |()| keyflow.choose_pane(each) }
            // How music is written, one key for its three ways, always in the
            // same place. Words are typed on the phone's own keyboard.
            if each == Pane::Chords {
                WayKey { wide: mode + 0.45 }
                Key { mark: "pane-Words", says: "Words", lit: false, plain: true, wide: mode, onpress: move |()| keyflow.touch_words() }
            }
        }
        match pane {
            Pane::Chords => rsx! {
                Key { mark: "rest", says: "More keys", lit: now.rest, plain: true, icon: MORE, onpress: move |()| touch.with_mut(|touch| touch.rest = !touch.rest) }
            },
            Pane::Notes => rsx! {
                if now.piano && in_frame {
                    Key { mark: "joins", says: "Add", lit: now.joins, plain: true, onpress: move |()| touch.with_mut(|touch| touch.joins = !touch.joins) }
                }
                Key { mark: "piano", says: "Piano", lit: now.piano, plain: true, icon: KEYS, onpress: move |()| touch.with_mut(|touch| touch.piano = !touch.piano) }
            },
            Pane::Marks => rsx! {
                Key { mark: "find", says: "Find a mark", lit: false, plain: true, icon: FIND, onpress: move |()| keyflow.run(Action::Palette) }
            },
            Pane::Duration | Pane::Text => rsx! {},
            Pane::Select => rsx! {
                Key { mark: "more", says: "More", lit: (keyflow.menu)().is_some(), plain: true, icon: MORE, onpress: move |()| crate::menu::open(keyflow, (0.0, 0.0)) }
            },
        }
    };
    rsx! {
        style { ".kf-touch > div {{ transition:background-color 120ms ease-out; }} .kf-touch:active > div {{ transition:none; background:var(--press) !important; }} .kf-touch[data-key]:active {{ filter:brightness(0.8); }}" }
        div {
            "data-touch-bar": "{pane.name()}",
            // A touch heard here has the keys' pressed look drawn at once.
            ontouchstart: move |_| {},
            style: "position:relative; flex:none; z-index:3; background:{GROUND}; color:#EDEDEF; padding-bottom:env(safe-area-inset-bottom, 0px);",
            div { style: if sideways { "display:flex; flex-wrap:wrap;" } else { "width:100%;" },
                if pane == Pane::Text {
                    TextLine {}
                } else {
                Line {
                    Key { mark: "back", says: "Back", lit: false, plain: true, repeats: true, icon: BACK, onpress: step(-1) }
                    Told { pane }
                    Key { mark: "on", says: "On", lit: false, plain: true, repeats: true, icon: ON, onpress: step(1) }
                    Key { mark: "erase", says: "Delete", lit: false, plain: true, repeats: pane == Pane::Notes, icon: ERASE, onpress: move |()| {
                        match pane {
                            Pane::Chords => keyflow.take_chord(),
                            Pane::Marks => keyflow.take_mark(),
                            Pane::Select | Pane::Notes | Pane::Duration | Pane::Text => keyflow.touch_does(V::ChartDelete),
                        }
                    } }
                    Key { mark: "undo", says: "Undo", lit: false, plain: true, icon: navigation::UNDO, onpress: move |()| keyflow.run(Action::Undo) }
                    // On a phone three fingers do.
                    if !phone {
                        Key { mark: "redo", says: "Redo", lit: false, plain: true, icon: navigation::REDO, onpress: move |()| keyflow.run(Action::Redo) }
                    }
                    Key { mark: "done", says: "Done", lit: false, plain: true, icon: WRITE, onpress: move |()| keyflow.touch_done() }
                }
                }
                match pane {
                    Pane::Text => rsx! {},
                    Pane::Notes => rsx! { NoteKeys {} },
                    Pane::Duration => rsx! { crate::length_pad::LengthPad {} },
                    Pane::Select => rsx! { SelectionKeys {} },
                    Pane::Chords => rsx! { ChordPad {} },
                    Pane::Marks => rsx! { crate::mark_pad::MarkPad {} },
                }
                // With a mouse the other ways are the toolbar's.
                if by_hand {
                    Line { {panes} }
                }
            }
            if pane == Pane::Notes && now.piano && !in_frame {
                Piano {}
            }
        }
    }
}

/// A key that runs an action, lit as the palette's cell for it is.
#[component]
pub(crate) fn Does(
    action: Action,
    #[props(into)] says: String,
    #[props(default)] glyph: Option<Glyph>,
    #[props(default)] icon: Option<Icon>,
    /// The marks of what's selected, for a key that puts one.
    #[props(default)]
    marks: Vec<BarMark>,
    #[props(default)] wide: f64,
    #[props(default)] high: f64,
) -> Element {
    let keyflow: Keyflow = use_context();
    let lit = crate::palette::lit(action, &keyflow.page.read(), &marks);
    rsx! {
        Key { mark: action.id(), says, lit, glyph, icon, wide, high, onpress: move |()| keyflow.run(action) }
    }
}

/// A key that opens its choices in the row's place.
#[component]
fn Opens(choices: Choices, #[props(into)] says: String, lit: bool, #[props(default)] wide: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    rsx! {
        Key { mark: "open-{says}", says, lit, wide, onpress: move |()| touch.write().choices = Some(choices) }
    }
}

/// What a bar is marked with by finger, what each key says, and its width.
const BAR_MARKS: [(Mark, &str, f64); 7] = [
    (Mark::Feel(Feel::Swing), "Swing", 1.3),
    (Mark::Feel(Feel::Straight), "Straight", 1.6),
    (Mark::RepeatStart, "|:", 1.0),
    (Mark::RepeatEnd(2), ":|", 1.0),
    (Mark::Ending(1), "1.", 1.0),
    (Mark::Ending(2), "2.", 1.0),
    (Mark::RepeatBar, "%", 1.0),
];

/// The sections put in after the one the editing is in.
const SECTIONS: [(SectionKind, &str); 7] = [
    (SectionKind::Intro, "In"),
    (SectionKind::Verse, "Vs"),
    (SectionKind::PreChorus, "Pre"),
    (SectionKind::Chorus, "Ch"),
    (SectionKind::Bridge, "Br"),
    (SectionKind::Solo, "Solo"),
    (SectionKind::Outro, "Out"),
];

/// The choices opened, and the way back.
#[component]
pub(crate) fn ChoiceRow(choices: Choices) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let marks = match choices {
        Choices::Dynamics | Choices::Bar => crate::palette::marks_selected(&keyflow.chart.read().text, &keyflow.page.read()),
        Choices::Tuplets | Choices::Articulations | Choices::Ornaments | Choices::Section => Vec::new(),
    };
    let dynamics = ["pp", "p", "mp", "mf", "f", "ff"].into_iter().filter_map(|level| {
        chart::DYNAMICS
            .iter()
            .position(|had| *had == level)
            .map(|n| (level, Mark::Dynamic(n as u8)))
    });
    rsx! {
        Line {
            Key { mark: "choices-back", says: "Back", lit: false, icon: BACK, onpress: move |()| touch.write().choices = None }
            match choices {
                Choices::Tuplets => rsx! {
                    for notes in [2_u8, 3, 4, 5, 6, 7, 9] {
                        Does { key: "{notes}", action: Action::Tuplet(notes), says: "{notes}" }
                    }
                },
                Choices::Articulations => rsx! {
                    Does { action: Action::Articulate(Articulation::Accent), says: ">" }
                    Does { action: Action::Articulate(Articulation::Staccato), says: "•" }
                    Does { action: Action::Tenuto, says: "–" }
                    Does { action: Action::Articulate(Articulation::Marcato), says: "^" }
                    Does { action: Action::Articulate(Articulation::Fermata), says: "Fermata", glyph: Glyph::Fermata }
                    Does { action: Action::Articulate(Articulation::Stop), says: "Stop" }
                    Does { action: Action::NoteMark(NoteMark::Staccatissimo), says: "▾" }
                },
                Choices::Ornaments => rsx! {
                    Does { action: Action::GraceNote, says: "Grace" }
                    Does { action: Action::NoteMark(NoteMark::Flam), says: "Flam" }
                    Does { action: Action::NoteMark(NoteMark::Drag), says: "Drag" }
                    Does { action: Action::NoteMark(NoteMark::Cross), says: "×" }
                    Does { action: Action::NoteMark(NoteMark::Ghost), says: "( )" }
                    Does { action: Action::NoteMark(NoteMark::Tremolo), says: "///" }
                    Does { action: Action::NoteMark(NoteMark::Fall), says: "Fall" }
                },
                Choices::Dynamics => rsx! {
                    for (level, mark) in dynamics {
                        Does { key: "{level}", action: Action::Mark(mark), says: level, marks: marks.clone() }
                    }
                    Does { action: Action::Mark(Mark::Hairpin(Swell::Crescendo)), says: "Crescendo", glyph: Glyph::Hairpin(Swell::Crescendo), marks: marks.clone() }
                    Does { action: Action::Mark(Mark::Hairpin(Swell::Diminuendo)), says: "Diminuendo", glyph: Glyph::Hairpin(Swell::Diminuendo), marks: marks.clone() }
                },
                Choices::Section => rsx! {
                    for (kind, says) in SECTIONS {
                        Key { key: "{says}", mark: "section-{says}", says, lit: false, onpress: move |()| keyflow.put_section(kind) }
                    }
                },
                Choices::Bar => rsx! {
                    for (mark, says, wide) in BAR_MARKS {
                        Does { key: "{says}", action: Action::Mark(mark), says, wide, marks: marks.clone() }
                    }
                },
            }
        }
    }
}

/// The note input's: the next note's length and what goes with it.
#[component]
fn NoteKeys() -> Element {
    let keyflow: Keyflow = use_context();
    let now = (keyflow.touch)();
    let long = NOTE_VALUES.split_at(5).0;
    rsx! {
        Line {
            for each in long.iter().copied() {
                Does { key: "{value_name(each).0}", action: Action::Note(each), says: value_name(each).0, glyph: Glyph::Note(each) }
            }
            Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot }
            Does { action: Action::Rest, says: "Rest", glyph: Glyph::Rest }
        }
        if now.piano && keyflow.phone() && !keyflow.sideways() {
            Piano { rows: 2.0 }
        } else {
            MoreNoteKeys {}
        }
    }
}

/// The note input's other two rows.
#[component]
fn MoreNoteKeys() -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let voice = keyflow.page.read().input.voice;
    let tuplet = keyflow.page.read().input.duration.tuplet.map(|ratio| ratio.numerator);
    let now = touch();
    let short = NOTE_VALUES.split_at(5).1;
    rsx! {
        Line {
            Does { action: Action::Accidental(-1), says: "♭" }
            Does { action: Action::Accidental(0), says: "♮" }
            Does { action: Action::Accidental(1), says: "♯" }
            Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie }
            Opens { choices: Choices::Tuplets, says: tuplet.map_or_else(|| "3:2".to_owned(), |notes| format!("{notes}:")), lit: tuplet.is_some() }
            Key { mark: "up", says: "Up", lit: false, repeats: true, icon: UP, onpress: move |()| keyflow.touch_does(V::StepPitch { up: true }) }
            Key { mark: "down", says: "Down", lit: false, repeats: true, icon: DOWN, onpress: move |()| keyflow.touch_does(V::StepPitch { up: false }) }
        }
        if let Some(choices) = now.choices {
            ChoiceRow { choices }
        } else {
            Line {
                for each in short.iter().copied() {
                    Does { key: "{value_name(each).0}", action: Action::Note(each), says: value_name(each).0, glyph: Glyph::Note(each) }
                }
                Does { action: Action::Slur, says: "Slur", glyph: Glyph::Slur }
                Opens { choices: Choices::Articulations, says: "> •", lit: false }
                Key { mark: "voice", says: "V{voice + 1}", lit: voice > 0, onpress: move |()| keyflow.touch_does(V::SetVoice { voice: (voice + 1) % 4 + 1 }) }
                Key { mark: "octave", says: "8va", lit: false, onpress: move |()| keyflow.touch_does(V::StepOctave { up: true }) }
                Key { mark: "octave-down", says: "8vb", lit: false, onpress: move |()| keyflow.touch_does(V::StepOctave { up: false }) }
                // An upright phone's piano has it beside itself.
                if keyflow.phone() && !keyflow.sideways() {
                    Opens { choices: Choices::Ornaments, says: "(×)", lit: false }
                } else {
                    Key { mark: "joins", says: "Add", lit: now.joins, off: !now.piano, onpress: move |()| touch.with_mut(|touch| touch.joins = !touch.joins) }
                }
            }
        }
    }
}

/// What's done to what's selected.
#[component]
fn SelectionKeys() -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let now = touch();
    let marks = keyflow.page.read().notes.is_some_and(|notes| notes.marks != 0);
    let marked = keyflow
        .page
        .read()
        .marked
        .clone()
        .filter(|marked| marked.retypes() || marked.stretches());
    rsx! {
        Line {
            Does { action: Action::CopyBars, says: "Copy", icon: COPY }
            Does { action: Action::CutNotes, says: "Cut", icon: CUT }
            Does { action: Action::PasteBars, says: "Paste", icon: PASTE }
            Does { action: Action::Repeat, says: "Repeat", icon: navigation::ROUND }
            Key { mark: "extend", says: "Select to a tap", lit: now.extends, icon: EXTEND, onpress: move |()| touch.with_mut(|touch| touch.extends = !touch.extends) }
            Does { action: Action::Transpose(1), says: "Up", icon: UP }
            Does { action: Action::Transpose(-1), says: "Down", icon: DOWN }
        }
        Line {
            Does { action: Action::RemoveBar, says: "\u{2212} Bar", wide: 1.1 }
            Opens { choices: Choices::Section, says: "Section", lit: false, wide: 1.4 }
            Does { action: Action::AddBar, says: "+ Bar", wide: 1.1 }
            Opens { choices: Choices::Bar, says: "Bar", lit: false }
            Opens { choices: Choices::Dynamics, says: "mf", lit: false }
            Opens { choices: Choices::Articulations, says: "> •", lit: marks }
            Opens { choices: Choices::Ornaments, says: "(×)", lit: false }
        }
        if let Some(choices) = now.choices {
            ChoiceRow { choices }
        } else if let Some(marked) = marked {
            Line {
                if marked.retypes() {
                    Key { mark: "mark-change", says: "Change", lit: false, onpress: move |()| keyflow.touch_does(V::RenameSection) }
                }
                if marked.stretches() {
                    Key { mark: "mark-shorter", says: "Shorter", lit: false, repeats: true, onpress: move |()| keyflow.touch_does(V::ExtendChartSelection { by: -1 }) }
                    Key { mark: "mark-longer", says: "Longer", lit: false, repeats: true, onpress: move |()| keyflow.touch_does(V::ExtendChartSelection { by: 1 }) }
                }
            }
        } else {
            Line {
                Does { action: Action::Slur, says: "Slur", glyph: Glyph::Slur }
                Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie }
                Does { action: Action::Accidental(-1), says: "♭" }
                Does { action: Action::Accidental(0), says: "♮" }
                Does { action: Action::Accidental(1), says: "♯" }
                Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot }
                Does { action: Action::Articulate(Articulation::Fermata), says: "Fermata", glyph: Glyph::Fermata }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::placed;

    #[test]
    fn the_line_over_the_keys_has_the_place_first() {
        let say = |main: &str, sub: &str| (main.to_owned(), sub.to_owned());
        assert_eq!(placed("Notes · Quarter note · 1.2.00"), say("1.2.00", "Quarter note"));
        assert_eq!(
            placed("Note C4 · quarter · voice 1 · 3.2.00"),
            say("3.2.00", "Note C4, quarter"),
            "the only voice there is, mostly"
        );
        assert_eq!(placed("Bars 3 to 4"), say("Bars 3 to 4", ""));
        assert_eq!(placed("Rehearsal mark"), say("Rehearsal mark", ""));
        assert_eq!(placed(""), say("", ""));
    }
}
