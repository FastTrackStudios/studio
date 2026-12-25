//! Duration mode's keys: the note lengths on one row, the key's seven
//! degrees on the other, and between a press and the next the note in hand,
//! which the last row changes. What they do is keyflow-lang's
//! (`edit::degrees`); here is how they stand, and what is remembered of them.

use app_shell::ui::Icon;
use chart::{ChartViewAction as V, Enters};
use dioxus::prelude::*;
use keyflow_lang::edit::{Kind, Names, Value, chords};
use notation_view::keys::{Held, PASTED, SELECT_ALL};

use crate::actions::{Action, NOTE_VALUES, value_name};
use crate::chord_pad::{MORE, QUALITIES};
use crate::parts::Glyph;
use crate::state::Keyflow;
use crate::touch_bar::{BACK, DOWN, Does, Key, Line, NextRow, SIDE, UP};
use crate::touch_edit::{Pane, is_on, quality};

/// What duration mode is remembered as.
pub(crate) const LENGTHS: &str = "duration-mode";

const NEXT: Icon = Icon(&["m7 9 5 5 5-5"]);

/// Duration mode as it was last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lengths {
    /// It was what the chart was edited with.
    pub on: bool,
    pub kind: Kind,
    pub names: Names,
    pub value: Value,
}

impl Default for Lengths {
    fn default() -> Self {
        Self {
            on: false,
            kind: Kind::default(),
            names: Names::default(),
            value: Value::Quarter,
        }
    }
}

impl Lengths {
    /// It as it's remembered.
    #[must_use]
    pub fn id(self) -> String {
        let on = if self.on { "on" } else { "off" };
        format!("{on} {} {} {}", self.kind.name(), self.names.name(), value_name(self.value).0)
    }

    /// What was remembered; a word that isn't one is as at first.
    #[must_use]
    pub fn named(kept: &str) -> Self {
        let has = |word: &str| kept.split(' ').any(|had| had == word);
        let first = Self::default();
        Self {
            on: has("on"),
            kind: Kind::ALL.into_iter().find(|kind| has(kind.name())).unwrap_or(first.kind),
            names: Names::ALL.into_iter().find(|names| has(names.name())).unwrap_or(first.names),
            value: NOTE_VALUES
                .into_iter()
                .find(|value| has(value_name(*value).0))
                .unwrap_or(first.value),
        }
    }
}

/// `kind` as the view's action names it.
#[must_use]
pub fn enters(kind: Kind) -> Enters {
    match kind {
        Kind::Notes => Enters::Notes,
        Kind::Chords => Enters::Chords,
        Kind::Rhythms => Enters::Rhythms,
    }
}

/// `value`, chosen (or, for rhythms, written).
fn length(value: Value) -> V {
    V::ChooseLength {
        digit: value_name(value).1,
    }
}

impl Keyflow {
    /// Duration mode as `lengths` from here on, and in the next window.
    fn keep_lengths(mut self, lengths: Lengths) {
        if self.touch.peek().lengths == lengths {
            return;
        }
        self.touch.write().lengths = lengths;
        if let Some(memory) = self.supply.peek().as_ref().and_then(|supply| supply.memory.clone()) {
            memory.0.set(LENGTHS, &lengths.id());
        }
    }

