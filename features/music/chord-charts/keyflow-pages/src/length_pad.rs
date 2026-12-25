//! The palette's keys to write with: what is entered (chords, notes or
//! rhythms), the note lengths on one row, the key's seven degrees on the
//! other, and the tools under them, which change what is in hand between a
//! press and the next. What they do is keyflow-lang's (`edit::degrees`);
//! here is how they stand, and what is remembered of them.

use app_shell::ui::Icon;
use chart::{ChartViewAction as V, Enters};
use dioxus::prelude::*;
use keyflow_lang::edit::{Kind, Names, Value, chords};
use notation_view::keys::Held;

use crate::actions::{Action, NOTE_VALUES, value_name};
use crate::chord_pad::{MORE, QUALITIES};
use crate::parts::Glyph;
use crate::state::Keyflow;
use crate::touch_bar::{BACK, ChoiceRow, DEGREE, DOWN, Does, KEYS, Key, Line, NextRow, Opens, SIDE, UP};
use crate::touch_edit::{Choices, Pane, is_on};
use crate::turning::Way;

/// What duration mode is remembered as.
pub(crate) const LENGTHS: &str = "duration-mode";

/// What is entered, as the keys stand.
pub const KINDS: [Kind; 3] = [Kind::Chords, Kind::Notes, Kind::Rhythms];

const NEXT: Icon = Icon(&["m7 9 5 5 5-5"]);

/// Duration mode as it was last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lengths {
    /// It was what the chart was edited with.
    pub on: bool,
    pub kind: Kind,
    pub names: Names,
    /// The length notes and rhythms are entered with.
    pub value: Value,
    /// And chords: a bar each at first.
    pub chord: Value,
    /// How music was last written: this mode or another.
    pub way: Way,
}

impl Default for Lengths {
    fn default() -> Self {
        Self {
            on: false,
            kind: Kind::Chords,
            names: Names::default(),
            value: Value::Quarter,
            chord: Value::Whole,
            way: Way::default(),
        }
    }
}

/// Before the chords' length, as it's remembered.
const CHORDS: &str = "chords-";

impl Lengths {
    /// The length entered with now.
    #[must_use]
    pub fn length(self) -> Value {
        if self.kind == Kind::Chords { self.chord } else { self.value }
    }

    fn with_length(self, value: Value) -> Self {
        match self.kind {
            Kind::Chords => Self { chord: value, ..self },
            Kind::Notes | Kind::Rhythms => Self { value, ..self },
        }
    }

