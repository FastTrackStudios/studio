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

use chart::{ChartAction, ChartPage, ChartViewAction, Push, SlotKind};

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
    /// A syllable sung at a note or a beat ([`crate::syllables`]).
    Syllable(crate::syllables::Spot),
    /// The selected section's name.
    SectionName,
    /// A cue over the selected bar.
    Cue,
    /// How the selected chord is held: a fret for each string
    /// ([`crate::frets`]).
    Frets,
    /// In note input, the selected chord symbol typed again.
    Retype,
    /// The mark selected, typed again: a dynamic's letters, a tempo's
    /// number, a meter ([`crate::marked`]).
    Mark,
}

impl Entry {
    pub fn name(self) -> &'static str {
        match self {
            Entry::Chord => "chord",
            Entry::Key => "key",
            Entry::Words => "words",
            Entry::Syllable(_) => "word",
            Entry::SectionName => "section name",
            Entry::Cue => "cue",
            Entry::Frets => "frets",
            Entry::Retype => "chord",
            Entry::Mark => "mark",
        }
    }
}

/// Text being typed into the chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typing {
    pub entry: Entry,
    pub text: String,
    /// All of it selected (Ctrl+A): the next key typed replaces it.
    pub selected: bool,
}

impl Typing {
    pub fn new(entry: Entry, text: impl Into<String>) -> Option<Typing> {
        Some(Typing {
            entry,
            text: text.into(),
            selected: false,
        })
    }

    /// The chord symbol of `at`, to type over: the first key replaces what is
    /// there, and leaving it as it is changes nothing.
    fn chord_at(page: &ChartPage, at: Selected) -> Option<Typing> {
        let symbol = symbol_on(page, at).unwrap_or_default();
        Some(Typing {
            entry: Entry::Chord,
            selected: !symbol.is_empty(),
            text: symbol,
        })
    }
}

/// The chord symbol written on the beat selected.
fn symbol_on(page: &ChartPage, at: Selected) -> Option<String> {
    let Selected::Beat { bar, beat } = at else { return None };
    let bar = page.bar(bar)?;
    let at = (beat - 1) * bar.beat_ticks();
    bar.slots.iter().find_map(|slot| match &slot.kind {
        SlotKind::Chord { symbol, .. } if slot.at == at => Some(symbol.clone()),
        _ => None,
    })
}

/// A chord as typed, its root and bass in capitals: `ebm7/bb` is `Ebm7/Bb`.
/// In a chart of numbers a `b` before the degree is a flat.
fn capitals(chord: &str, in_numbers: bool) -> String {
    let mut root = true;
    chord
        .chars()
        .map(|c| {
            let raise = root && matches!(c, 'a'..='g') && !(in_numbers && c == 'b');
            root = c == '/' || (root && matches!(c, '>' | '.' | '\'' | '!'));
            if raise { c.to_ascii_uppercase() } else { c }
        })
        .collect()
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
    /// The edit after `action`, in its undo step.
    pub then: Option<ChartAction>,
}