    /// Whether the chart is edited in duration mode, remembered.
    pub(crate) fn remember_lengths(self, on: bool) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { on, ..lengths });
    }

    /// Into editing by finger: in duration mode if that was the last, else in `pane`.
    pub fn edit_by_touch(self, pane: Pane) {
        let last = self.touch.peek().lengths.on;
        self.choose_pane(if last { Pane::Duration } else { pane });
    }

    /// Into duration mode as it was last. Notes selected stay so: its keys
    /// change them until one is entered.
    pub(crate) fn touch_lengths(self) {
        let picked = {
            let page = self.page.peek();
            page.notes.is_some() && !page.input.mode.is_input()
        };
        if !picked {
            self.enter_lengths();
        }
    }

    fn enter_lengths(self) {
        let Lengths { kind, value, .. } = self.touch.peek().lengths;
        // The length first: for rhythms it would be written.
        self.touch_does(V::NoteInputByDegree { enters: Enters::Notes });
        self.touch_does(length(value));
        self.touch_does(V::NoteInputByDegree { enters: enters(kind) });
    }

    /// In duration mode, from a selection its keys were changing too.
    fn in_lengths(self) {
        if self.page.peek().input.by_degree.is_none() {
            self.enter_lengths();
        }
    }

    fn choose_kind(mut self, kind: Kind) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { kind, ..lengths });
        self.touch.with_mut(|touch| (touch.octave, touch.qualities) = (false, None));
        self.in_lengths();
        self.touch_does(V::NoteInputByDegree { enters: enters(kind) });
    }

    fn press_length(self, value: Value) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { value, ..lengths });
        self.touch_does(length(value));
    }

    /// Into duration mode, or out of it.
    pub(crate) fn toggle_lengths(self) {
        if self.page.peek().input.by_degree.is_some() {
            self.remember_lengths(false);
            self.touch_does(V::LeaveChartInput);
        } else {
            self.choose_pane(Pane::Duration);
        }
    }

    /// Shift and a digit in duration mode, where the digit alone is a degree:
    /// the length that digit is in note input. By the key's place (`Digit5`):
    /// what Shift types there is another character on each keyboard.
    pub(crate) fn length_key(self, code: &str, held: Held) -> bool {
        let shifted = held.shift && !held.ctrl && !held.alt;
        if !shifted || *self.text_focused.peek() || self.space() != crate::actions::SpaceId::Chart {
            return false;
        }
        let (entering, typing) = {
            let page = self.page.peek();
            (page.input.by_degree.is_some(), page.typing.is_some())
        };
        let digit = code.strip_prefix("Digit").and_then(|digit| digit.parse().ok());
        let Some(value) = digit.and_then(Value::from_key).filter(|_| entering && !typing) else {
            return false;
        };
        self.press_length(value);
        true
    }

    fn press_degree(mut self, degree: u8, octave: i8) {
        self.in_lengths();
        self.touch_does(V::EnterDegree { degree, octave });
        self.touch.write().octave = false;
    }

    /// An arrow: a step of the scale, or the octave asked for.
    fn press_arrow(mut self, up: bool) {
        if std::mem::take(&mut self.touch.write().octave) {
            self.touch_does(V::StepOctave { up });
        } else {
            self.touch_does(V::StepDiatonic { up });
        }
    }

    /// A half step: in note input what the sign's key is there.
    fn press_sign(self, up: bool) {
        let entering = self.page.peek().input.mode.is_input();
        self.touch_does(if entering {
            V::SetAccidental {
                by: if up { 1 } else { -1 },
            }
        } else {
            V::StepPitch { up }
        });
    }

    /// The chord in hand with `pressed` put on its quality, or taken off.
    fn press_quality(self, pressed: &str) {
        let Some(symbol) = self.page.peek().hand.clone() else { return };
        let had = chords::parts(&symbol).map(|(_, _, had, _)| had.to_owned()).unwrap_or_default();
        let Some(chord) = chords::with_quality(&symbol, &quality(&had, pressed)) else {
            return;
        };
        self.touch_does(V::TypeChord);
        let typed = format!("{PASTED}{chord}");
        for name in [SELECT_ALL, &typed, "Enter"] {
            let _ = self.keys().type_key(name, Held::default());
        }
    }
}

