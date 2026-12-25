//! Keys that turn: one in the place of a few, saying what is on now. A
//! press goes to the next, held it lists them all. Two there are: how music
//! is written (Write and Text; with a mouse, Notes too) and what the degrees are called.

use app_frame::look::{INK, PILL, RIM};
use dioxus::prelude::*;
use keyflow_lang::edit::{Mode, Names};
use notation_view::PageState;

use crate::length_pad::Lengths;
use crate::parts::ACCENT;
use crate::state::Keyflow;
use crate::touch_bar::Key;
use crate::touch_edit::Pane;

/// How music is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Way {
    /// A length, then the note where it is on the staff.
    #[default]
    Notes,
    /// A length, then the key's degree: chords, notes or rhythms.
    Write,
    /// Keyflow's own text.
    Text,
}

impl Way {
    pub const ALL: [Way; 3] = [Way::Notes, Way::Write, Way::Text];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Way::Notes => "Notes",
            Way::Write => "Write",
            Way::Text => "Text",
        }
    }

    /// It in what is remembered.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Way::Notes => "by-note",
            Way::Write => "by-degree",
            Way::Text => "by-text",
        }
    }

    #[must_use]
    pub fn pane(self) -> Pane {
        match self {
            Way::Notes | Way::Write => Pane::Write,
            Way::Text => Pane::Text,
        }
    }

    /// The one `page` is written in now.
    #[must_use]
    pub fn on(page: &PageState) -> Option<Self> {
        match page.input.mode {
            Mode::Normal => None,
            Mode::Syntax => Some(Way::Text),
            _ if page.input.by_degree.is_some() => Some(Way::Write),
            _ => Some(Way::Notes),
        }
    }
}

/// The one after `now`, round again after the last.
#[must_use]
pub fn next<T: Copy + PartialEq>(all: &[T], now: T) -> T {
    let at = all.iter().position(|each| *each == now).unwrap_or(0);
    all[(at + 1) % all.len()]
}

/// What the degrees are called, in the order the key turns, as it shows them.
pub const NAMES: [Names; 3] = [Names::Numbers, Names::Roman, Names::Letters];

#[must_use]
pub fn shows(names: Names) -> &'static str {
    match names {
        Names::Numbers => "1 2 3",
        Names::Roman => "I ii iii",
        Names::Letters => "C D E",
    }
}

/// Which key's list is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turns {
    Way,
    Names,
}

/// A list open: whose, and where its key is (left, top, and its height,
/// whole pixels of the window).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    pub turns: Turns,
    pub at: (i32, i32),
    pub tall: i32,
}

impl Keyflow {
    /// The ways there are: by finger, the palette's one and text.
    #[must_use]
    pub fn ways(&self) -> &'static [Way] {
        let by_finger = self.phone() || self.page.read().touched;
        if by_finger { &[Way::Write, Way::Text] } else { &Way::ALL }
    }

    /// How music is written now, else the way last used; and whether it is now.
    #[must_use]
    pub fn way(&self) -> (Way, bool) {
        let touch = (self.touch)();
        let chosen = [Way::Write, Way::Text].into_iter().find(|way| touch.pane == Some(way.pane()));
        let on = Way::on(&self.page.read()).or(chosen);
        let way = on.unwrap_or(touch.lengths.way);
        let way = if self.ways().contains(&way) { way } else { Way::Write };
        (way, on.is_some())
    }

    /// Written in `way` from here, where the cursor is.
    pub fn write_in(mut self, way: Way) {
        let sheet = *self.sheet.peek();
        if way == Way::Notes {
            self.choose_pane(Pane::Select);
            self.touch_does(chart::ChartViewAction::NoteInputByName);
        } else {
            self.choose_pane(way.pane());
        }
        // From the palette's sheet: it stays, but over a text's entry.
        self.sheet.set(sheet.filter(|_| !self.text_entry()));
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { way, ..lengths });
    }

    /// The key pressed: the next way; from anything else, the one last used.
    pub fn turn_way(self) {
        let (way, on) = self.way();
        self.write_in(if on { next(self.ways(), way) } else { way });
    }

    pub(crate) fn name_degrees(self, names: Names) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { names, ..lengths });
    }

    fn list_turns(mut self, open: Option<Open>) {
        self.touch.write().turning = open;
    }
}

