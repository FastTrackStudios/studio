//! What each press and key does on the engraved page, as pure functions:
//! the selection and the chord being typed are view state (not the
//! document); what changes the chart is a [`ChartAction`], sent to the one
//! `execute` every front end uses.
//!
//! The keys are MuseScore's where MuseScore has one (OWNER #953: MuseScore's
//! bindings as the default, on the recommendation): arrows move by beat,
//! Ctrl+arrows by bar, Shift extends, Ctrl+K types a chord symbol (Space to
//! the next beat, Tab to the next bar, Enter done, Escape drop), Ctrl+L
//! words, Delete clears, Insert adds a bar. Where MuseScore has none (a key
//! change typed, a section renamed or moved), ours: K types a key, a
//! selected section is renamed by pressing it again or Enter, and moved by
//! dropping its label on another's.

use chart::{ChartAction, ChartPage, SlotKind};

pub use crate::keys::Held;
use tool::Geometry;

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
    /// A section (from 1), by its label.
    Section(u32),
}

impl Selected {
    /// The bar it starts in.
    pub fn bar(self) -> Option<u32> {
        match self {
            Selected::Nothing | Selected::Section(_) => None,
            Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { from: bar, .. } => Some(bar),
        }
    }

    /// The anchor ids it covers, for the overlay.
    pub fn bars(self) -> Vec<u32> {
        match self {
            Selected::Nothing | Selected::Section(_) => Vec::new(),
            Selected::Bar(bar) | Selected::Beat { bar, .. } => vec![bar],
            Selected::Bars { from, to } => (from..=to).collect(),
        }
    }
}

/// What is being typed, and where it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// A chord symbol on the selected beat.
    Chord,
    /// A key from the selected bar on.
    Key,
    /// The words sung from the selected bar.
    Words,
    /// The selected section's name.
    SectionName,
}

impl Entry {
    pub fn name(self) -> &'static str {
        match self {
            Entry::Chord => "chord",
            Entry::Key => "key",
            Entry::Words => "words",
            Entry::SectionName => "section name",
        }
    }
}

/// Text being typed into the chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typing {
    pub entry: Entry,
    pub text: String,
}

impl Typing {
    fn new(entry: Entry, text: impl Into<String>) -> Option<Typing> {
        Some(Typing { entry, text: text.into() })
    }
}

/// The page's view state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Editing {
    pub selected: Selected,
    /// What is being typed, if anything.
    pub typing: Option<Typing>,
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

/// Every gesture of the chart view, by the name its clip has and its
/// binding: Normal mode's (this module), then the note input modes'
/// ([`crate::modes`], keyflow-lang's note input). The showcase's page
/// lists them, each with its clip.
pub const GESTURES: &[(&str, &str)] = &[
    // Normal mode.
    ("go to a bar", "press a beat: the song goes there"),
    ("select a beat", "press a chord or a beat"),
    ("select a bar", "press its number"),
    ("select bars", "Shift-press another bar"),
    ("select nothing", "press the paper"),
    ("move by beat", "→ / ←"),
    ("move by bar", "Ctrl → / ←"),
    ("extend the selection", "Shift → / ←"),
    ("type a chord", "a chord's letter with a beat picked, then Enter (or Ctrl+K)"),
    ("chords along the beats", "Space while typing a chord: put it, the next beat"),
    ("a chord on the next bar", "Tab while typing a chord: put it, the next bar"),
    ("drop what's typed", "Escape while typing"),
    ("a key change", "K with a bar picked, type, Enter"),
    ("words", "Ctrl+L with a bar picked, type, Enter"),
    ("select a section", "press its label"),
    ("rename a section", "press its label twice (or Enter), type, Enter"),
    ("move a section", "drop its label on another's"),
    ("a rest on a beat", "Delete with a beat picked"),
    ("remove a bar", "Ctrl+Delete"),
    ("a push", "' with a beat picked"),
    ("add a bar", "Insert"),
    ("a chord's quality", "Alt+↑ / Alt+↓ with a chord picked"),
    // The note input modes.
    ("enter notes by name", "N, a duration (1 to 7), a letter"),
    ("enter notes by duration", "Shift+N, ↑ ↓ to the pitch, a duration"),
    ("type Keyflow at the cursor", "Ctrl+T, type, Enter"),
    ("a rest in note input", "0"),
    ("a dotted note", ". before the letter"),
    ("a tie", "T after a note"),
    ("an accidental", "- + = before the letter"),
    ("a semitone up or down", "↑ / ↓ after a note"),
    ("an octave up or down", "Ctrl+↑ / Ctrl+↓ after a note"),
    ("a triplet", "Ctrl+3, then its three"),
    ("notes instead of chord symbols", "Y in note input"),
    ("add a note to the chord", "Shift+A to G after a note"),
    ("a second voice", "Ctrl+Alt+2, then notes"),
    ("respell a note", "J after a note"),
    ("longer or shorter", "W / Q after a note"),
    ("move in note input", "→ / ←, Ctrl → / ← by bar"),
    ("leave note input", "Escape"),
];

