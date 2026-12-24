//! The palette, as MuseScore's (`src/palette/`): palettes one under
//! another, each a header that opens and shuts over a grid of cells, a
//! search over them all at the top. A cell is an [`Action`] (pressed, it
//! runs it at the selection, as its key does) drawn as a glyph, a word or
//! a chord; its tooltip names it and its key.
//!
//! What's in it is [`sections`], a pure function of the chart's key;
//! [`matching`] is the search.

use app_frame::look::{DIM, FAINT, INK, PILL, RIM};
use dioxus::prelude::*;
use keyflow_lang::edit::InputState;
use notation_view::gesture::Selected;

use chart::{Articulation, BarMark, Navigation, Push, Swell};

use crate::actions::{Action, InputMode, Mark, NOTE_VALUES, SectionKind};
use crate::parts::{ACCENT, Glyph};
use crate::state::Keyflow;
use crate::theory::{Key, shown};

/// How a cell is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Face {
    /// A music glyph (a note value, the dot, the tie, the rest).
    Glyph(Glyph),
    /// A symbol or a word (`♭`, `3`, `Again`).
    Text(String),
    /// A chord of the key: its name over its numeral.
    Chord { name: String, numeral: &'static str },
}

/// One cell: the action it runs, how it's drawn, what its tooltip says.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub action: Action,
    pub face: Face,
    pub name: String,
}

/// One palette: its header and its cells, each `width` px wide at least.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub width: u32,
    pub cells: Vec<Cell>,
}

fn cell(action: Action, face: Face) -> Cell {
    Cell { name: action.label(), action, face }
}

fn text(action: Action, words: &str) -> Cell {
    cell(action, Face::Text(words.to_owned()))
}

fn marks(marks: impl IntoIterator<Item = Mark>, tempo: u32) -> Vec<Cell> {
    marks.into_iter().map(|mark| text(Action::Mark(mark), &mark.face(tempo))).collect()
}

/// The palettes for a chart in `key` (none: no chords-in-the-key cells;
/// `numbers`: its chords written as degrees), its tempo change at
/// `tempo`, the library's `snippets` by name.
#[must_use]
pub fn sections(key: Option<Key>, numbers: bool, tempo: u32, snippets: &[String]) -> Vec<Section> {
    let all = Mark::all();
    let of = |keep: fn(&Mark) -> bool| marks(all.iter().copied().filter(keep), tempo);
    let mut chords: Vec<Cell> = key
        .map(|key| if numbers { key.numbered() } else { key.chords() })
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(n, (name, numeral))| Cell {
            name: format!("{} ({numeral})", shown(&name)),
            action: Action::Degree(u8::try_from(n + 1).expect("seven degrees")),
            face: Face::Chord { name: shown(&name), numeral },
        })
        .collect();
    chords.push(text(Action::TypeChord, "Other…"));
    let mut rhythm: Vec<Cell> = NOTE_VALUES.iter().map(|&value| cell(Action::Note(value), Face::Glyph(Glyph::Note(value)))).collect();
    rhythm.extend([
        cell(Action::Dot, Face::Glyph(Glyph::Dot)),
        cell(Action::Tie, Face::Glyph(Glyph::Tie)),
        cell(Action::Rest, Face::Glyph(Glyph::Rest)),
        text(Action::SilentSpace, "s"),
        text(Action::Triplet, "3"),
        text(Action::Push(Push::Eighth), "'"),
        text(Action::Push(Push::Sixteenth), "''"),
        text(Action::Push(Push::LateEighth), "Pull"),
        text(Action::Push(Push::LateSixteenth), "Pull''"),
        text(Action::Articulate(Articulation::Accent), ">"),
        text(Action::Articulate(Articulation::Staccato), "·"),
        text(Action::Articulate(Articulation::Marcato), "^"),
        cell(Action::Articulate(Articulation::Fermata), Face::Glyph(Glyph::Fermata)),
        text(Action::Articulate(Articulation::Stop), "Stop"),
        text(Action::Input(InputMode::Note), "Notes"),
    ]);
    let hairpins = [Swell::Crescendo, Swell::Diminuendo].map(|swell| cell(Action::Mark(Mark::Hairpin(swell)), Face::Glyph(Glyph::Hairpin(swell))));
    vec![
        Section { id: "chords", title: "Chords in the key", width: 56, cells: chords },
        Section { id: "rhythm", title: "Rhythm", width: 34, cells: rhythm },
        Section {
            id: "accidentals",
            title: "Accidentals",
            width: 34,
            cells: vec![text(Action::Accidental(-1), "♭"), text(Action::Accidental(0), "♮"), text(Action::Accidental(1), "♯")],
        },
        Section { id: "sections", title: "Sections", width: 44, cells: SectionKind::ALL.iter().map(|kind| text(Action::AddSection(*kind), kind.face())).collect() },
        Section {
            id: "bars",
            title: "Bars and sections",
            width: 84,
            cells: vec![
                text(Action::AddBar, "Add a bar"),
                text(Action::RemoveBar, "Remove bar"),
                text(Action::RenameSection, "Name section"),
                text(Action::KeyChange, "Key change"),
                text(Action::Transpose(1), "Transpose ↑"),
                text(Action::Transpose(-1), "Transpose ↓"),
                text(Action::CopyBars, "Copy bars"),
                text(Action::PasteBars, "Paste bars"),
                text(Action::LongRest, "Long rest"),
            ],
        },
        Section {
            id: "structure",
            title: "Song structure",
            width: 84,
            cells: vec![
                text(Action::SectionAgain, "Again"),
                text(Action::UnlinkSection, "Unlink"),
                text(Action::SectionEarlier, "Earlier"),
                text(Action::SectionLater, "Later"),
                text(Action::RemoveSection, "Take out"),
            ],
        },
        Section { id: "dynamics", title: "Dynamics", width: 34, cells: of(|m| matches!(m, Mark::Dynamic(_))).into_iter().chain(hairpins).collect() },
        Section { id: "repeats", title: "Repeats and jumps", width: 52, cells: of(|m| matches!(m, Mark::RepeatStart | Mark::RepeatEnd(_) | Mark::Ending(_))) },
        Section {
            id: "signs",
            title: "Road signs",
            width: 84,
            cells: of(|m| matches!(m, Mark::Sign(Navigation::Segno | Navigation::Coda | Navigation::ToCoda | Navigation::Fine)))
                .into_iter()
                .chain(of(|m| matches!(m, Mark::Sign(sign) if !matches!(sign, Navigation::Segno | Navigation::Coda | Navigation::ToCoda | Navigation::Fine))))
                .collect(),
        },
        Section { id: "tempo", title: "Tempo and meter", width: 44, cells: of(|m| matches!(m, Mark::Tempo | Mark::Meter(..))) },
        Section { id: "one-bar", title: "Meter, this bar only", width: 44, cells: of(|m| matches!(m, Mark::OneBar(..))) },
        Section { id: "layout", title: "Layout", width: 84, cells: of(|m| matches!(m, Mark::Break(_))) },
        Section { id: "text", title: "Text", width: 84, cells: vec![text(Action::Words, "Words"), text(Action::Cue, "Cue")] },
        Section {
            id: "snippets",
            title: "Snippets",
            width: 120,
            cells: snippets
                .iter()
                .take(9)
                .enumerate()
                .map(|(n, name)| Cell {
                    action: Action::InsertSnippet(u8::try_from(n + 1).expect("nine at most")),
                    face: Face::Text(name.clone()),
                    name: format!("{name}, at the selection"),
                })
                .chain([text(Action::SaveSnippet, "Keep bars…")])
                .collect(),
        },
    ]
}

