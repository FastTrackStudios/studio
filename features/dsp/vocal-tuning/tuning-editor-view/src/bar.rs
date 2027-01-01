//! The editor's bar: its tools, the scale and how hard it snaps to it, and
//! the picked note's values, each turned, typed or put back.

use std::rc::Rc;

use audio_editor_view::Gap;
use components::Press;
use components::{Menu, MenuRow};
use dioxus::prelude::*;
use tuning_editor::{TuningTool, gesture};
use vocal_tuning::{Note, Scale, ScaleKind, note_name};

/// How tall the bar is.
pub const BAR: f64 = 38.0;

/// A value held and turned in the bar: which, and how far up from where it
/// was pressed, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turning {
    pub value: Value,
    pub from: f64,
    pub up: f64,
}

/// What the bar holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// The picked note's.
    Note(TuningTool),
    /// How far the Snap button goes.
    Strength,
    /// How far the Time button goes.
    Timing,
}

impl Value {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Value::Note(tool) => tool.name(),
            Value::Strength => "Strength",
            Value::Timing => "Timing",
        }
    }
}

/// A part of the whole as it's typed: `80` or `80 %`.
#[must_use]
pub fn percent(text: &str) -> Option<f64> {
    let typed: f64 = text.trim().trim_end_matches('%').trim().parse().ok()?;
    (0.0..=100.0).contains(&typed).then_some(typed / 100.0)
}

/// The six a note has, in the bar's order.
pub const VALUES: [TuningTool; 6] = [
    TuningTool::Main,
    TuningTool::Vibrato,
    TuningTool::Drift,
    TuningTool::Formant,
    TuningTool::Transition,
    TuningTool::Gain,
];

/// A value being typed: the keyboard is its own until it's done.
#[derive(Clone)]
struct Draft {
    text: String,
    /// Nothing typed yet: the first key replaces what it stood at.
    fresh: bool,
    _keyboard: Rc<keyboard_focus::Claim>,
}

impl Draft {
    fn over(text: String) -> Draft {
        Draft {
            text,
            fresh: true,
            _keyboard: Rc::new(keyboard_focus::claim()),
        }
    }

    fn with(self, text: String) -> Draft {
        Draft {
            text,
            fresh: false,
            ..self
        }
    }
}

/// A value: dragged up and down it turns, a double click puts it back, Alt
/// and a double click (or Enter) types it.
#[component]
pub fn Field(
    value: Value,
    said: String,
    turning: Signal<Option<Turning>>,
    /// There's nothing to turn.
    #[props(default)]
    off: bool,
    /// What was typed, taken or not.
    ontype: Callback<String, bool>,
    onback: EventHandler<()>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let mut draft = use_signal(|| None::<Draft>);
    let mut refused = use_signal(|| false);
    let name = value.name();
    let hand = if off {
        "opacity:0.45; cursor:default;"
    } else {
        "cursor:ns-resize;"
    };
    let held = turning().is_some_and(|turning| turning.value == value);
    let edge = if refused() {
        look.meters.danger.css()
    } else if draft.read().is_some() || held {
        chrome.accent.css()
    } else {
        "transparent".to_owned()
    };
    let shown = draft.read().as_ref().map_or_else(|| said.clone(), |draft| draft.text.clone());
    let begin = {
        let said = said.clone();
        move || {
            draft.set(Some(Draft::over(said.clone())));
            refused.set(false);
        }
    };
    let (mut typed, mut entered) = (begin.clone(), begin);
    rsx! {
        div {
            "data-value": "{name}",
            role: "spinbutton",
            tabindex: "0",
            "aria-label": "{name}",
            "aria-valuetext": "{said}",
            title: "{name}",
            style: "flex:none; height:28px; padding:0 8px; display:flex; align-items:center; gap:6px; border-radius:6px; border:1px solid {edge}; outline:none; \
                    font-size:12px; white-space:nowrap; {hand}",
            onmousedown: move |event: MouseEvent| {
                event.stop_propagation();
                if !off && draft.peek().is_none() {
                    turning.set(Some(Turning { value, from: event.client_coordinates().y, up: 0.0 }));
                }
            },
            ondoubleclick: move |event: MouseEvent| {
                event.stop_propagation();
                turning.set(None);
                if off {
                    return;
                }
                if event.modifiers().alt() { typed() } else { onback.call(()) }
            },
            onfocusout: move |_| draft.set(None),
            onkeydown: move |event: KeyboardEvent| {
                let key = event.key();
                let Some(typing) = draft.peek().clone() else {
                    if key == Key::Named(NamedKey::Enter) && !off {
                        event.stop_propagation();
                        entered();
                    }
                    return;
                };
                event.stop_propagation();
                event.prevent_default();
                match key {
                    Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Tab) => {
                        if ontype.call(typing.text) { draft.set(None) } else { refused.set(true) }
                    }
                    Key::Named(NamedKey::Escape) => draft.set(None),
                    Key::Named(NamedKey::Backspace) => {
                        let mut left = if typing.fresh { String::new() } else { typing.text.clone() };
                        left.pop();
                        refused.set(false);
                        draft.set(Some(typing.with(left)));
                    }
                    Key::Character(more) => {
                        refused.set(false);
                        let text = if typing.fresh { more } else { format!("{}{more}", typing.text) };
                        draft.set(Some(typing.with(text)));
                    }
                    _ => {}
                }
            },
            span { style: "color:{chrome.text_dim.css()};", "{name}" }
            span { style: "min-width:52px; text-align:right; color:{chrome.text_bright.css()}; font-variant-numeric:tabular-nums;", "{shown}" }
        }
    }
}

