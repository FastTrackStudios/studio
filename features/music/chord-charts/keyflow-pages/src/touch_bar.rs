//! The bar at the chart's foot while it's edited by finger: what a tap does
//! (Select, Notes, Chords), then that's keys, each a thumb's size and lit
//! when it's on. It takes its room from the chart, never lies over it.

use app_shell::ui::{Icon, IconView};
use chart::{Articulation, BarMark, ChartViewAction as V, Feel, NoteMark, Swell};
use dioxus::prelude::*;
use keyflow_lang::edit::Target;

use crate::actions::{Action, Mark, NOTE_VALUES, value_name};
use crate::chord_pad::ChordPad;
use crate::navigation;
use crate::parts::{ACCENT, Glyph};
use crate::piano::Piano;
use crate::state::Keyflow;
use crate::touch_edit::{Choices, Pane};

/// A key's height, and the least its width is: Apple's touch target.
const SIDE: f64 = 44.0;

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
const MORE: Icon = Icon(&[
    "M4 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
    "M11 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
    "M18 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
]);
pub(crate) const LEAVE: Icon = Icon(&["M18 6 6 18", "m6 6 12 12"]);
pub(crate) const WRITE: Icon = Icon(&["M20 6 9 17l-5-5"]);
pub(crate) const BACK: Icon = Icon(&["m15 18-6-6 6-6"]);
pub(crate) const ON: Icon = Icon(&["m9 18 6-6-6-6"]);
const KEYS: Icon = Icon(&["M3 5h18v14H3z", "M9 5v9", "M15 5v9", "M9 14v5", "M15 14v5"]);
const EXTEND: Icon = Icon(&["M4 5v14", "M20 5v14", "M8 12h8", "m13 9 3 3-3 3", "m11 9-3 3 3 3"]);
pub(crate) const EDIT: Icon = Icon(&[
    "M12.4 17.5a3.4 2.6 0 1 1-6.8 0 3.4 2.6 0 0 1 6.8 0z",
    "M12.4 17.5V4",
    "M16 8h6",
    "M19 5v6",
]);