impl Outcome {
    fn view(editing: Editing) -> Outcome {
        Outcome {
            editing,
            action: None,
            then: None,
        }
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
    (
        "chords along the beats",
        "Space while typing a chord: put it, the next beat (Shift+Space or : back)",
    ),
    (
        "a chord on the next bar",
        "Tab while typing a chord: put it, the next bar (past the last, one more)",
    ),
    ("done typing, what is typed kept", "Escape while typing"),
    ("a key change", "K with a bar picked, type, Enter"),
    (
        "words",
        "Ctrl+L with a note or beat picked, type, Space to the next; with a bar picked, its words, Enter",
    ),
    ("select a section", "press its label"),
    ("rename a section", "press its label twice (or Enter), type, Enter"),
    ("move a section", "drop its label on another's"),
    ("a rest on a beat", "Delete with a beat picked"),
    ("remove a bar", "Ctrl+Delete"),
    ("remove bars", "Ctrl+Delete with bars picked"),
    ("a push", "' with a beat picked"),
    ("add a bar", "Insert, or Shift+Insert before the one picked"),
    ("a chord's quality", "Alt+↑ / Alt+↓ with a chord picked"),
    ("select a note", "press its head, one of a chord's too, or a rest"),
    ("select notes to there", "Shift-press another, or Shift → / ←"),
    ("add a note to the selection", "Ctrl-press it (⌘ on a Mac), again to take it out"),
    ("select notes in a box", "drag over the paper round them"),
    (
        "move notes",
        "drag one up or down, or ↑ / ↓ by a semitone, Alt+Shift+↑ / ↓ by a step, Ctrl+↑ / ↓ by an octave",
    ),
    (
        "change selected notes",
        "1 to 7 their length, . a dot, + - = an accidental, J its spelling, T a tie",
    ),
    ("divide a note into a tuplet", "Ctrl+2 to 9 with it picked: that many in its time"),
    ("make notes rests", "Delete with notes picked"),
    // The note input modes.
    (
        "select a mark",
        "press a dynamic, a hairpin, a cue, a tempo, an ending or an accent: it alone",
    ),
    ("take a mark off", "Delete with it picked"),
    ("type a mark again", "press it twice (or Enter), type, Enter"),
    ("a hairpin longer or shorter", "Shift → / ← with it picked"),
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
    ("notes instead of chord symbols", "Y in note input: chord symbols, and back"),
    ("add a note to the chord", "Shift+A to G after a note"),
    ("a second voice", "Ctrl+Alt+2, then notes"),
    ("respell a note", "J after a note"),
    ("longer or shorter", "W / Q before the letter"),
    ("move in note input", "→ / ←, Ctrl → / ← by bar"),
    ("leave note input", "Escape"),
];

/// What the anchors `under` (topmost first) are, as a selection: a
/// chord's beat, a slash's or a rest's, a bar, a section; anything else in
/// a bar (a cue) its bar. What a press picks and what the pointer is over.
pub fn picked(geometry: &Geometry, under: &[&str]) -> Selected {
    under
        .iter()
        .find_map(|id| geometry.get(id))
        .map(|anchor| match anchor.kind.as_str() {
            // The count-in's are in no bar: nothing to select.
            "chord" | "beat" | "note" | "rest" if anchor.num("bar") > 0.0 => Selected::Beat {
                bar: anchor.num("bar") as u32,
                beat: (anchor.num("beat").floor() as u32).max(1),
            },
            "bar" => Selected::Bar(anchor.num("number") as u32),
            // The row of words is a line's, not its first bar's: a word is
            // pressed for itself ([`crate::syllables`]).
            "lyrics" => Selected::Nothing,
            "section" if anchor.num("section") > 0.0 => Selected::Section(anchor.num("section") as u32),
            _ if anchor.num("bar") > 0.0 => Selected::Bar(anchor.num("bar") as u32),
            _ => Selected::Nothing,
        })
        .unwrap_or_default()
}

/// Where `selected` is drawn: its chord (else its beat), bar or section
/// label's box. None: it isn't on the page.
pub fn rect_of(geometry: &Geometry, selected: Selected) -> Option<tool::Rect> {
    let find =
        |kind: &str, test: &dyn Fn(&tool::Anchor) -> bool| geometry.of_kind(kind).find(|anchor| test(anchor)).map(|anchor| anchor.rect);
    match selected {
        Selected::Nothing | Selected::Bars { .. } => None,
        Selected::Beat { bar, beat } => {
            let on = |anchor: &tool::Anchor| anchor.num("bar") as u32 == bar && (anchor.num("beat").floor() as u32).max(1) == beat;
            find("chord", &on).or_else(|| find("beat", &on))
        }
        Selected::Bar(bar) => find("bar", &|anchor| anchor.num("number") as u32 == bar),
        Selected::Section(n) => find("section", &|anchor| anchor.num("section") as u32 == n),
    }
}

/// What is written on the staff at `tick` (as published) of bar `bar`: the
/// ids of the note or rest there, the chord symbols over it not among them.
#[must_use]
pub fn written_at(geometry: &Geometry, bar: u32, tick: f64) -> Vec<String> {
    let parent = format!("bar:{bar}");
    let Some(slot) = geometry
        .of_kind("beat")
        .find(|slot| slot.parent.as_deref() == Some(parent.as_str()) && (slot.num("tick") - tick).abs() < 0.5)
        .map(|slot| slot.rect)
    else {
        return Vec::new();
    };
    geometry
        .anchors
        .iter()
        .filter(|anchor| matches!(anchor.kind.as_ref(), "note" | "rest") && anchor.num("bar") as u32 == bar)
        .filter(|anchor| {
            let middle = anchor.rect.x + anchor.rect.w / 2.0;
            middle >= slot.x && middle < slot.x + slot.w.max(1.0)
        })
        .map(|anchor| anchor.id.to_string())
        .collect()
}

/// The drawn elements `selected` takes in (their anchors' ids): a bar's
/// chord symbols, slashes and notes, rests, ties, cues and marks; a beat's
/// chord symbol and what's drawn in its slot; a section's bars. What a selection draws again in its colour. The bars, beat slots
/// and pages themselves aren't elements; nor is a bar's number.
#[must_use]
pub fn elements_of(geometry: &Geometry, selected: Selected) -> Vec<String> {
    const NOT_ELEMENTS: [&str; 4] = ["page", "bar", "beat", "measure-number"];
    let elements = || {
        geometry
            .anchors
            .iter()
            .filter(|anchor| !NOT_ELEMENTS.contains(&anchor.kind.as_ref()))
    };
    // A line's opening clef, key and meter are the line's, drawn before its
    // first bar: a key or meter that changes inside a bar is the bar's.
    let drawn_in = |anchor: &tool::Anchor, bar: u32| {
        if !["clef", "key", "time"].contains(&anchor.kind.as_ref()) {
            return true;
        }
        let middle = anchor.rect.x + anchor.rect.w / 2.0;
        geometry
            .of_kind("bar")
            .find(|b| b.num("number") as u32 == bar)
            .is_some_and(|b| middle >= b.rect.x && middle <= b.rect.x + b.rect.w)
    };
    let in_bars = |bars: &[u32]| -> Vec<String> {
        elements()
            .filter(|anchor| {
                let bar = anchor.num("bar") as u32;
                anchor.kind.as_ref() != "section" && bars.contains(&bar) && drawn_in(anchor, bar)
            })
            .map(|anchor| anchor.id.to_string())
            .collect()
    };
    match selected {
        Selected::Nothing => Vec::new(),
        Selected::Bar(_) | Selected::Bars { .. } => in_bars(&selected.bars()),
        Selected::Beat { bar, beat } => {
            let on_beat = |anchor: &tool::Anchor| anchor.num("bar") as u32 == bar && (anchor.num("beat").floor() as u32).max(1) == beat;
            // The beat's slot, across: what's drawn in it is the beat's.
            let slot = geometry.of_kind("beat").find(|anchor| on_beat(anchor)).map(|anchor| anchor.rect);
            elements()
                .filter(|anchor| anchor.num("bar") as u32 == bar && anchor.kind.as_ref() != "section")
                .filter(|anchor| {
                    if anchor.kind.as_ref() == "chord" {
                        return on_beat(anchor);
                    }
                    let middle = anchor.rect.x + anchor.rect.w / 2.0;
                    slot.is_some_and(|slot| middle >= slot.x && middle < slot.x + slot.w.max(1.0))
                })
                .map(|anchor| anchor.id.to_string())
                .collect()
        }
        Selected::Section(n) => {
            let bars: Vec<u32> = geometry
                .of_kind("bar")
                .filter(|anchor| anchor.num("section") as u32 == n)
                .map(|anchor| anchor.num("number") as u32)
                .collect();
            // Its bars' contents: its label (a filled badge) is ringed, not
            // recoloured (one colour would fill the badge and its words alike).
            in_bars(&bars)
        }
    }
}

/// Where `at` (view pixels) is in the chart's units: the bar it's nearest
/// and how far across and down that bar's box (0 to 1 inside it). None on
/// a page with no bars.
#[must_use]
pub fn pointer_at(geometry: &Geometry, at: tool::Point) -> Option<(u32, f64, f64)> {
    let distance = |rect: &tool::Rect| {
        let dx = (rect.x - at.x).max(at.x - (rect.x + rect.w)).max(0.0);
        let dy = (rect.y - at.y).max(at.y - (rect.y + rect.h)).max(0.0);
        dx * dx + dy * dy
    };
    let nearest = geometry
        .of_kind("bar")
        .min_by(|a, b| distance(&a.rect).total_cmp(&distance(&b.rect)))?;
    let rect = nearest.rect;
    Some((
        nearest.num("number") as u32,
        (at.x - rect.x) / rect.w.max(1.0),
        (at.y - rect.y) / rect.h.max(1.0),
    ))
}

/// A press on the anchors `under` (topmost first, as
/// [`Geometry::at`] gives them).
pub fn press(geometry: &Geometry, editing: &Editing, under: &[&str], held: Held) -> Editing {
    let picked = picked(geometry, under);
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
        beat @ Selected::Beat { .. } => Typing::new(Entry::Chord, symbol_on(page, beat).unwrap_or_default()),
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
pub(crate) fn numbers(page: &ChartPage) -> Vec<u32> {
    page.bars().map(|bar| bar.number).collect()
}

/// The bar `by` bars from `bar` (clamped to the chart; `bar` itself in a chart of none).
pub(crate) fn bar_from(page: &ChartPage, bar: u32, by: i32) -> u32 {
    let numbers = numbers(page);
    let at = numbers.iter().position(|n| *n == bar).unwrap_or(0);
    // None on a chart whose every bar was taken out.
    let last = numbers.len().saturating_sub(1);
    let to = at.saturating_add_signed(by as isize).min(last);
    numbers.get(to).copied().unwrap_or(bar)
}

/// The number of the first bar of section `n`, counted from 1.
fn first_bar(page: &ChartPage, n: u32) -> Option<u32> {
    let section = page.sections.get((n as usize).checked_sub(1)?)?;
    section.bars.first().map(|bar| bar.number)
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

/// A key pressed on the page, as a view with no keymap reads it: typed
/// into what's being typed, else its action ([`crate::keys::action_for`],
/// [`run`]).
pub fn key(page: &ChartPage, editing: &Editing, key: &str, held: Held) -> Outcome {
    if let Some(typed) = &editing.typing
        && let Some(key) = crate::keys::field_key(key, held)
    {
        return typing(page, editing, typed, key);
    }
    match crate::keys::action_for(key, held) {
        Some(action) => run(page, editing, action),
        None => Outcome::view(editing.clone()),
    }
}

/// `action` in Normal mode: the selection moved, something to type begun,
/// or the edit it makes. What's being typed is dropped by any of them.
pub fn run(page: &ChartPage, editing: &Editing, action: ChartViewAction) -> Outcome {
    use ChartViewAction as A;
    let selected = editing.selected;
    let moved = |selected: Selected| Outcome::view(Editing { selected, typing: None });
    let start = |selected: Selected, entry: Entry, text: &str| {
        Outcome::view(Editing {
            selected,
            typing: Typing::new(entry, text),
        })
    };
    let edit = |editing: Editing, action: ChartAction| Outcome {
        editing,
        action: Some(action),
        then: None,
    };
    let kept = Editing { selected, typing: None };
    // Where a chord typed goes: the beat selected, else the first beat of the
    // bars or the section.
    let on_beat = match selected {
        Selected::Nothing => None,
        Selected::Beat { .. } => Some(selected),
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => Some(Selected::Beat { bar, beat: 1 }),
        Selected::Section(n) => first_bar(page, n).map(|bar| Selected::Beat { bar, beat: 1 }),
    };
    match (action, selected) {
        (A::LeaveChartInput, _) => moved(Selected::Nothing),
        // Nothing selected: → (or Ctrl+→) takes the first beat, ← the last
        // bar's, as MuseScore's arrows start a selection.
        (A::StepChart { by } | A::StepChartBar { by }, Selected::Nothing) => match (numbers(page).first(), numbers(page).last()) {
            (Some(&first), Some(&last)) => moved(Selected::Beat {
                bar: if by >= 0 { first } else { last },
                beat: 1,
            }),
            _ => moved(Selected::Nothing),
        },
        (A::StepChartBar { by }, Selected::Beat { bar, .. }) => moved(Selected::Beat {
            bar: bar_from(page, bar, by.signum()),
            beat: 1,
        }),
        (A::StepChart { by }, Selected::Beat { bar, beat }) => moved(beat_from(page, bar, beat, by.signum())),
        (A::StepChart { by } | A::StepChartBar { by }, Selected::Bar(bar) | Selected::Bars { from: bar, .. }) => {
            moved(Selected::Bar(bar_from(page, bar, by.signum())))
        }
        // Off a section's name onto the beat beside it: its first, or the
        // last before it.
        (A::StepChart { by }, Selected::Section(n)) => moved(match first_bar(page, n) {
            Some(bar) if by > 0 => Selected::Beat { bar, beat: 1 },
            Some(bar) => beat_from(page, bar, 1, -1),
            None => selected,
        }),
        (A::StepChartBar { by } | A::ExtendChartSelection { by }, Selected::Section(n)) => {
            let last = page.sections.len() as u32;
            moved(Selected::Section(if by > 0 {
                (n + 1).min(last)
            } else {
                n.saturating_sub(1).max(1)
            }))
        }
        (A::TypeChord, _) if on_beat.is_some() => {
            let at = on_beat.unwrap_or_default();
            Outcome::view(Editing {
                selected: at,
                typing: Typing::chord_at(page, at),
            })
        }
        // A bar's words, typed afresh (where in it first: `:2.5 words`). On
        // a beat or a note it is a syllable ([`crate::syllables`]).
        (A::TypeWords, Selected::Bar(bar)) => start(Selected::Bar(bar), Entry::Words, ""),
        (A::TypeKeyChange, Selected::Bar(bar) | Selected::Beat { bar, .. }) => start(Selected::Bar(bar), Entry::Key, ""),
        (A::TypeCue, Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { from: bar, .. }) => {
            start(Selected::Bar(bar), Entry::Cue, "")
        }
        // Typed afresh (the old name is the page's to show): blank keeps it.
        (A::RenameSection, Selected::Section(_)) => start(selected, Entry::SectionName, ""),
        // On a bar: the section it's in, as a press on its name would.
        (A::RenameSection, Selected::Bar(bar) | Selected::Beat { bar, .. }) => match page.section_of(bar) {
            Some(section) => start(Selected::Section(section), Entry::SectionName, ""),
            None => Outcome::view(kept),
        },
        // A letter or a degree on a beat: a chord symbol begun with it.
        // In a chart written in numbers, `b` (a plain letter key, so
        // `B` here) begins a flat degree (`b7`).
        (A::ChartLetter { letter: 'B' }, _) if on_beat.is_some() && page.in_numbers() => {
            start(on_beat.unwrap_or_default(), Entry::Chord, "b")
        }
        (A::ChartLetter { letter } | A::AddToChord { letter }, _)
            if on_beat.is_some() && ('A'..='G').contains(&letter.to_ascii_uppercase()) =>
        {
            let typed = letter.to_ascii_uppercase();
            start(on_beat.unwrap_or_default(), Entry::Chord, typed.encode_utf8(&mut [0; 4]))
        }
        (A::ChartDigit { digit }, Selected::Beat { .. }) if (1..=7).contains(&digit) => start(selected, Entry::Chord, &digit.to_string()),
        (A::ChartRemoveBar, Selected::Beat { bar, .. } | Selected::Bar(bar)) => edit(
            Editing {
                selected: Selected::Bar(bar),
                typing: None,
            },
            ChartAction::RemoveBar { bar },
        ),
        (A::ChartRemoveBar | A::ChartDelete, Selected::Bars { from, to }) => {
            let (from, to) = (from.min(to), from.max(to));
            let left = (page.bars().count() as u32).saturating_sub(to - from + 1).max(1);
            edit(
                Editing {
                    selected: Selected::Bar(from.min(left)),
                    typing: None,
                },
                ChartAction::RemoveBars { from, to },
            )
        }
        // A chord after another in its bar is taken out, the one before
        // carrying on over it; else (a bar's first, or a beat with no chord
        // of its own: Delete again) a rest.
        (A::ChartDelete, Selected::Beat { bar, beat }) => {
            let carry = ChartAction::CarryOver { bar, beat };
            edit(
                kept,
                if page.check(&carry).is_ok() {
                    carry
                } else {
                    ChartAction::SetRest { bar, beat }
                },
            )
        }
        (A::ChartDelete, Selected::Bar(bar)) => edit(kept, ChartAction::RemoveBar { bar }),
        // Pushed that far already: back on its beat.
        (A::TogglePush { by }, Selected::Beat { bar, beat }) => edit(
            kept,
            ChartAction::SetPush {
                bar,
                beat,
                pushed: push_on(page, bar, beat) != Some(by),
                by,
            },
        ),
        (A::InsertBar, Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { to: bar, .. }) => edit(
            Editing {
                selected: Selected::Bar(bar + 1),
                typing: None,
            },
            ChartAction::AddBar { after: bar },
        ),
        (A::InsertBarBefore, Selected::Bar(bar) | Selected::Beat { bar, .. } | Selected::Bars { from: bar, .. }) => edit(
            Editing {
                selected: Selected::Bar(bar),
                typing: None,
            },
            ChartAction::InsertBars {
                before: bar,
                bars: String::new(),
            },
        ),
        _ => Outcome::view(editing.clone()),
    }
}

/// How far the chord written on `beat` of `bar` is pushed.
fn push_on(page: &ChartPage, bar: u32, beat: u32) -> Option<Push> {
    let bar = page.bar(bar)?;
    let at = (beat - 1) * bar.beat_ticks();
    bar.slots.iter().find(|slot| slot.at == at).and_then(|slot| match slot.kind {
        SlotKind::Chord { pushed, .. } => pushed,
        _ => None,
    })
}

/// A key while something is being typed.
pub fn typing(page: &ChartPage, editing: &Editing, typed: &Typing, key: &str) -> Outcome {
    let text = typed.text.trim().to_owned();
    let bar = editing.selected.bar();
    // What Enter (or, for a chord, Space and Tab) puts.
    let put = || -> Option<ChartAction> {
        match (typed.entry, editing.selected) {
            // The chord that was there, not typed over, stays.
            (Entry::Chord, _) if typed.selected => None,
            // As it was: no edit. Emptied: the chord taken out.
            (Entry::Chord, Selected::Beat { bar, beat }) => {
                let had = symbol_on(page, editing.selected);
                let chord = capitals(&text, page.in_numbers());
                if chord.is_empty() {
                    let out = ChartAction::CarryOver { bar, beat };
                    had.map(|_| {
                        if page.check(&out).is_ok() {
                            out
                        } else {
                            ChartAction::SetRest { bar, beat }
                        }
                    })
                } else {
                    (had.as_ref() != Some(&chord)).then_some(ChartAction::SetChord { bar, beat, chord })
                }
            }
            (Entry::Key, _) => bar.filter(|_| !text.is_empty()).map(|bar| ChartAction::SetKey {
                bar,
                key: capitals(&text, false),
            }),
            // Nothing typed (or only the place it started with) keeps the
            // words; a lone `-` takes them away.
            (Entry::Words, _)
                if text.is_empty()
                    || text
                        .strip_prefix(':')
                        .is_some_and(|at| at.chars().all(|c| c.is_ascii_digit() || c == '.')) =>
            {
                None
            }
            (Entry::Words, _) => bar.map(|bar| ChartAction::SetLyric {
                bar,
                words: if text == "-" { String::new() } else { text.clone() },
            }),
            // Blank takes the cue away.
            (Entry::Cue, _) => bar.map(|bar| ChartAction::SetCue { bar, cue: text.clone() }),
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
            then: None,
        },
        // Past the last bar: one more, to go on typing in. What's typed next
        // must not write over the chord just put. (A chord taken out there
        // adds none.)
        ("Tab", Entry::Chord, Selected::Beat { bar, .. }) if bar_from(page, bar, 1) == bar && !(text.is_empty() && put().is_some()) => {
            let more = Some(ChartAction::AddBar { after: bar });
            let (action, then) = match put() {
                Some(chord) => (Some(chord), more),
                None => (more, None),
            };
            Outcome {
                editing: Editing {
                    selected: Selected::Beat { bar: bar + 1, beat: 1 },
                    typing: Typing::new(Entry::Chord, ""),
                },
                action,
                then,
            }
        }
        // Put, and on: Space or `;` to the next beat, Shift+Space or `:` to
        // the one before, Tab and Shift+Tab by the bar.
        (" " | ";" | ":" | "Tab" | crate::keys::BACK | crate::keys::BACK_A_BAR, Entry::Chord, Selected::Beat { bar, beat }) => {
            let to = match key {
                " " | ";" => pulse_from(page, bar, beat, true),
                ":" | crate::keys::BACK => pulse_from(page, bar, beat, false),
                "Tab" => Selected::Beat {
                    bar: bar_from(page, bar, 1),
                    beat: 1,
                },
                _ => Selected::Beat {
                    bar: bar_from(page, bar, -1),
                    beat: 1,
                },
            };
            let action = put();
            // At either end there is nowhere further: what was just put (or
            // taken out) is what is there.
            let typing = match &action {
                Some(ChartAction::SetChord { chord, .. }) if to == editing.selected => Some(Typing {
                    entry: Entry::Chord,
                    text: chord.clone(),
                    selected: true,
                }),
                Some(_) if to == editing.selected => Typing::new(Entry::Chord, ""),
                _ => Typing::chord_at(page, to),
            };
            Outcome {
                editing: Editing { selected: to, typing },
                action,
                then: None,
            }
        }
        // Another field has no place before it: Shift+Space is a space.
        (crate::keys::BACK, _, _) => keep(format!("{} ", if typed.selected { "" } else { &typed.text })),
        (crate::keys::BACK_A_BAR, _, _) => Outcome::view(editing.clone()),
        (crate::keys::SELECT_ALL, _, _) => Outcome::view(Editing {
            selected: editing.selected,
            typing: Some(Typing {
                selected: true,
                ..typed.clone()
            }),
        }),
        // One line is all these fields hold.
        (pasted, _, _) if pasted.starts_with(crate::keys::PASTED) => {
            let line = pasted[crate::keys::PASTED.len()..].trim().lines().next().unwrap_or_default();
            keep(format!("{}{line}", if typed.selected { "" } else { &typed.text }))
        }
        ("Backspace", _, _) if typed.selected => keep(String::new()),
        ("Backspace", _, _) => {
            let mut text = typed.text.clone();
            text.pop();
            keep(text)
        }
        (one, _, _) if one.chars().count() == 1 && typed.selected => keep(one.to_owned()),
        (one, _, _) if one.chars().count() == 1 => keep(format!("{}{one}", typed.text)),
        _ => Outcome::view(editing.clone()),
    }
}

/// The beat the band counts after (or before) `beat` of `bar`: a dotted
/// quarter on in 6/8, 9/8 and 12/8, a beat of the meter in any other.
fn pulse_from(page: &ChartPage, bar: u32, beat: u32, forward: bool) -> Selected {
    let (beats, unit) = page.bar(bar).map_or((4, 4), |bar| bar.meter);
    let pulse = if unit == 8 && beats > 3 && beats % 3 == 0 { 3 } else { 1 };
    let into = (beat.max(1) - 1) % pulse;
    let by = match (forward, into) {
        (true, _) => pulse - into,
        (false, 0) => pulse,
        (false, _) => into,
    };
    beat_from(page, bar, beat, if forward { by as i32 } else { -(by as i32) })
}

/// `ticks` into bar `bar`, as Session writes a position: `4.2.25`.
#[must_use]
pub fn position_at(page: &ChartPage, bar: u32, ticks: u32) -> String {
    let beat = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, chart::PageBar::beat_ticks);
    tempo_map::BarPosition::in_bar(page.counted(bar), ticks, beat).to_string()
}

/// Beat `beat` of bar `bar`, written as [`position_at`] does: `4.2.00`.
#[must_use]
pub fn on_beat(page: &ChartPage, bar: u32, beat: u32) -> String {
    tempo_map::BarPosition::in_bar(page.counted(bar), beat.saturating_sub(1), 1).to_string()
}

/// A position's bar, beat and hundredths, when `word` is one.
fn position_in(word: &str) -> Option<(&str, &str, &str)> {
    let mut parts = word.split('.');
    let found = (parts.next()?, parts.next()?, parts.next()?);
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let bar = found.0.strip_prefix('-').unwrap_or(found.0);
    (parts.next().is_none() && digits(bar) && digits(found.1) && found.2.len() == 2 && digits(found.2)).then_some(found)
}

/// Whether `word` begins with a position (`4.2.25`, `4.2.00–4.4.00`).
#[must_use]
pub fn is_position(word: &str) -> bool {
    word.split([',', '–', ' ']).next().is_some_and(|first| position_in(first).is_some())
}

/// `line` for a screen reader, its positions in words: `4.2.25` is
/// `bar 4, beat 2.25`.
#[must_use]
pub fn in_words(line: &str) -> String {
    line.split_inclusive([' ', ',', '–'])
        .map(|piece| {
            let word = piece.trim_end_matches([' ', ',', '–']);
            let after = &piece[word.len()..];
            position_in(word).map_or_else(
                || piece.to_owned(),
                |(bar, beat, hundredths)| {
                    let bar = if bar == "0" { "pickup".to_owned() } else { format!("bar {bar}") };
                    let through = hundredths.trim_end_matches('0');
                    let point = if through.is_empty() { "" } else { "." };
                    let after = if after == "–" { " to " } else { after };
                    format!("{bar}, beat {beat}{point}{through}{after}")
                },
            )
        })
        .collect()
}

/// The status line: where the selection is and what is being typed.
pub fn status(page: &ChartPage, editing: &Editing) -> String {
    let place = match editing.selected {
        Selected::Nothing => "Nothing selected".to_owned(),
        Selected::Bar(bar) => page.called(bar),
        Selected::Beat { bar, beat } => on_beat(page, bar, beat),
        Selected::Bars { from, to } => page.called_from_to(from, to, " to "),
        Selected::Section(n) => format!("Section {n}"),
    };
    match &editing.typing {
        Some(typed) => {
            let text = if typed.selected {
                format!("[{}]", typed.text)
            } else {
                typed.text.clone()
            };
            // Where in the bar the words start, if not on beat 1.
            let hint = match typed.entry {
                Entry::Words => " · `:2.5 ` first puts them on the and of 2, `2. ` in verse 2",
                Entry::Cue => " · `^` first puts it over the bar, `@drums ` makes it theirs, blank takes the bar's cues away",
                Entry::Frets => " · from the lowest string, `x` silent, `0` open; blank finds one again",
                _ => "",
            };
            format!("{place} · {}: {text}▏{hint}", typed.entry.name())
        }
        None => place,
    }
}

#[cfg(test)]
mod tests;