/// How music is written, among the bar's modes.
#[component]
pub(crate) fn WayKey(wide: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let (way, on) = keyflow.way();
    let then = if on { next(keyflow.ways(), way) } else { way };
    rsx! {
        Key {
            mark: "way", says: way.name(), lit: on, plain: true, wide, next: then.name(),
            onpress: move |()| keyflow.turn_way(),
            onhold: move |(at, tall)| keyflow.list_turns(Some(Open { turns: Turns::Way, at, tall })),
        }
    }
}

/// What the degrees are called.
#[component]
pub(crate) fn NamesKey(wide: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let names = (keyflow.touch)().lengths.names;
    let then = next(&NAMES, names);
    rsx! {
        Key {
            mark: "names", says: shows(names), lit: false, plain: true, wide, next: then.name(),
            onpress: move |()| keyflow.name_degrees(then),
            onhold: move |(at, tall)| keyflow.list_turns(Some(Open { turns: Turns::Names, at, tall })),
        }
    }
}

/// The sign that a key turns.
#[component]
pub(crate) fn TurnSign() -> Element {
    rsx! {
        svg { width: "10", height: "10", view_box: "0 0 24 24", style: "flex:none; width:10px; height:10px; opacity:0.7; pointer-events:none;",
            path { d: "M20 12a8 8 0 1 1-2.5-5.8M20 3v5h-5", fill: "none", stroke: "currentColor", stroke_width: "2.6", stroke_linecap: "round", stroke_linejoin: "round" }
        }
    }
}

/// How long the toolbar's is held before it lists them, milliseconds.
const HELD: u64 = 380;

/// How music is written, on the toolbar and at the head of a phone's
/// palette (`tall` pixels high).
#[component]
pub(crate) fn WayButton(tall: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let (way, on) = keyflow.way();
    let then = if on { next(keyflow.ways(), way) } else { way };
    let (bg, ink) = if on { (ACCENT, "#ffffff") } else { ("transparent", INK) };
    let mut turn = use_signal(|| 0_u32);
    let mut listed = use_signal(|| false);
    let mut let_go = move || {
        let next = turn.peek().wrapping_add(1);
        turn.set(next);
    };
    rsx! {
        div {
            "data-tool": "way",
            "data-now": "{way.name()}",
            "data-lit": "{on}",
            role: "button",
            "aria-label": "{way.name()}. Next: {then.name()}",
            title: "{way.name()}. A press: {then.name()}. Held: all of them",
            style: "position:relative; flex:none; width:92px; height:{tall}px; box-sizing:border-box; display:flex; align-items:center; justify-content:center; gap:5px; \
                    border-radius:999px; background:{bg}; color:{ink}; font-size:13px; font-weight:600; cursor:pointer; white-space:nowrap; touch-action:manipulation; -webkit-touch-callout:none; -webkit-user-select:none; user-select:none;",
            onpointerdown: move |event| {
                let_go();
                listed.set(false);
                let mine = *turn.peek();
                let (at, on) = (event.client_coordinates(), event.element_coordinates());
                spawn(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(HELD)).await;
                    if *turn.peek() == mine {
                        listed.set(true);
                        keyflow.list_turns(Some(Open { turns: Turns::Way, at: ((at.x - on.x) as i32, (at.y - on.y) as i32), tall: tall as i32 }));
                    }
                });
            },
            onpointerup: move |_| let_go(),
            onpointercancel: move |_| let_go(),
            onpointerleave: move |_| let_go(),
            onclick: move |_| {
                if !std::mem::take(&mut *listed.write()) {
                    keyflow.turn_way();
                }
            },
            span { style: "pointer-events:none;", "{way.name()}" }
            TurnSign {}
        }
    }
}