/// One key.
#[component]
pub(crate) fn Key(
    mark: String,
    #[props(into)] says: String,
    lit: bool,
    onpress: EventHandler<()>,
    /// A picture in place of the words, which then name it.
    #[props(default)]
    icon: Option<Icon>,
    #[props(default)] glyph: Option<Glyph>,
    /// Said large: a root.
    #[props(default)]
    strong: bool,
    #[props(default)] wide: f64,
) -> Element {
    let (ground, ink) = if lit {
        (ACCENT, "#ffffff")
    } else {
        ("rgba(255,255,255,0.07)", "#EDEDEF")
    };
    let font = if strong { 18 } else { 15 };
    let grows = if wide == 0.0 { 1.0 } else { wide };
    let keyflow: Keyflow = use_context();
    let least = if keyflow.sideways() { SIDE * grows } else { 0.0 };
    rsx! {
        div {
            "data-touch-key": "{mark}",
            "data-lit": "{lit}",
            class: "kf-touch",
            role: "button",
            "aria-label": "{says}",
            "aria-pressed": "{lit}",
            style: "flex:{grows} 1 {least}px; min-width:0; height:{SIDE}px; display:flex; align-items:center; justify-content:center; cursor:pointer; touch-action:manipulation; -webkit-user-select:none; user-select:none;",
            onclick: move |_| onpress.call(()),
            // The target is the whole cell; the face leaves a gap.
            div { style: "width:calc(100% - 4px); height:{SIDE - 4.0}px; display:flex; align-items:center; justify-content:center; border-radius:9px; background:{ground}; color:{ink}; font-size:{font}px; font-weight:600; white-space:nowrap;",
                if let Some(icon) = icon {
                    IconView { icon, size: 20.0 }
                } else if let Some(glyph) = glyph {
                    div { style: "transform:scale(1.3);", {glyph.drawn(ink)} }
                } else {
                    "{says}"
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

/// The chart over the bar.
#[component]
pub fn OverBar(children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    let pane = use_memo(move || keyflow.touch_pane());
    let typing = use_memo(move || {
        let page = keyflow.page.read();
        page.typing.clone().filter(|_| keyflow.phone() || page.touched)
    });
    rsx! {
        div { style: "position:absolute; inset:0; display:flex; flex-direction:column; min-height:0;",
            div { style: "position:relative; flex:1 1 0; min-height:0;", {children} }
            // A phone's keyboard takes half the window: the keys give way to it.
            if let Some(typing) = typing() {
                crate::typing_line::TypingLine { typing }
            } else if let Some(pane) = pane() {
                TouchBar { pane }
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
    let panes = if sideways { 4.1 * SIDE } else { 0.0 };
    let now = touch();
    let step = move |by: i32| {
        move |()| {
            touch.write().bass = false;
            keyflow.touch_does(V::StepChart { by });
        }
    };
    rsx! {
        style { ".kf-touch:active {{ filter:brightness(1.5); }} .kf-touch[data-key]:active {{ filter:brightness(0.8); }}" }
        div {
            "data-touch-bar": "{pane.name()}",
            style: "position:relative; flex:none; z-index:3; background:#1b1c20; border-top:1px solid rgba(255,255,255,0.12); color:#EDEDEF; padding-bottom:env(safe-area-inset-bottom, 0px);",
            if phone {
                crate::phone::Said {}
            }
            div { style: if sideways { "display:flex; flex-wrap:wrap; padding:4px 0; box-sizing:border-box;" } else { "width:100%; max-width:760px; margin:0 auto; padding:4px 0; box-sizing:border-box;" },
                Line {
                    div { style: "flex:4.1 1 {panes}px; display:flex; height:{SIDE}px;",
                        for each in Pane::ALL {
                            Key { key: "{each.name()}", mark: "pane-{each.name()}", says: each.name(), lit: each == pane, onpress: move |()| keyflow.choose_pane(each) }
                        }
                    }
                    // On a phone Redo is at the top, and three fingers.
                    Key { mark: "undo", says: "Undo", lit: false, icon: navigation::UNDO, onpress: move |()| keyflow.run(Action::Undo) }
                    if !phone {
                        Key { mark: "redo", says: "Redo", lit: false, icon: navigation::REDO, onpress: move |()| keyflow.run(Action::Redo) }
                    }
                    Key { mark: "back", says: "Back", lit: false, icon: BACK, onpress: step(-1) }
                    Key { mark: "on", says: "On", lit: false, icon: ON, onpress: step(1) }
                    match pane {
                        Pane::Notes => rsx! {
                            Key { mark: "piano", says: "Piano", lit: now.piano, icon: KEYS, onpress: move |()| touch.with_mut(|touch| touch.piano = !touch.piano) }
                        },
                        Pane::Select => rsx! {
                            Key { mark: "extend", says: "Select to a tap", lit: now.extends, icon: EXTEND, onpress: move |()| touch.with_mut(|touch| touch.extends = !touch.extends) }
                        },
                        Pane::Chords => rsx! {
                            Key { mark: "erase", says: "Delete", lit: false, icon: ERASE, onpress: move |()| keyflow.touch_does(V::ChartDelete) }
                        },
                    }
                    Key { mark: "done", says: "Done", lit: false, icon: WRITE, onpress: move |()| keyflow.touch_done() }
                }
                match pane {
                    Pane::Notes => rsx! { NoteKeys {} },
                    Pane::Select => rsx! { SelectionKeys {} },
                    Pane::Chords => rsx! { ChordPad {} },
                }
            }
            if pane == Pane::Notes && now.piano {
                Piano {}
            }
        }
    }
}

/// A key that runs an action, lit as the palette's cell for it is.
#[component]
fn Does(
    action: Action,
    #[props(into)] says: String,
    #[props(default)] glyph: Option<Glyph>,
    #[props(default)] icon: Option<Icon>,
    /// The marks of what's selected, for a key that puts one.
    #[props(default)]
    marks: Vec<BarMark>,
    #[props(default)] wide: f64,
) -> Element {
    let keyflow: Keyflow = use_context();
    let lit = crate::palette::lit(action, &keyflow.page.read(), &marks);
    rsx! {
        Key { mark: action.id(), says, lit, glyph, icon, wide, onpress: move |()| keyflow.run(action) }
    }
}

/// A key that opens its choices in the row's place.
#[component]
fn Opens(choices: Choices, #[props(into)] says: String, lit: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    rsx! {
        Key { mark: "open-{says}", says, lit, onpress: move |()| touch.write().choices = Some(choices) }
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

/// The choices opened, and the way back.
#[component]
fn ChoiceRow(choices: Choices) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let marks = match choices {
        Choices::Dynamics | Choices::Bar => crate::palette::marks_selected(&keyflow.chart.read().text, &keyflow.page.read()),
        Choices::Tuplets | Choices::Articulations | Choices::Ornaments => Vec::new(),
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
    let mut touch = keyflow.touch;
    let voice = keyflow.page.read().input.voice;
    let tuplet = keyflow.page.read().input.duration.tuplet.map(|ratio| ratio.numerator);
    let now = touch();
    rsx! {
        Line {
            for value in NOTE_VALUES {
                Does { key: "{value_name(value).0}", action: Action::Note(value), says: value_name(value).0, glyph: Glyph::Note(value) }
            }
            Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot }
            Does { action: Action::Rest, says: "Rest", glyph: Glyph::Rest }
            Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie }
        }
        if let Some(choices) = now.choices {
            ChoiceRow { choices }
        } else {
            Line {
                Does { action: Action::Accidental(-1), says: "♭" }
                Does { action: Action::Accidental(0), says: "♮" }
                Does { action: Action::Accidental(1), says: "♯" }
                Opens { choices: Choices::Tuplets, says: tuplet.map_or_else(|| "3:2".to_owned(), |notes| format!("{notes}:")), lit: tuplet.is_some() }
                Key { mark: "voice", says: "V{voice + 1}", lit: voice > 0, onpress: move |()| keyflow.touch_does(V::SetVoice { voice: (voice + 1) % 4 + 1 }) }
                if now.piano {
                    Key { mark: "joins", says: "Add", lit: now.joins, onpress: move |()| touch.with_mut(|touch| touch.joins = !touch.joins) }
                } else {
                    Key { mark: "octave", says: "8va", lit: false, onpress: move |()| keyflow.touch_does(V::StepOctave { up: true }) }
                }
                Key { mark: "up", says: "Up", lit: false, icon: UP, onpress: move |()| keyflow.touch_does(V::StepPitch { up: true }) }
                Key { mark: "down", says: "Down", lit: false, icon: DOWN, onpress: move |()| keyflow.touch_does(V::StepPitch { up: false }) }
                Key { mark: "erase", says: "Delete", lit: false, icon: ERASE, onpress: move |()| keyflow.touch_does(V::ChartDelete) }
            }
        }
    }
}

/// What's done to what's selected.
#[component]
fn SelectionKeys() -> Element {
    let keyflow: Keyflow = use_context();
    let now = (keyflow.touch)();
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
            Does { action: Action::Transpose(1), says: "Up", icon: UP }
            Does { action: Action::Transpose(-1), says: "Down", icon: DOWN }
            Key { mark: "erase", says: "Delete", lit: false, icon: ERASE, onpress: move |()| keyflow.touch_does(V::ChartDelete) }
            Opens { choices: Choices::Bar, says: "Bar", lit: now.choices == Some(Choices::Bar) }
            Key { mark: "more", says: "More", lit: (keyflow.menu)().is_some(), icon: MORE, onpress: move |()| crate::menu::open(keyflow, (0.0, 0.0)) }
        }
        if let Some(choices) = now.choices {
            ChoiceRow { choices }
        } else if let Some(marked) = marked {
            Line {
                if marked.retypes() {
                    Key { mark: "mark-change", says: "Change", lit: false, onpress: move |()| keyflow.touch_does(V::RenameSection) }
                }
                if marked.stretches() {
                    Key { mark: "mark-shorter", says: "Shorter", lit: false, onpress: move |()| keyflow.touch_does(V::ExtendChartSelection { by: -1 }) }
                    Key { mark: "mark-longer", says: "Longer", lit: false, onpress: move |()| keyflow.touch_does(V::ExtendChartSelection { by: 1 }) }
                }
            }
        } else {
            Line {
                Does { action: Action::Slur, says: "Slur", glyph: Glyph::Slur }
                Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie }
                Opens { choices: Choices::Articulations, says: "> •", lit: marks }
                Opens { choices: Choices::Ornaments, says: "(×)", lit: false }
                Opens { choices: Choices::Dynamics, says: "mf", lit: false }
                Does { action: Action::Accidental(-1), says: "♭" }
                Does { action: Action::Accidental(0), says: "♮" }
                Does { action: Action::Accidental(1), says: "♯" }
                Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot }
            }
        }
    }
}