/// A press on the anchors `under` (topmost first, as
/// [`Geometry::at`] gives them).
pub fn press(geometry: &Geometry, editing: &Editing, under: &[&str], held: Held) -> Editing {
    let picked = under
        .iter()
        .find_map(|id| geometry.get(id))
        .map(|anchor| match anchor.kind.as_str() {
            "chord" | "beat" => Selected::Beat {
                bar: anchor.num("bar") as u32,
                beat: (anchor.num("beat").floor() as u32).max(1),
            },
            "bar" => Selected::Bar(anchor.num("number") as u32),
            "section" if anchor.num("section") > 0.0 => Selected::Section(anchor.num("section") as u32),
            // Anything else in a bar (a cue, a rest) picks its bar.
            _ if anchor.num("bar") > 0.0 => Selected::Bar(anchor.num("bar") as u32),
            _ => Selected::Nothing,
        });
    let picked = picked.unwrap_or_default();
    // A selected section pressed again: its name typed.
    if let Selected::Section(_) = picked
        && picked == editing.selected
    {
        return Editing {
            selected: picked,
            typing: Typing::new(Entry::SectionName, ""),
        };
    }
    let selected = match (held.shift, editing.selected.bar(), picked.bar()) {
        (true, Some(from), Some(to)) => Selected::Bars {
            from: from.min(to),
            to: from.max(to),
        },
        _ => picked,
    };
    Editing { selected, typing: None }
}

/// A double-click on what `editing` has just selected: what's written there
/// typed again (MuseScore's double-click to edit): the chord on a beat,
/// a section's name; anything else stays selected.
pub fn double(page: &ChartPage, editing: &Editing) -> Editing {
    let typing = match editing.selected {
        Selected::Beat { bar, beat } => {
            let symbol = page.bar(bar).and_then(|b| {
                let at = (beat - 1) * b.beat_ticks();
                b.slots.iter().find_map(|slot| match &slot.kind {
                    SlotKind::Chord { symbol, .. } if slot.at == at => Some(symbol.as_str()),
                    _ => None,
                })
            });
            Typing::new(Entry::Chord, symbol.unwrap_or(""))
        }
        Selected::Section(n) => Typing::new(
            Entry::SectionName,
            page.sections.get(n as usize - 1).map_or("", |s| s.name.as_str()),
        ),
        Selected::Nothing | Selected::Bar(_) | Selected::Bars { .. } => None,
    };
    Editing {
        selected: editing.selected,
        typing,
    }
}

/// A section's label pressed on `from` and let go over `under`: the
/// section moved to where the one under is.
pub fn drop(geometry: &Geometry, from: &str, under: &[&str]) -> Option<ChartAction> {
    let section = |id: &str| {
        geometry
            .get(id)
            .filter(|a| a.kind == "section")
            .map(|a| a.num("section") as u32)
            .filter(|n| *n > 0)
    };
    let from = section(from)?;
    let to = under.iter().find_map(|id| section(id))?;
    (from != to).then_some(ChartAction::MoveSection { section: from, to })
}