    /// It as it's remembered.
    #[must_use]
    pub fn id(self) -> String {
        let on = if self.on { "on" } else { "off" };
        format!(
            "{on} {} {} {} {} {CHORDS}{}",
            self.kind.name(),
            self.names.name(),
            value_name(self.value).0,
            self.way.id(),
            value_name(self.chord).0
        )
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
            chord: NOTE_VALUES
                .into_iter()
                .find(|value| has(&format!("{CHORDS}{}", value_name(*value).0)))
                .unwrap_or(first.chord),
            // Kept before there was a word for it: this mode, when it was on.
            way: Way::ALL
                .into_iter()
                .find(|way| has(way.id()))
                .unwrap_or(if has("on") { Way::Write } else { first.way }),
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
    pub(crate) fn keep_lengths(mut self, lengths: Lengths) {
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

    /// Into editing by finger: writing what was written last.
    pub fn edit_by_touch(self) {
        self.choose_pane(Pane::Write);
    }

    /// `kind` is what is entered from here on.
    pub(crate) fn enter_kind(self, kind: Kind) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(Lengths { kind, ..lengths });
    }

    /// Into duration mode as it was last. Notes selected stay so: its keys
    /// change them until one is entered.
    pub(crate) fn touch_lengths(self) {
        if !self.notes_picked() {
            self.enter_lengths();
        }
    }

    fn notes_picked(self) -> bool {
        let page = self.page.peek();
        page.notes.is_some() && !page.input.mode.is_input()
    }

    /// Entering, unless the keys are changing notes selected.
    fn ready_to_write(self) {
        if !self.notes_picked() {
            self.in_lengths();
        }
    }

    fn enter_lengths(self) {
        let lengths = self.touch.peek().lengths;
        // The length first: for rhythms it would be written.
        self.touch_does(V::NoteInputByDegree { enters: Enters::Notes });
        self.touch_does(length(lengths.length()));
        self.touch_does(V::NoteInputByDegree {
            enters: enters(lengths.kind),
        });
    }

    /// In duration mode, from a selection its keys were changing too.
    fn in_lengths(self) {
        if self.page.peek().input.by_degree.is_none() {
            self.enter_lengths();
        }
    }

    pub(crate) fn choose_kind(mut self, kind: Kind) {
        if self.page.peek().input.by_degree == Some(kind) {
            return;
        }
        self.enter_kind(kind);
        self.touch.with_mut(|touch| {
            (touch.octave, touch.bass, touch.under, touch.rest) = (false, false, false, false);
            (touch.qualities, touch.choices) = (None, None);
        });
        self.enter_lengths();
    }

    fn press_length(self, value: Value) {
        let lengths = self.touch.peek().lengths;
        self.keep_lengths(lengths.with_length(value));
        self.ready_to_write();
        self.touch_does(length(value));
    }

    /// Into duration mode, or out of it.
    pub(crate) fn toggle_lengths(self) {
        if self.page.peek().input.by_degree.is_some() {
            self.remember_lengths(false);
            self.touch_does(V::LeaveChartInput);
        } else {
            self.choose_pane(Pane::Write);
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

    pub(crate) fn press_degree(mut self, degree: u8, octave: i8) {
        if self.bass_on(degree) {
            return;
        }
        self.in_lengths();
        self.touch_does(V::EnterDegree { degree, octave });
        self.touch.with_mut(|touch| (touch.octave, touch.under) = (false, false));
    }

    /// The key's chord on a degree with a shape of its own: one step.
    pub(crate) fn enter_shaped(self, shaped: V) {
        self.in_lengths();
        self.touch_does(shaped);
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
        if self.sign_bass(up) {
            return;
        }
        let entering = self.page.peek().input.mode.is_input();
        self.touch_does(if entering {
            V::SetAccidental {
                by: if up { 1 } else { -1 },
            }
        } else {
            V::StepPitch { up }
        });
    }
}

/// What duration mode enters, and what its keys say: three keys in view, as
/// it changes in the middle of a phrase, and one that turns.
#[component]
fn Switches() -> Element {
    let keyflow: Keyflow = use_context();
    let lengths = (keyflow.touch)().lengths;
    let kind = keyflow.page.read().input.by_degree.unwrap_or(lengths.kind);
    rsx! {
        Line {
            for each in KINDS {
                Key { key: "{each.name()}", mark: "kind-{each.name()}", says: each.name(), lit: each == kind, plain: true, wide: 1.2, onpress: move |()| keyflow.choose_kind(each) }
            }
            crate::turning::NamesKey { wide: 1.2 }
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

/// What changes the note or chord in hand, and what goes between two. The
/// key at the bar's end has the rest of them.
#[component]
fn Tools(kind: Kind, high: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let now = touch();
    let (rhythms, chord) = (kind == Kind::Rhythms, kind == Kind::Chords);
    let (up, down) = if now.octave { ("8va", "8vb") } else { ("Up", "Down") };
    let arrow = |icon: Icon| (!now.octave).then_some(icon);
    let (voice, tuplet, hand) = {
        let page = keyflow.page.read();
        let ratio = page.input.duration.tuplet.map(|ratio| ratio.numerator);
        (page.input.voice, ratio, page.hand.clone())
    };
    if let Some(choices) = now.choices {
        return rsx! { ChoiceRow { choices } };
    }
    let arrows = rsx! {
        Key { mark: "up", says: up, lit: false, high, off: rhythms, repeats: !now.octave, icon: arrow(UP), onpress: move |()| keyflow.press_arrow(true) }
        Key { mark: "down", says: down, lit: false, high, off: rhythms, repeats: !now.octave, icon: arrow(DOWN), onpress: move |()| keyflow.press_arrow(false) }
    };
    let signs = rsx! {
        Key { mark: "sharp", says: "♯", lit: false, high, off: rhythms, onpress: move |()| keyflow.press_sign(true) }
        Key { mark: "flat", says: "♭", lit: false, high, off: rhythms, onpress: move |()| keyflow.press_sign(false) }
    };
    let ties = rsx! {
        Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot, high }
        Does { action: Action::Tie, says: "Tie", glyph: Glyph::Tie, high }
    };
    match (chord, now.rest) {
        (true, false) => {
            let under = hand
                .as_deref()
                .and_then(|symbol| symbol.split_once('/'))
                .map(|(_, under)| crate::theory::shown(under));
            rsx! {
                Line {
                    Key { mark: "push", says: "Push", lit: keyflow.hand_pushed(), off: hand.is_none(), high, onpress: move |()| keyflow.push_chord() }
                    Key { mark: "note.rest", says: "Rest", glyph: Glyph::Rest, lit: false, high, onpress: move |()| {
                        keyflow.ready_to_write();
                        keyflow.run(Action::Rest);
                    } }
                    {signs}
                    Key { mark: "bass", says: under.as_ref().map_or_else(|| "/".to_owned(), |under| format!("/{under}")), lit: now.bass || under.is_some(), off: hand.is_none(), high, onpress: move |()| keyflow.press_bass() }
                    Does { action: Action::Dot, says: "Dot", glyph: Glyph::Dot, high }
                    Opens { choices: Choices::Section, says: "Section", lit: false, high }
                    Opens { choices: Choices::Bar, says: "Bar", lit: false, high }
                }
            }
        }
        (true, true) => rsx! {
            Line {
                {arrows}
                {ties}
                Key { mark: "qualities", says: "Type", lit: now.qualities.is_some(), high, onpress: move |()| touch.with_mut(|touch| touch.qualities = if touch.qualities.is_some() { None } else { Some(0) }) }
            }
        },
        (false, false) => rsx! {
            Line {
                {arrows}
                {signs}
                Key { mark: "octave", says: "Oct", lit: now.octave, high, off: rhythms, onpress: move |()| touch.with_mut(|touch| touch.octave = !touch.octave) }
                Key { mark: "note.rest", says: "Rest", glyph: Glyph::Rest, lit: false, high, onpress: move |()| {
                        keyflow.ready_to_write();
                        keyflow.run(Action::Rest);
                    } }
                {ties}
            }
        },
        (false, true) => rsx! {
            Line {
                Does { action: Action::Accidental(0), says: "♮", high }
                Opens { choices: Choices::Tuplets, says: tuplet.map_or_else(|| "3:2".to_owned(), |notes| format!("{notes}:")), lit: tuplet.is_some(), high }
                Does { action: Action::Slur, says: "Slur", glyph: Glyph::Slur, high }
                Opens { choices: Choices::Articulations, says: "> •", lit: false, high }
                Opens { choices: Choices::Ornaments, says: "(×)", lit: false, high }
                Key { mark: "voice", says: "V{voice + 1}", lit: voice > 0, high, onpress: move |()| keyflow.touch_does(V::SetVoice { voice: (voice + 1) % 4 + 1 }) }
                Key { mark: "piano", says: "Piano", lit: now.piano, off: rhythms, high, icon: KEYS, onpress: move |()| touch.with_mut(|touch| touch.piano = !touch.piano) }
                Key { mark: "joins", says: "Add", lit: now.joins, off: rhythms || !now.piano, high, onpress: move |()| touch.with_mut(|touch| touch.joins = !touch.joins) }
            }
        },
    }
}

#[component]
pub fn LengthPad() -> Element {
    let keyflow: Keyflow = use_context();
    let now = (keyflow.touch)();
    let page = keyflow.page.read();
    let kind = page.input.by_degree.unwrap_or(now.lengths.kind);
    let (rhythms, chord) = (kind == Kind::Rhythms, kind == Kind::Chords);
    let scale = page.scale;
    drop(page);
    // The bass is a note.
    let says = if now.bass { Kind::Notes } else { kind };
    // A new chart is not on the page yet as its keys come up: once it is.
    let mut began = use_signal(|| false);
    use_effect(move || {
        let ready = {
            let page = keyflow.page.read();
            !page.status.is_empty() && page.typing.is_none()
        };
        if ready && !*began.peek() {
            began.set(true);
            keyflow.ready_to_write();
        }
    });
    let sideways = keyflow.sideways();
    // Rhythms have no degrees: the lengths have their room.
    let tall = if rhythms && !sideways { SIDE + DEGREE } else { SIDE };
    // On a phone's side what shapes them is on the degrees' row.
    let high = if sideways { DEGREE } else { SIDE };
    // An upright phone's piano is in the place of the degrees and what is entered.
    let piano = kind == Kind::Notes && now.piano && keyflow.phone() && !sideways;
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
        if !sideways && !piano {
            {choices.clone()}
        }
        div { style: if sideways { "display:contents;" } else { "display:flex; width:100%; height:{tall}px;" },
            for value in NOTE_VALUES {
                {
                    let lit = crate::palette::lit(Action::Note(value), &keyflow.page.read(), &[]);
                    rsx! {
                        Key { key: "{value_name(value).0}", mark: "length-{value_name(value).0}", says: value_name(value).0, lit, high: tall, glyph: Glyph::Note(value), onpress: move |()| keyflow.press_length(value) }
                    }
                }
            }
            Key { mark: "double", says: "×2", lit: false, high: tall, onpress: move |()| keyflow.touch_does(V::DoubleDuration) }
            Key { mark: "halve", says: "÷2", lit: false, high: tall, onpress: move |()| keyflow.touch_does(V::HalveDuration) }
        }
        NextRow {}
        if piano {
            crate::piano::Piano { rows: (SIDE + DEGREE) / SIDE }
        } else if !rhythms {
            div { style: if sideways { "display:contents;" } else { "display:flex; width:100%; height:{DEGREE}px;" },
                for degree in 1..=7_u8 {
                    Key {
                        key: "{degree}",
                        mark: "degree-{degree}",
                        says: scale.says(degree, says, now.lengths.names),
                        lit: chord && !now.bass && keyflow.hand_is_on(degree),
                        strong: true,
                        high: DEGREE,
                        tint: crate::degree_tints::of(degree),
                        onpress: move |()| keyflow.press_degree(degree, 0),
                        onslide: (chord && !now.bass).then(|| EventHandler::new(move |slide| keyflow.slides(degree, slide, false))),
                        onflick: (!chord).then(|| EventHandler::new(move |octave: i8| keyflow.press_degree(degree, octave))),
                    }
                }
            }
        }
        Tools { kind, high }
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
                    for (way, chord) in Way::ALL.into_iter().zip([Value::Whole, Value::Half, Value::Eighth]) {
                        let lengths = Lengths {
                            on: true,
                            kind,
                            names,
                            value,
                            chord,
                            way,
                        };
                        assert_eq!(Lengths::named(&lengths.id()), lengths, "{}", lengths.id());
                    }
                }
            }
        }
        assert_eq!(Lengths::named("nothing of ours"), Lengths::default());
        assert_eq!(Lengths::named("on Notes Numbers Quarter").way, Way::Write, "as it was kept before");
    }
}