/// One of a few: the choices side by side, the one that is on lighter.
#[component]
fn Switch(
    /// Its choices' names, and what scripts find each by.
    mark: &'static str,
    names: Vec<&'static str>,
    on: usize,
    onchoose: EventHandler<usize>,
) -> Element {
    let keyflow: Keyflow = use_context();
    let (grows, least) = if keyflow.sideways() { (3.6, SIDE * 3.2) } else { (1.0, 0.0) };
    rsx! {
        div { role: "radiogroup", style: "flex:{grows} 1 {least}px; min-width:0; height:{SIDE}px; display:flex; align-items:center; padding:0 2.5px; box-sizing:border-box;",
            for (n, name) in names.into_iter().enumerate() {
                div {
                    key: "{name}",
                    "data-touch-key": "{mark}-{name}",
                    "data-lit": "{n == on}",
                    class: "kf-touch",
                    role: "radio",
                    "aria-checked": "{n == on}",
                    "aria-label": "{name}",
                    style: "flex:1 1 0; min-width:0; height:{SIDE}px; display:flex; align-items:center; cursor:pointer; touch-action:manipulation; -webkit-user-select:none; user-select:none;",
                    onclick: move |_| onchoose.call(n),
                    div {
                        style: format!(
                            "width:100%; height:{}px; display:flex; align-items:center; justify-content:center; font-size:13px; font-weight:600; {}",
                            SIDE - 13.0,
                            if n == on {
                                "background:rgba(255,255,255,0.18); color:#ffffff; border-radius:8px;"
                            } else {
                                "background:transparent; color:rgba(237,237,239,0.72); border-radius:8px;"
                            },
                        ),
                        "{name}"
                    }
                }
            }
        }
    }
}

/// What duration mode enters, and what its keys say.
#[component]
fn Switches() -> Element {
    let keyflow: Keyflow = use_context();
    let lengths = (keyflow.touch)().lengths;
    let kind = keyflow.page.read().input.by_degree.unwrap_or(lengths.kind);
    let at = |names: Names| Names::ALL.iter().position(|each| *each == names).unwrap_or(0);
    rsx! {
        Line {
            Switch {
                mark: "kind",
                names: Kind::ALL.map(Kind::name).to_vec(),
                on: Kind::ALL.iter().position(|each| *each == kind).unwrap_or(0),
                onchoose: move |n: usize| keyflow.choose_kind(Kind::ALL[n]),
            }
            div { style: "flex:none; width:1px; height:{SIDE - 22.0}px; align-self:center; background:rgba(255,255,255,0.14);" }
            Switch {
                mark: "names",
                names: Names::ALL.map(Names::name).to_vec(),
                on: at(lengths.names),
                onchoose: move |n: usize| {
                    let lengths = keyflow.touch.peek().lengths;
                    keyflow.keep_lengths(Lengths { names: Names::ALL[n], ..lengths });
                },
            }
        }
    }
}

/// The chord in hand's qualities, a page of six at a time.
#[component]
fn QualityRow(page: usize) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let all: Vec<_> = QUALITIES.iter().chain(&MORE).copied().collect();
    let pages = all.len().div_ceil(6);
    let hand = keyflow.page.read().hand.clone();
    let had = hand.as_deref().and_then(chords::parts).map(|(_, _, had, _)| had.to_owned());
    rsx! {
        Line {
            Key { mark: "qualities-back", says: "Back", lit: false, icon: BACK, onpress: move |()| touch.write().qualities = None }
            for (written, says) in all.into_iter().skip(page * 6).take(6) {
                Key {
                    key: "{written}",
                    mark: "quality-{written}",
                    says,
                    lit: had.as_deref().is_some_and(|had| is_on(had, written)),
                    off: had.is_none(),
                    onpress: move |()| keyflow.press_quality(written),
                }
            }
            Key { mark: "qualities-more", says: "More qualities", lit: false, icon: NEXT, onpress: move |()| touch.write().qualities = Some((page + 1) % pages) }
        }
    }
}