/// The bar numbers of `page`, in order.
fn numbers(page: &ChartPage) -> Vec<u32> {
    page.bars().map(|bar| bar.number).collect()
}

/// The bar `by` bars from `bar` (clamped to the chart).
fn bar_from(page: &ChartPage, bar: u32, by: i32) -> u32 {
    let numbers = numbers(page);
    let at = numbers.iter().position(|n| *n == bar).unwrap_or(0) as i32;
    numbers
        .get((at + by).clamp(0, numbers.len() as i32 - 1) as usize)
        .copied()
        .unwrap_or(bar)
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
    matches!(
        key,
        "A" | "B" | "C" | "D" | "E" | "F" | "G" | "a" | "b" | "c" | "d" | "e" | "f" | "g" | "1" | "2" | "3" | "4" | "5" | "6" | "7"
    )
}

/// A key pressed on the page.
pub fn key(page: &ChartPage, editing: &Editing, key: &str, held: Held) -> Outcome {
    if let Some(typed) = &editing.typing {
        return typing(page, editing, typed, key);
    }
    let selected = editing.selected;
    let moved = |selected: Selected| Outcome::view(Editing { selected, typing: None });
    let start = |selected: Selected, entry: Entry, text: &str| {
        Outcome::view(Editing {
            selected,
            typing: Typing::new(entry, text),
        })
    };
    match (key, selected) {
        ("Escape", _) => moved(Selected::Nothing),
        ("ArrowRight" | "ArrowLeft", Selected::Bars { from, to }) if held.shift => {
            let to = bar_from(page, to, if key == "ArrowRight" { 1 } else { -1 }).max(from);
            moved(Selected::Bars { from, to })
        }
        ("ArrowRight" | "ArrowLeft", Selected::Bar(bar) | Selected::Beat { bar, .. }) if held.shift => {
            let to = bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 });
            moved(Selected::Bars {
                from: bar.min(to),
                to: bar.max(to),
            })
        }
        ("ArrowRight" | "ArrowLeft", Selected::Beat { bar, .. }) if held.ctrl => moved(Selected::Beat {
            bar: bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 }),
            beat: 1,
        }),
        ("ArrowRight" | "ArrowLeft", Selected::Beat { bar, beat }) => {
            moved(beat_from(page, bar, beat, if key == "ArrowRight" { 1 } else { -1 }))
        }
        ("ArrowRight" | "ArrowLeft", Selected::Bar(bar) | Selected::Bars { from: bar, .. }) => {
            moved(Selected::Bar(bar_from(page, bar, if key == "ArrowRight" { 1 } else { -1 })))
        }
        ("ArrowRight" | "ArrowLeft", Selected::Section(n)) => {
            let last = page.sections.len() as u32;
            moved(Selected::Section(if key == "ArrowRight" {
                (n + 1).min(last)
            } else {
                n.saturating_sub(1).max(1)
            }))
        }
        ("k" | "K", Selected::Beat { .. }) if held.ctrl => start(selected, Entry::Chord, ""),
        ("k" | "K", Selected::Bar(bar)) if held.ctrl => start(Selected::Beat { bar, beat: 1 }, Entry::Chord, ""),
        ("l" | "L", Selected::Bar(bar) | Selected::Beat { bar, .. }) if held.ctrl => {
            let words = page.bar(bar).and_then(|b| b.lyric.clone()).unwrap_or_default();
            start(Selected::Bar(bar), Entry::Words, &words)
        }
        ("k" | "K", Selected::Bar(bar) | Selected::Beat { bar, .. }) => start(Selected::Bar(bar), Entry::Key, ""),
        ("Enter", Selected::Section(n)) => start(
            selected,
            Entry::SectionName,
            page.sections.get(n as usize - 1).map_or("", |s| s.name.as_str()),
        ),
        (letter, Selected::Beat { .. }) if !held.ctrl && starts_a_chord(letter) => start(selected, Entry::Chord, &letter.to_uppercase()),
        // Ctrl+Delete: the bar out (MuseScore's "remove selected measures").
        ("Delete" | "Backspace", Selected::Beat { bar, .. } | Selected::Bar(bar)) if held.ctrl => Outcome {
            editing: Editing {
                selected: Selected::Bar(bar),
                typing: None,
            },
            action: Some(ChartAction::RemoveBar { bar }),
        },
        ("Delete" | "Backspace", Selected::Beat { bar, beat }) => Outcome {
            editing: editing.clone(),
            action: Some(ChartAction::SetRest { bar, beat }),
        },
        ("Delete" | "Backspace", Selected::Bar(bar)) => Outcome {
            editing: editing.clone(),
            action: Some(ChartAction::RemoveBar { bar }),
        },
        ("'", Selected::Beat { bar, beat }) => {
            let pushed = page.bar(bar).is_some_and(|b| {
                let at = (beat - 1) * b.beat_ticks();
                b.slots
                    .iter()
                    .any(|slot| slot.at == at && matches!(slot.kind, SlotKind::Chord { pushed: true, .. }))
            });
            Outcome {
                editing: editing.clone(),
                action: Some(ChartAction::SetPush {
                    bar,
                    beat,
                    pushed: !pushed,
                }),
            }
        }
        ("Insert", Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { to: bar, .. }) => Outcome {
            editing: Editing {
                selected: Selected::Bar(bar + 1),
                typing: None,
            },
            action: Some(ChartAction::AddBar { after: bar }),
        },
        _ => Outcome::view(editing.clone()),
    }
}