const ROW: f64 = 44.0;
const WIDTH: f64 = 168.0;

/// Where a list `tall` high goes in a window of `room`: over its key, or
/// under one near the top, and never past a side.
fn placed(open: Open, tall: f64, room: Option<(f64, f64)>) -> (f64, f64) {
    let (x, y) = (f64::from(open.at.0), f64::from(open.at.1));
    let left = room.map_or(x, |(across, _)| x.min(across - WIDTH - 8.0)).max(8.0);
    let over = y - tall - 6.0;
    (left, if over >= 0.0 { over } else { y + f64::from(open.tall) + 6.0 })
}

/// The list a key held opens.
#[component]
pub fn TurnList() -> Element {
    let keyflow: Keyflow = use_context();
    // The finger that held the key is let go over this: no press outside.
    let mut armed = use_signal(|| false);
    let Some(open) = (keyflow.touch)().turning else {
        return rsx! {};
    };
    let (way, on) = keyflow.way();
    let names = (keyflow.touch)().lengths.names;
    // By mouse there is no Done beside it: the way out is in the list.
    let leaves = open.turns == Turns::Way && on && keyflow.touch_pane().is_none();
    let rows = usize::from(leaves)
        + match open.turns {
            Turns::Way => keyflow.ways().len(),
            Turns::Names => NAMES.len(),
        };
    let (left, top) = placed(open, rows as f64 * ROW + 2.0, (keyflow.viewport)());
    let row = |mark: &'static str, says: String, lit: bool, pick: EventHandler<()>| {
        let ink = if lit { "#ffffff" } else { INK };
        let ground = if lit { ACCENT } else { "transparent" };
        rsx! {
            div {
                key: "{mark}",
                "data-turn": "{mark}",
                role: "menuitemradio",
                "aria-checked": "{lit}",
                style: "height:{ROW}px; padding:0 14px; display:flex; align-items:center; background:{ground}; color:{ink}; font-size:15px; font-weight:600; cursor:pointer;",
                onclick: move |_| {
                    keyflow.list_turns(None);
                    pick.call(());
                },
                "{says}"
            }
        }
    };
    rsx! {
        div { "data-turn-outside": "", style: "position:absolute; inset:0; z-index:48;",
            onpointerdown: move |_| armed.set(true),
            onclick: move |_| {
                if std::mem::take(&mut *armed.write()) {
                    keyflow.list_turns(None);
                }
            },
        }
        div {
            "data-turns": "",
            role: "menu",
            style: "position:absolute; left:{left}px; top:{top}px; z-index:49; width:{WIDTH}px; box-sizing:border-box; border:1px solid {RIM}; border-radius:10px; overflow:hidden; background:{PILL}; box-shadow:0 10px 28px rgba(0,0,0,0.45);",
            match open.turns {
                Turns::Way => rsx! {
                    for each in keyflow.ways().iter().copied() {
                        {row(each.name(), each.name().to_owned(), on && each == way, EventHandler::new(move |()| keyflow.write_in(each)))}
                    }
                    if leaves {
                        {row("Done", "Done".to_owned(), false, EventHandler::new(move |()| keyflow.touch_does(chart::ChartViewAction::LeaveChartInput)))}
                    }
                },
                Turns::Names => rsx! {
                    for each in NAMES {
                        {row(each.name(), format!("{}  {}", shows(each), each.name()), each == names, EventHandler::new(move |()| keyflow.name_degrees(each)))}
                    }
                },
            }
        }
    }
}