/// The scale's menu: the song's or the notes' own, then a key, then a kind.
fn rows(scale: Scale, own: bool, song: bool) -> Vec<MenuRow> {
    let known = if song { "The song's key" } else { "The notes' own" };
    let mut rows = vec![MenuRow::item(known, own), MenuRow::Separator];
    rows.extend((0..12).map(|root| MenuRow::item(root_name(root), !own && scale.root == root)));
    rows.push(MenuRow::Separator);
    rows.extend(ScaleKind::ALL.map(|kind| MenuRow::item(kind.name(), !own && scale.kind == kind)));
    rows
}

fn root_name(root: u8) -> String {
    note_name(60 + i32::from(root))
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
        .to_owned()
}

/// What a pick from [`rows`] comes to: none, the notes' own.
fn chosen(row: usize, scale: Scale) -> Option<Scale> {
    match row {
        0..=1 => None,
        2..=13 => Some(Scale::new((row - 2) as u8, scale.kind)),
        _ => ScaleKind::ALL.get(row.checked_sub(15)?).map(|kind| Scale::new(scale.root, *kind)),
    }
}

/// The scale, and the menu that changes it.
#[component]
pub fn ScaleChoice(scale: Scale, own: bool, song: bool, onscale: EventHandler<Option<Scale>>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let mut open = use_signal(|| false);
    rsx! {
        div { style: "position:relative; flex:none;",
            div {
                "data-press": "Scale",
                role: "button",
                "aria-label": "Scale",
                title: "Scale",
                style: "height:28px; padding:0 10px; display:flex; align-items:center; border-radius:6px; background:{chrome.surface.css()}; color:{chrome.text.css()}; \
                        font-size:12px; white-space:nowrap; cursor:pointer;",
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    open.toggle();
                },
                "{scale}"
            }
            if open() {
                Menu {
                    rows: rows(scale, own, song),
                    left: 0.0,
                    top: 32.0,
                    width: 190.0,
                    on_pick: move |row| onscale.call(chosen(row, scale)),
                    on_close: move |()| open.set(false),
                }
            }
        }
    }
}

/// The tools, one in hand.
#[component]
pub fn Tools(tool: TuningTool, ontool: EventHandler<TuningTool>) -> Element {
    rsx! {
        for (n, one) in TuningTool::ALL.into_iter().enumerate() {
            Press { key: "{n}", name: one.name(), word: one.name(), on: one == tool, onpress: move |()| ontool.call(one) }
        }
        Gap {}
    }
}

/// The picked note's pitch, and what the tool in hand edits. Several picked,
/// they're the first's, and turn together; none, their places stay, so the
/// notes don't move as one is picked.
#[component]
pub fn Values(
    note: ReadSignal<Option<Note>>,
    tool: TuningTool,
    turning: Signal<Option<Turning>>,
    ontype: Callback<(TuningTool, String), bool>,
    onback: EventHandler<TuningTool>,
) -> Element {
    let note = note();
    rsx! {
        for one in VALUES.into_iter().filter(|one| *one == TuningTool::Main || *one == tool) {
            Field {
                key: "{one.name()}",
                value: Value::Note(one),
                said: note.map(|note| gesture::readout(one, &note)).unwrap_or_default(),
                turning,
                off: note.is_none(),
                ontype: move |text| ontype.call((one, text)),
                onback: move |()| onback.call(one),
            }
        }
    }
}

/// Said over the notes: a gesture's value, beside the pointer.
#[component]
pub fn Said(said: ReadSignal<Option<(f64, f64, Rc<str>)>>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let Some((x, y, said)) = said() else { return rsx! {} };
    rsx! {
        div {
            "data-said": "{said}",
            style: "position:absolute; left:{x + 14.0}px; top:{y - 30.0}px; padding:3px 7px; border-radius:5px; background:{chrome.surface_raised.css()}; \
                    color:{chrome.text_bright.css()}; font-size:12px; white-space:nowrap; pointer-events:none;",
            "{said}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scales_menu_picks_a_key_a_kind_or_the_notes_own() {
        let minor = Scale::new(9, ScaleKind::Minor);
        let rows = rows(minor, false, false);
        let labelled = |row: usize| match &rows[row] {
            MenuRow::Item { label, checked, .. } => (label.clone(), *checked),
            other => panic!("{other:?}"),
        };
        assert_eq!(labelled(11), ("A".to_owned(), true));
        assert_eq!(chosen(4, minor), Some(Scale::new(2, ScaleKind::Minor)));
        assert_eq!(chosen(0, minor), None);
        for (n, kind) in ScaleKind::ALL.into_iter().enumerate() {
            assert_eq!(labelled(15 + n), (kind.name().to_owned(), kind == ScaleKind::Minor));
            assert_eq!(chosen(15 + n, minor), Some(Scale::new(9, kind)));
        }
    }
}