/// The palettes with only the cells `query` finds (by name, the action's
/// label, its id or its key, any case); a palette with none left goes. An
/// empty query finds everything.
#[must_use]
pub fn matching(sections: Vec<Section>, query: &str) -> Vec<Section> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return sections;
    }
    let found = |cell: &Cell| {
        [cell.name.clone(), cell.action.label(), cell.action.id(), cell.action.key().to_owned(), cell.action.web_key().unwrap_or_default().to_owned()]
            .iter()
            .any(|said| said.to_lowercase().contains(&query))
    };
    sections
        .into_iter()
        .filter_map(|mut section| {
            section.cells.retain(found);
            (!section.cells.is_empty()).then_some(section)
        })
        .collect()
}

/// Whether `action` works on what's selected (dimmed with nothing
/// selected): what it writes goes at the selection. The note values,
/// dot, triplet, accidentals and the input mode set how the next note goes
/// in, selected or not.
#[must_use]
pub fn needs_selection(action: Action) -> bool {
    match action {
        Action::Degree(_)
        | Action::TypeChord
        | Action::Push(_)
        | Action::Tie
        | Action::Rest
        | Action::SilentSpace
        | Action::KeyChange
        | Action::Words
        | Action::Cue
        | Action::Articulate(_)
        | Action::CopyBars
        | Action::PasteBars
        | Action::LongRest
        | Action::AddBar
        | Action::RemoveBar
        | Action::RenameSection
        | Action::SectionAgain
        | Action::RemoveSection
        | Action::SectionEarlier
        | Action::SectionLater
        | Action::UnlinkSection
        | Action::Mark(_)
        | Action::SaveSnippet
        | Action::InsertSnippet(_) => true,
        Action::Space(_)
        | Action::Input(_)
        | Action::Leave
        | Action::Note(_)
        | Action::Dot
        | Action::Triplet
        | Action::Accidental(_)
        | Action::Palette
        | Action::NewChart
        | Action::Print
        | Action::SaveFile
        | Action::CopyChart
        | Action::Transpose(_)
        | Action::AddSection(_)
        | Action::Undo
        | Action::Redo
        | Action::TextPanel
        | Action::Inspector
        | Action::CloseSheet
        | Action::ChartOnly
        | Action::PreviousSection
        | Action::NextSection
        | Action::Hints
        | Action::Mix(_)
        | Action::Help
        | Action::Play
        | Action::Stop => false,
    }
}