/// Keyflow's text by finger: a field the phone's keyboard comes up for,
/// what is in it the page's own typed text.
#[component]
pub(crate) fn TextLine() -> Element {
    let keyflow: Keyflow = use_context();
    let typed = use_memo(move || keyflow.page.read().typed.clone());
    let bar = keyflow.page.read().input.cursor.bar + 1;
    let mut shown = use_signal(|| typed.peek().clone());
    // Written, or taken away on the page.
    use_effect(move || {
        let typed = typed();
        if *shown.peek() != typed {
            shown.set(typed);
        }
    });
    let press = move |name: &str| {
        let _ = keyflow.keys().type_key(name, notation_view::keys::Held::default());
    };
    let tall = crate::touch_bar::SIDE;
    let refused = use_memo(move || keyflow.page.read().said.clone());
    rsx! {
        // Why it isn't written, over it: it stays to be mended.
        if let Some(why) = refused().filter(|_| !typed.read().is_empty()) {
            div { "data-touch-refused": "", role: "status", style: "flex:1 1 100%; box-sizing:border-box; padding:8px 14px; font-size:13px; line-height:1.3; color:#FD7273;", "{why}" }
        }
        div { style: "display:flex; flex:1 1 100%; width:100%; height:{tall}px; box-sizing:border-box; border-bottom:1px solid {crate::touch_bar::HAIR};",
            input {
                "data-touch-text": "",
                r#type: "text",
                aria_label: "Text from bar {bar}",
                placeholder: "Bar {bar}: C /// | F // G //",
                autocapitalize: "none",
                autocomplete: "off",
                "autocorrect": "off",
                spellcheck: "false",
                enterkeyhint: "go",
                value: "{shown}",
                // 16 px or more: smaller, Safari zooms the page to it.
                style: "flex:1 1 0; min-width:0; height:100%; box-sizing:border-box; padding:0 14px; border:none; outline:none; background:transparent; color:inherit; font:600 17px ui-monospace, monospace;",
                onmounted: move |event: MountedEvent| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event: FormEvent| {
                    let now = event.value();
                    for name in crate::typing_line::keys_between(&shown.peek(), &now) {
                        press(&name);
                    }
                    shown.set(now);
                },
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    let name = event.key().to_string();
                    if ["Enter", "Escape"].contains(&name.as_str()) {
                        event.prevent_default();
                        press(&name);
                    }
                },
            }
            div { style: "flex:none; width:{tall * 3.0}px; display:flex;",
                Key { mark: "undo", says: "Undo", lit: false, plain: true, icon: crate::navigation::UNDO, onpress: move |()| keyflow.run(crate::actions::Action::Undo) }
                Key { mark: "text-write", says: "Write it", lit: false, plain: true, off: typed.read().trim().is_empty(), icon: ENTER, onpress: move |()| press("Enter") }
                Key { mark: "done", says: "Done", lit: false, plain: true, icon: crate::touch_bar::WRITE, onpress: move |()| keyflow.touch_done() }
            }
        }
    }
}

const ENTER: app_shell::ui::Icon = app_shell::ui::Icon(&["M20 5v7a3 3 0 0 1-3 3H5", "m9 11-4 4 4 4"]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_turns_through_its_three_and_round() {
        let round = |from: Way| std::iter::successors(Some(from), |way| Some(next(&Way::ALL, *way))).take(4);
        assert_eq!(
            round(Way::Notes).collect::<Vec<_>>(),
            [Way::Notes, Way::Write, Way::Text, Way::Notes]
        );
        let said: Vec<_> = std::iter::successors(Some(Names::Numbers), |names| Some(next(&NAMES, *names)))
            .take(4)
            .map(shows)
            .collect();
        assert_eq!(said, ["1 2 3", "I ii iii", "C D E", "1 2 3"]);
    }

    #[test]
    fn a_list_is_over_its_key_or_under_one_at_the_top() {
        let open = |x, y| Open {
            turns: Turns::Way,
            at: (x, y),
            tall: 44,
        };
        assert_eq!(placed(open(150, 800), 134.0, Some((393.0, 852.0))), (150.0, 660.0));
        assert_eq!(placed(open(330, 800), 134.0, Some((393.0, 852.0))).0, 393.0 - WIDTH - 8.0, "whole");
        assert_eq!(placed(open(20, 60), 134.0, None), (20.0, 110.0), "the toolbar's");
    }
}