#[component]
pub fn LengthPad() -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let now = touch();
    let page = keyflow.page.read();
    let kind = page.input.by_degree.unwrap_or(now.lengths.kind);
    let (rhythms, chord) = (kind == Kind::Rhythms, kind == Kind::Chords);
    let scale = page.scale;
    drop(page);
    let (up, down) = if now.octave { ("8va", "8vb") } else { ("Up", "Down") };
    let arrow = |icon: Icon| (!now.octave).then_some(icon);
    let sideways = keyflow.sideways();
    let tall = rhythms && !sideways;
    let choices = rsx! {
        if let Some(qualities) = now.qualities.filter(|_| chord) {
            QualityRow { page: qualities }
        } else {
            Switches {}
        }
    };
    rsx! {
        // A phone on its side: the lengths beside the line that tells the
        // place, the degrees and what shapes them, then the switches.
        if !sideways {
            {choices.clone()}
        }
        div { style: if sideways { "display:contents;" } else if tall { "display:flex; width:100%; height:{2.0 * SIDE}px;" } else { "display:flex; width:100%; height:{SIDE}px;" },
            for value in NOTE_VALUES {
                {
                    let lit = crate::palette::lit(Action::Note(value), &keyflow.page.read(), &[]);
                    rsx! {
                        Key { key: "{value_name(value).0}", mark: "length-{value_name(value).0}", says: value_name(value).0, lit, tall, glyph: Glyph::Note(value), onpress: move |()| keyflow.press_length(value) }
                    }
                }
            }
            Key { mark: "double", says: "×2", lit: false, tall, onpress: move |()| keyflow.touch_does(V::DoubleDuration) }
            Key { mark: "halve", says: "÷2", lit: false, tall, onpress: move |()| keyflow.touch_does(V::HalveDuration) }
        }
        NextRow {}
        if !rhythms {
            Line {
                for degree in 1..=7_u8 {
                    Key {
                        key: "{degree}",
                        mark: "degree-{degree}",
                        says: scale.says(degree, kind, now.lengths.names),
                        lit: false,
                        strong: true,
                        onpress: move |()| keyflow.press_degree(degree, 0),
                        onflick: (!chord).then(|| EventHandler::new(move |octave: i8| keyflow.press_degree(degree, octave))),
                    }
                }
            }
        }
        Line {
            Key { mark: "up", says: up, lit: false, off: rhythms, repeats: !now.octave, icon: arrow(UP), onpress: move |()| keyflow.press_arrow(true) }
            Key { mark: "down", says: down, lit: false, off: rhythms, repeats: !now.octave, icon: arrow(DOWN), onpress: move |()| keyflow.press_arrow(false) }
            Key { mark: "sharp", says: "♯", lit: false, strong: true, off: rhythms, onpress: move |()| keyflow.press_sign(true) }
            Key { mark: "flat", says: "♭", lit: false, strong: true, off: rhythms, onpress: move |()| keyflow.press_sign(false) }
            if chord {
                Key { mark: "qualities", says: "Type", lit: now.qualities.is_some(), onpress: move |()| touch.with_mut(|touch| touch.qualities = if touch.qualities.is_some() { None } else { Some(0) }) }
            } else {
                Key { mark: "octave", says: "Oct", lit: now.octave, off: rhythms, onpress: move |()| touch.with_mut(|touch| touch.octave = !touch.octave) }
            }
            Does { action: Action::Rest, says: "Rest", glyph: Glyph::Rest }
            Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot }
            Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie }
        }
        NextRow {}
        if sideways {
            {choices}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_mode_is_remembered_and_reads_back() {
        for kind in Kind::ALL {
            for names in Names::ALL {
                for value in NOTE_VALUES {
                    let lengths = Lengths {
                        on: true,
                        kind,
                        names,
                        value,
                    };
                    assert_eq!(Lengths::named(&lengths.id()), lengths, "{}", lengths.id());
                }
            }
        }
        assert_eq!(Lengths::named("nothing of ours"), Lengths::default());
    }
}