/// Bar `bar`'s marks with beat `beat` selected: of its dynamics, that
/// beat's.
#[must_use]
pub fn marks_on(text: &str, bar: u32, beat: u32) -> Vec<BarMark> {
    let mut marks = chart_editing::bar_marks(text, bar);
    marks.retain(|mark| !matches!(mark, BarMark::Dynamic { beat: on, .. } if u32::from(*on) != beat));
    marks
}

/// Whether `action`'s cell is lit: the next note's choices while notes are
/// being entered, as the toolbar lights them; a mark the selected bar has
/// (`marks`).
#[must_use]
pub fn lit(action: Action, input: &InputState, marks: &[BarMark]) -> bool {
    let entering = input.mode.is_input();
    match action {
        Action::Mark(mark) => mark.on(marks),
        Action::Input(mode) => input.mode == mode.mode(),
        Action::Note(value) => entering && input.duration.value == value,
        Action::Dot => entering && input.duration.dots > 0,
        Action::Rest => entering && input.rest,
        Action::Triplet => entering && input.duration.triplet,
        Action::Accidental(by) => entering && input.accidental == Some(by),
        _ => false,
    }
}

/// The tooltip: the cell's name and its key, when it has one.
#[must_use]
pub fn tooltip(cell: &Cell) -> String {
    match cell.action.key_here() {
        "palette" | "" => cell.name.clone(),
        key => format!("{} ({key})", cell.name),
    }
}

