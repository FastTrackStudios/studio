//! What each press and key does on the engraved page, as pure functions:
//! the selection and the chord being typed are view state (not the
//! document); what changes the chart is a [`ChartAction`], sent to the one
//! `execute` every front end uses.
//!
//! The keys are MuseScore's where MuseScore has one (OWNER #953: MuseScore's
//! bindings as the default, on the recommendation): arrows move by beat,
//! Ctrl+arrows by bar, Shift extends, Ctrl+K types a chord symbol (Space to
//! the next beat, Tab to the next bar, Enter done, Escape drop), Delete
//! clears, Insert adds a bar.

use chart::{ChartAction, ChartPage, SlotKind};

use crate::geometry::Geometry;

/// What is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Selected {
    #[default]
    Nothing,
    Bar(u32),
    /// A beat of a bar (from 1), where a chord is typed.
    Beat {
        bar: u32,
        beat: u32,
    },
    /// Bars `from` to `to`, both in.
    Bars {
        from: u32,
        to: u32,
    },
}

impl Selected {
    /// The bar it starts in.
    pub fn bar(self) -> Option<u32> {
        match self {
            Selected::Nothing => None,
            Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { from: bar, .. } => Some(bar),
        }
    }

    /// The anchor ids it covers, for the overlay.
    pub fn bars(self) -> Vec<u32> {
        match self {
            Selected::Nothing => Vec::new(),
            Selected::Bar(bar) | Selected::Beat { bar, .. } => vec![bar],
            Selected::Bars { from, to } => (from..=to).collect(),
        }
    }
}

/// The page's view state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Editing {
    pub selected: Selected,
    /// A chord symbol being typed on the selected beat.
    pub typing: Option<String>,
}

/// Keys held with a press or a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
}

/// What a key did: the view state after it, and the edit it makes, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub editing: Editing,
    pub action: Option<ChartAction>,
}

impl Outcome {
    fn view(editing: Editing) -> Outcome {
        Outcome { editing, action: None }
    }
}

/// Every gesture, by name and what it does: the showcase's page lists them.
pub const GESTURES: &[(&str, &str)] = &[
    ("press a chord or a beat", "selects that beat"),
    ("press a bar", "selects the bar"),
    ("Shift-press a bar", "selects the bars from the one selected to it"),
    ("press the page", "selects nothing"),
    ("→ / ←", "the next or previous beat (or bar)"),
    ("Ctrl → / ←", "the next or previous bar"),
    ("Shift → / ←", "extends the bars selected"),
    ("Ctrl+K, or a letter A to G or a degree 1 to 7 on a beat", "types a chord symbol there"),
    ("Space while typing", "puts the chord and goes to the next beat"),
    ("Tab while typing", "puts the chord and goes to the next bar"),
    ("Enter while typing", "puts the chord"),
    ("Escape", "drops what's typed, then the selection"),
    ("Delete on a beat", "a rest there: the band stops"),
    ("Delete on a bar", "removes the bar"),
    ("' on a beat", "pushes its chord an eighth early, or back"),
    ("Insert", "adds a bar after the one selected"),
];

/// A press on the anchors `under` (topmost first, as
/// [`Geometry::at`] gives them).
pub fn press(geometry: &Geometry, editing: &Editing, under: &[&str], held: Held) -> Editing {
    let picked = under.iter().find_map(|id| geometry.get(id)).map(|anchor| match anchor.kind.as_str() {
        "chord" | "beat" => Selected::Beat { bar: anchor.num("bar") as u32, beat: (anchor.num("beat").floor() as u32).max(1) },
        "bar" => Selected::Bar(anchor.num("number") as u32),
        // Anything else in a bar (a cue, a rest) picks its bar.
        _ if anchor.num("bar") > 0.0 => Selected::Bar(anchor.num("bar") as u32),
        _ => Selected::Nothing,
    });
    let picked = picked.unwrap_or_default();
    let selected = match (held.shift, editing.selected.bar(), picked.bar()) {
        (true, Some(from), Some(to)) => Selected::Bars { from: from.min(to), to: from.max(to) },
        _ => picked,
    };
    Editing { selected, typing: None }
}

/// The bar numbers of `page`, in order.
fn numbers(page: &ChartPage) -> Vec<u32> {
    page.bars().map(|bar| bar.number).collect()
}

/// The bar `by` bars from `bar` (clamped to the chart).
fn bar_from(page: &ChartPage, bar: u32, by: i32) -> u32 {
    let numbers = numbers(page);
    let at = numbers.iter().position(|n| *n == bar).unwrap_or(0) as i32;
    numbers.get((at + by).clamp(0, numbers.len() as i32 - 1) as usize).copied().unwrap_or(bar)
}

/// The beat `by` beats from `beat` of `bar`, across barlines.
fn beat_from(page: &ChartPage, bar: u32, beat: u32, by: i32) -> Selected {
    let beats = |bar: u32| page.bar(bar).map_or(4, |b| b.beats());
    let (mut bar, mut beat) = (bar, beat as i32 + by);
    while beat > beats(bar) as i32 {
        let next = bar_from(page, bar, 1);
        if next == bar {
            beat = beats(bar) as i32;
            break;
        }
        beat -= beats(bar) as i32;
        bar = next;
    }
    while beat < 1 {
        let before = bar_from(page, bar, -1);
        if before == bar {
            beat = 1;
            break;
        }
        bar = before;
        beat += beats(bar) as i32;
    }
    Selected::Beat { bar, beat: beat as u32 }
}