/// A key while something is being typed.
fn typing(page: &ChartPage, editing: &Editing, typed: &Typing, key: &str) -> Outcome {
    let text = typed.text.trim().to_owned();
    let bar = editing.selected.bar();
    // What Enter (or, for a chord, Space and Tab) puts.
    let put = || -> Option<ChartAction> {
        match (typed.entry, editing.selected) {
            (Entry::Chord, Selected::Beat { bar, beat }) => (!text.is_empty()).then(|| ChartAction::SetChord {
                bar,
                beat,
                chord: text.clone(),
            }),
            (Entry::Key, _) => bar
                .filter(|_| !text.is_empty())
                .map(|bar| ChartAction::SetKey { bar, key: text.clone() }),
            // Blank words take the words away.
            (Entry::Words, _) => bar.map(|bar| ChartAction::SetLyric { bar, words: text.clone() }),
            (Entry::SectionName, Selected::Section(section)) => (!text.is_empty()).then(|| ChartAction::NameSection {
                section,
                name: text.clone(),
            }),
            _ => None,
        }
    };
    let keep = |text: String| {
        Outcome::view(Editing {
            selected: editing.selected,
            typing: Typing::new(typed.entry, text),
        })
    };
    match (key, typed.entry, editing.selected) {
        ("Escape", _, _) => Outcome::view(Editing {
            selected: editing.selected,
            typing: None,
        }),
        ("Enter", _, _) => Outcome {
            editing: Editing {
                selected: editing.selected,
                typing: None,
            },
            action: put(),
        },
        (" ", Entry::Chord, Selected::Beat { bar, beat }) => Outcome {
            editing: Editing {
                selected: beat_from(page, bar, beat, 1),
                typing: Typing::new(Entry::Chord, ""),
            },
            action: put(),
        },
        ("Tab", Entry::Chord, Selected::Beat { bar, .. }) => Outcome {
            editing: Editing {
                selected: Selected::Beat {
                    bar: bar_from(page, bar, 1),
                    beat: 1,
                },
                typing: Typing::new(Entry::Chord, ""),
            },
            action: put(),
        },
        ("Backspace", _, _) => {
            let mut text = typed.text.clone();
            text.pop();
            keep(text)
        }
        (one, _, _) if one.chars().count() == 1 => keep(format!("{}{one}", typed.text)),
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
        Selected::Section(n) => format!("Section {n}"),
    };
    match &editing.typing {
        Some(typed) => format!("{place} · {}: {}▏", typed.entry.name(), typed.text),
        None => place,
    }
}

#[cfg(test)]
mod tests;