/// The palette panel: where the selection is, the search, then every
/// palette, each opened or shut by its header.
#[component]
pub fn Palette() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.last_page.read().clone();
    let state = keyflow.page.read().clone();
    let mut query = use_signal(String::new);
    let mut shut = use_signal(Vec::<&'static str>::new);
    let key = page.key.as_deref().and_then(Key::read);
    let searching = !query().trim().is_empty();
    let mut tempo = keyflow.tempo_mark;
    let mut section_bars = keyflow.section_bars;
    let snippets: Vec<String> = keyflow.snippets().into_iter().map(|entry| entry.title).collect();
    let numbers = page.in_numbers();
    let (minimum, gap) = if keyflow.phone() { (crate::arrangement::TOUCH as u32 + 4, 6) } else { (0, 3) };
    let (search_h, search_font, header_pad) = if keyflow.phone() { (crate::arrangement::TOUCH, 16, 12) } else { (26.0, 12, 4) };
    let shown_sections = matching(sections(key, numbers, tempo(), &snippets), &query());
    let nothing = matches!(state.selected, Selected::Nothing);
    // The selected bar's marks, lit: the first bar of a range, the
    // dynamic on the selected beat.
    let marked = match state.selected {
        Selected::Beat { bar, beat } => marks_on(&keyflow.chart.read().text, bar, beat),
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => marks_on(&keyflow.chart.read().text, bar, 1),
        Selected::Section(_) | Selected::Nothing => Vec::new(),
    };
    let at = match state.selected {
        Selected::Beat { bar, beat } => format!("Bar {bar}, beat {beat}"),
        Selected::Bar(bar) => format!("Bar {bar}"),
        Selected::Bars { from, to } => format!("Bars {from}–{to}"),
        Selected::Section(n) => format!("Section {n}"),
        Selected::Nothing => "Press a beat to insert there".into(),
    };
    rsx! {
        div { "data-panel": "palette", style: "flex:1 1 0; min-height:0; overflow:auto; padding:8px 8px 12px; color:{INK};",
            div { style: "display:flex; align-items:center; gap:6px; margin-bottom:6px;",
                input {
                    "data-palette-search": "",
                    r#type: "text",
                    placeholder: "Search palettes",
                    value: "{query}",
                    style: "flex:1 1 0; min-width:0; height:{search_h}px; box-sizing:border-box; padding:0 8px; border-radius:6px; border:1px solid {RIM}; background:{PILL}; color:{INK}; font-size:{search_font}px;",
                    oninput: move |event| query.set(event.value()),
                    // The field's keys are its own, never the window's.
                    onkeydown: move |event| {
                        event.stop_propagation();
                        if event.key().to_string() == "Escape" {
                            query.set(String::new());
                        }
                    },
                }
            }
            div { style: "font-size:11px; color:{DIM}; margin:0 2px 4px;", "{at}" }
            if shown_sections.is_empty() {
                div { style: "padding:12px 2px; font-size:12px; color:{FAINT};", "Nothing in the palettes says “{query}”" }
            }
            for section in shown_sections {
                {
                    let open = searching || !shut().contains(&section.id);
                    let id = section.id;
                    rsx! {
                        div { key: "{id}", "data-palette-section": "{id}", "data-open": "{open}", style: "margin-top:6px;",
                            div {
                                style: "display:flex; align-items:center; gap:6px; padding:{header_pad}px 2px; cursor:pointer; font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT};",
                                onclick: move |_| {
                                    let mut now = shut.write();
                                    match now.iter().position(|had| *had == id) {
                                        Some(at) => { now.remove(at); }
                                        None => now.push(id),
                                    }
                                },
                                svg { width: "10", height: "10", view_box: "0 0 10 10", style: "flex:none; width:10px; height:10px;",
                                    path { d: if open { "M2 3.5l3 3 3-3" } else { "M3.5 2l3 3-3 3" }, fill: "none", stroke: FAINT, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                                }
                                "{section.title}"
                            }
                            if open && id == "tempo" {
                                div { style: "display:flex; align-items:center; gap:6px; margin:0 2px 4px; font-size:12px; color:{DIM};",
                                    "Tempo change at ♩ ="
                                    input {
                                        "data-palette-tempo": "",
                                        r#type: "text",
                                        value: "{tempo}",
                                        style: "width:52px; height:24px; box-sizing:border-box; padding:0 6px; border-radius:6px; border:1px solid {RIM}; background:{PILL}; color:{INK}; font-size:12px;",
                                        oninput: move |event| {
                                            if let Ok(bpm) = event.value().trim().parse::<u32>() {
                                                tempo.set(bpm.clamp(10, 999));
                                            }
                                        },
                                        // Its keys are its own; Enter marks the bar.
                                        onkeydown: move |event| {
                                            event.stop_propagation();
                                            if event.key().to_string() == "Enter" {
                                                keyflow.run(Action::Mark(Mark::Tempo));
                                            }
                                        },
                                    }
                                }
                            }
                            if open && id == "sections" {
                                div { style: "display:flex; align-items:center; gap:6px; margin:0 2px 4px; font-size:12px; color:{DIM};",
                                    "A new section of"
                                    input {
                                        "data-palette-section-bars": "",
                                        r#type: "text",
                                        value: "{section_bars}",
                                        style: "width:40px; height:24px; box-sizing:border-box; padding:0 6px; border-radius:6px; border:1px solid {RIM}; background:{PILL}; color:{INK}; font-size:12px;",
                                        oninput: move |event| {
                                            if let Ok(bars) = event.value().trim().parse::<u32>() {
                                                section_bars.set(bars.clamp(1, 64));
                                            }
                                        },
                                        // Its keys are its own.
                                        onkeydown: move |event| event.stop_propagation(),
                                    }
                                    "bars"
                                }
                            }
                            if open {
                                div { style: "display:grid; grid-template-columns:repeat(auto-fill, minmax({section.width.max(minimum)}px, 1fr)); gap:{gap}px;",
                                    for each in section.cells {
                                        CellFace { key: "{each.action.id()}", lit: lit(each.action, &state.input, &marked), dimmed: nothing && needs_selection(each.action), cell: each }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A cell drawn and pressed.
#[component]
fn CellFace(cell: Cell, lit: bool, dimmed: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let action = cell.action;
    let (bg, ink, rim) = if lit { (ACCENT, "#ffffff", ACCENT) } else { (PILL, INK, RIM) };
    let opacity = if dimmed { "0.45" } else { "1" };
    let title = if dimmed { format!("{} — select a beat first", tooltip(&cell)) } else { tooltip(&cell) };
    // A thumb's height on a phone.
    let height = if keyflow.phone() { crate::arrangement::TOUCH + 4.0 } else { 34.0 };
    rsx! {
        div {
            "data-palette": "{action.id()}",
            "data-lit": "{lit}",
            title: "{title}",
            style: "height:{height}px; box-sizing:border-box; display:flex; flex-direction:column; align-items:center; justify-content:center; padding:0 4px; \
                    border-radius:6px; border:1px solid {rim}; background:{bg}; color:{ink}; opacity:{opacity}; cursor:pointer; white-space:nowrap; overflow:hidden;",
            onclick: move |_| keyflow.run(action),
            match &cell.face {
                Face::Glyph(glyph) => glyph.drawn(ink),
                Face::Text(words) => rsx! { span { style: "font-size:13px; font-weight:600;", "{words}" } },
                Face::Chord { name, numeral } => rsx! {
                    span { style: "font-size:14px; line-height:15px; font-weight:700;", "{name}" }
                    span { style: "font-size:9px; line-height:10px; color:{DIM};", "{numeral}" }
                },
            }
        }
    }
}