/// Whether a chord symbol starts with `key`: a root letter or a degree.
fn starts_a_chord(key: &str) -> bool {
    matches!(key, "A" | "B" | "C" | "D" | "E" | "F" | "G" | "a" | "b" | "c" | "d" | "e" | "f" | "g" | "1" | "2" | "3" | "4" | "5" | "6" | "7")
}

/// A key pressed on the page.
pub fn key(page: &ChartPage, editing: &Editing, key: &str, held: Held) -> Outcome {
    if let Some(typed) = &editing.typing {
        return typing(page, editing, typed, key);
    }
    let selected = editing.selected;
    let moved = |selected: Selected| Outcome::view(Editing { selected, typing: None });
    match (key, selected) {
        ("Escape", _) => moved(Selected::Nothing),
        ("ArrowRight" | "ArrowLeft", Selected::Bars { from, to }) if held.shift => {
            let to = bar_from(page, to, if key == "ArrowRight" { 1 } else { -1 }).max(from);
            moved(Selected::Bars { from, to })
        }
        ("ArrowRight" | "ArrowLeft", Selected::Bar(bar) | Selected::Beat { bar, .. }) if held.shift => {
            let to = bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 });
            moved(Selected::Bars { from: bar.min(to), to: bar.max(to) })
        }
        ("ArrowRight" | "ArrowLeft", Selected::Beat { bar, .. }) if held.ctrl => {
            moved(Selected::Beat { bar: bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 }), beat: 1 })
        }
        ("ArrowRight" | "ArrowLeft", Selected::Beat { bar, beat }) => moved(beat_from(page, bar, beat, if key == "ArrowRight" { 1 } else { -1 })),
        ("ArrowRight" | "ArrowLeft", Selected::Bar(bar) | Selected::Bars { from: bar, .. }) => {
            moved(Selected::Bar(bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 })))
        }
        ("k" | "K", Selected::Beat { .. }) if held.ctrl => Outcome::view(Editing { selected, typing: Some(String::new()) }),
        ("k" | "K", Selected::Bar(bar)) if held.ctrl => Outcome::view(Editing { selected: Selected::Beat { bar, beat: 1 }, typing: Some(String::new()) }),
        (letter, Selected::Beat { .. }) if !held.ctrl && starts_a_chord(letter) => {
            Outcome::view(Editing { selected, typing: Some(letter.to_uppercase()) })
        }
        ("Delete" | "Backspace", Selected::Beat { bar, beat }) => Outcome { editing: editing.clone(), action: Some(ChartAction::SetRest { bar, beat }) },
        ("Delete" | "Backspace", Selected::Bar(bar)) => Outcome { editing: editing.clone(), action: Some(ChartAction::RemoveBar { bar }) },
        ("'", Selected::Beat { bar, beat }) => {
            let pushed = page.bar(bar).is_some_and(|b| {
                let at = (beat - 1) * b.beat_ticks();
                b.slots.iter().any(|slot| slot.at == at && matches!(slot.kind, SlotKind::Chord { pushed: true, .. }))
            });
            Outcome { editing: editing.clone(), action: Some(ChartAction::SetPush { bar, beat, pushed: !pushed }) }
        }
        ("Insert", Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { to: bar, .. }) => {
            Outcome { editing: Editing { selected: Selected::Bar(bar + 1), typing: None }, action: Some(ChartAction::AddBar { after: bar }) }
        }
        _ => Outcome::view(editing.clone()),
    }
}

/// A key while a chord symbol is being typed.
fn typing(page: &ChartPage, editing: &Editing, typed: &str, key: &str) -> Outcome {
    let Selected::Beat { bar, beat } = editing.selected else {
        return Outcome::view(Editing { selected: editing.selected, typing: None });
    };
    let put = || (!typed.trim().is_empty()).then(|| ChartAction::SetChord { bar, beat, chord: typed.trim().to_owned() });
    match key {
        "Escape" => Outcome::view(Editing { selected: editing.selected, typing: None }),
        "Enter" => Outcome { editing: Editing { selected: editing.selected, typing: None }, action: put() },
        " " => Outcome { editing: Editing { selected: beat_from(page, bar, beat, 1), typing: Some(String::new()) }, action: put() },
        "Tab" => Outcome { editing: Editing { selected: Selected::Beat { bar: bar_from(page, bar, 1), beat: 1 }, typing: Some(String::new()) }, action: put() },
        "Backspace" => {
            let mut typed = typed.to_owned();
            typed.pop();
            Outcome::view(Editing { selected: editing.selected, typing: Some(typed) })
        }
        one if one.chars().count() == 1 => Outcome::view(Editing { selected: editing.selected, typing: Some(format!("{typed}{one}")) }),
        _ => Outcome::view(editing.clone()),
    }
}

/// The status line: where the selection is and what is being typed.
pub fn status(editing: &Editing) -> String {
    let place = match editing.selected {
        Selected::Nothing => "Nothing selected".to_owned(),
        Selected::Bar(bar) => format!("Bar {bar}"),
        Selected::Beat { bar, beat } => format!("Bar {bar}, beat {beat}"),
        Selected::Bars { from, to } => format!("Bars {from} to {to}"),
    };
    match &editing.typing {
        Some(typed) => format!("{place} · chord: {typed}▏"),
        None => place,
    }
}

#[cfg(test)]
mod tests;
