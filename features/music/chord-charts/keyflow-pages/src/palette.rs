//! The palette, as MuseScore's (`src/palette/`): palettes one under
//! another, each a header that opens and shuts over a grid of cells, a
//! search over them all at the top. A cell is an [`Action`] (pressed, it
//! runs it at the selection, as its key does) drawn as a glyph, a word or
//! a chord; its tooltip names it and its key.
//!
//! What's in it is [`sections`], a pure function of the chart's key;
//! [`matching`] is the search.

use app_frame::look::{DIM, FAINT, INK, PILL, RIM};
use app_frame::song::NoteValue;
use dioxus::prelude::*;
use notation_view::PageState;
use notation_view::gesture::{Selected, in_words, on_beat, position_at};

use chart::{Articulation, BarMark, Navigation, NoteMark, Push, Swell};

use crate::actions::{Action, InputMode, Mark, NOTE_VALUES, SectionKind};
use crate::parts::{ACCENT, Glyph};
use crate::shapes::Slide;
use crate::state::Keyflow;
use crate::theory::{Key, shown};

/// How a cell is drawn.
#[derive(Debug, Clone, PartialEq)]
pub enum Face {
    /// A music glyph (a note value, the dot, the tie, the rest).
    Glyph(Glyph),
    /// An action no music sign says (add a bar, copy, earlier): a line
    /// drawing's path, on a 24 by 24 square.
    Icon(&'static str),
    /// A symbol or a word (`♭`, `3`, `D.S.`).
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

/// One palette: its header and its cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub cells: Vec<Cell>,
}

fn cell(action: Action, face: Face) -> Cell {
    Cell {
        name: action.label(),
        action,
        face,
    }
}

fn text(action: Action, words: &str) -> Cell {
    cell(action, Face::Text(words.to_owned()))
}

fn icon(action: Action, path: &'static str) -> Cell {
    cell(action, Face::Icon(path))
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
            face: Face::Chord {
                name: shown(&name),
                numeral,
            },
        })
        .collect();
    chords.push(text(Action::TypeChord, "…"));
    let mut rhythm: Vec<Cell> = NOTE_VALUES
        .iter()
        .map(|&value| cell(Action::Note(value), Face::Glyph(Glyph::Note(value))))
        .collect();
    rhythm.extend([
        cell(Action::Dot, Face::Glyph(Glyph::Dot)),
        cell(Action::Tie, Face::Glyph(Glyph::Tie)),
        cell(Action::Slur, Face::Glyph(Glyph::Slur)),
        cell(Action::Beam, Face::Glyph(Glyph::Beam)),
        cell(Action::Rest, Face::Glyph(Glyph::Rest)),
        text(Action::SilentSpace, "s"),
        text(Action::Push(Push::Eighth), "'"),
        text(Action::Push(Push::Sixteenth), "''"),
        text(Action::Push(Push::LateEighth), "Pull"),
        text(Action::Push(Push::LateSixteenth), "Pull''"),
        text(Action::Articulate(Articulation::Accent), ">"),
        text(Action::Articulate(Articulation::Staccato), "·"),
        text(Action::Articulate(Articulation::Marcato), "^"),
        text(Action::Tenuto, "–"),
        text(Action::NoteMark(NoteMark::Staccatissimo), "▾"),
        text(Action::NoteMark(NoteMark::Fall), "Fall"),
        cell(Action::Articulate(Articulation::Fermata), Face::Glyph(Glyph::Fermata)),
        text(Action::Articulate(Articulation::Stop), "Stop"),
        text(Action::NoteMark(NoteMark::Cross), "×"),
        text(Action::NoteMark(NoteMark::Ghost), "( )"),
        text(Action::NoteMark(NoteMark::Tremolo), "///"),
        text(Action::NoteMark(NoteMark::Flam), "Flam"),
        text(Action::NoteMark(NoteMark::Drag), "Drag"),
        text(Action::NoteMark(NoteMark::LetRing), "l.v."),
        text(Action::GraceNote, "Grace"),
        icon(Action::Input(InputMode::Note), "M5 19l1-4L16 5l3 3L9 18z"),
        icon(Action::HearNotes, "M4 9v6h4l5 4V5L8 9zM16 9a4 4 0 0 1 0 6M18.5 6.5a8 8 0 0 1 0 11"),
    ]);
    let tuplets = (2..=9).map(|notes| text(Action::Tuplet(notes), &notes.to_string())).collect();
    let hairpins =
        [Swell::Crescendo, Swell::Diminuendo].map(|swell| cell(Action::Mark(Mark::Hairpin(swell)), Face::Glyph(Glyph::Hairpin(swell))));
    vec![
        Section { id: "chords", title: "Chords in the key", cells: chords },
        Section { id: "rhythm", title: "Rhythm", cells: rhythm },
        Section { id: "tuplets", title: "Tuplets", cells: tuplets },
        Section {
            id: "accidentals",
            title: "Accidentals",

            cells: vec![text(Action::Accidental(-1), "♭"), text(Action::Accidental(0), "♮"), text(Action::Accidental(1), "♯")],
        },
        Section { id: "sections", title: "Sections", cells: SectionKind::ALL.iter().map(|kind| text(Action::AddSection(*kind), kind.face())).collect() },
        Section {
            id: "bars",
            title: "Bars and sections",

            cells: vec![
                icon(Action::AddBar, "M4 5v14M20 5v14M12 8v8M8 12h8"),
                icon(Action::AddBarBefore, "M20 5v14M9 8v8M5 12h8M16 5v14"),
                icon(Action::RemoveBar, "M4 5v14M20 5v14M8 12h8"),
                icon(Action::RenameSection, "M4 5h16v14H4zM9 16l3-8 3 8M10 13.5h4"),
                text(Action::KeyChange, "♯♭"),
                icon(Action::TransposeTo, "M4 8h13M13 4l4 4-4 4M20 16H7M11 12l-4 4 4 4"),
                icon(Action::Transpose(1), "M12 19V5M6 11l6-6 6 6"),
                icon(Action::Transpose(-1), "M12 5v14M6 13l6 6 6-6"),
                icon(Action::CopyBars, "M9 9h11v11H9zM15 9V4H4v11h5"),
                icon(Action::CopyChords, "M9 9h11v11H9zM15 9V4H4v11h5M16.5 12.8a2.2 2.2 0 1 0 0 3.4"),
                icon(Action::CutNotes, "M6 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM20 4 8.1 15.9M14.5 14.5 20 20M8.1 8.1 12 12"),
                icon(Action::PasteBars, "M8 5H5v15h14V5h-3M8 3h8v4H8zM9 12h6M9 16h6"),
                icon(Action::PasteAsNewBars, "M8 5H5v15h14V5h-3M8 3h8v4H8zM12 10v7M8.5 13.5h7"),
                icon(Action::LongRest, "M4 7v10M20 7v10M4 11h16v2H4z"),
            ],
        },
        Section {
            id: "structure",
            title: "Song structure",

            cells: vec![
                icon(Action::SectionAgain, "M4 11V9a3 3 0 0 1 3-3h12M16 3l3 3-3 3M20 13v2a3 3 0 0 1-3 3H5M8 21l-3-3 3-3"),
                icon(Action::UnlinkSection, "M10 8H7a4 4 0 0 0 0 8h3M14 8h3a4 4 0 0 1 0 8h-3M12 3v3M12 18v3"),
                icon(Action::SectionEarlier, "M19 12H5M11 6l-6 6 6 6"),
                icon(Action::SectionLater, "M5 12h14M13 6l6 6-6 6"),
                icon(Action::RemoveSection, "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13"),
            ],
        },
        Section {
            id: "clef",
            title: "Clef, this section",

            cells: (0_u8..)
                .zip(["Bass", "Treble", "Alto", "Tenor", "Perc."])
                .map(|(place, name)| text(Action::Clef(place), name))
                .collect(),
        },
        Section { id: "dynamics", title: "Dynamics", cells: of(|m| matches!(m, Mark::Dynamic(_))).into_iter().chain(hairpins).collect() },
        Section { id: "repeats", title: "Repeats and jumps", cells: of(|m| matches!(m, Mark::RepeatBar | Mark::RepeatBars(_) | Mark::RepeatStart | Mark::RepeatEnd(_) | Mark::Ending(_))) },
        Section {
            id: "signs",
            title: "Road signs",

            cells: of(|m| matches!(m, Mark::Sign(Navigation::Segno | Navigation::Coda | Navigation::ToCoda | Navigation::Fine)))
                .into_iter()
                .chain(of(|m| matches!(m, Mark::Sign(sign) if !matches!(sign, Navigation::Segno | Navigation::Coda | Navigation::ToCoda | Navigation::Fine))))
                .collect(),
        },
        Section { id: "tempo", title: "Tempo and meter", cells: of(|m| matches!(m, Mark::Tempo | Mark::Feel(_) | Mark::Gradual(_) | Mark::ATempo | Mark::Meter(..))) },
        Section { id: "one-bar", title: "Meter, this bar only", cells: of(|m| matches!(m, Mark::OneBar(..))) },
        Section {
            id: "pickup",
            title: "Pickup bar (not counted)",
            cells: crate::actions::PICKUPS
                .map(|(over, under)| text(Action::Pickup(over, under), &if over == 0 { "None".to_owned() } else { format!("{over}/{under}") }))
                .into(),
        },
        Section { id: "layout", title: "Layout", cells: of(|m| matches!(m, Mark::Barline(_) | Mark::Break(_))) },
        Section { id: "text", title: "Text", cells: vec![text(Action::Words, "Words"), text(Action::Cue, "Cue"), text(Action::Dynamic, "Dynamic"), text(Action::Frets, "Frets")] },
        Section {
            id: "snippets",
            title: "Snippets",

            cells: snippets
                .iter()
                .take(9)
                .enumerate()
                .map(|(n, name)| Cell {
                    action: Action::InsertSnippet(u8::try_from(n + 1).expect("nine at most")),
                    face: Face::Text(name.clone()),
                    name: format!("{name}, at the selection"),
                })
                .chain([icon(Action::SaveSnippet, "M12 5v14M5 12h14")])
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
        [
            cell.name.clone(),
            cell.action.label(),
            cell.action.id(),
            cell.action.key().to_owned(),
            cell.action.web_key().unwrap_or_default().to_owned(),
        ]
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
/// selected): what it writes goes at the selection. What the note values,
/// dot, tuplets and accidentals need depends on the mode ([`needs_first`]).
#[must_use]
pub fn needs_selection(action: Action) -> bool {
    match action {
        Action::Degree(_)
        | Action::TypeChord
        | Action::Push(_)
        | Action::Tie
        | Action::Slur
        | Action::Beam
        | Action::Tenuto
        | Action::NoteMark(_)
        | Action::GraceNote
        | Action::Rest
        | Action::SilentSpace
        | Action::KeyChange
        | Action::Words
        | Action::Cue
        | Action::Frets
        | Action::Dynamic
        | Action::Articulate(_)
        | Action::CopyBars
        | Action::CopyChords
        | Action::CutNotes
        | Action::PasteBars
        | Action::PasteAsNewBars
        | Action::LongRest
        | Action::AddBar
        | Action::AddBarBefore
        | Action::RemoveBar
        | Action::RenameSection
        | Action::SectionAgain
        | Action::RemoveSection
        | Action::SectionEarlier
        | Action::SectionLater
        | Action::UnlinkSection
        | Action::Clef(_)
        | Action::Mark(_)
        | Action::SaveSnippet
        | Action::InsertSnippet(_) => true,
        Action::Space(_)
        | Action::Input(_)
        | Action::Leave
        | Action::Note(_)
        | Action::Dot
        | Action::Tuplet(_)
        | Action::Accidental(_)
        | Action::Palette
        | Action::NewChart
        | Action::ChartSetup
        | Action::Print
        | Action::PrintParts
        | Action::ShowLyrics
        | Action::ShowCues
        | Action::SaveFile
        | Action::SaveAs(_)
        | Action::ShowFor(_)
        | Action::CopyChart
        | Action::CloseTab
        | Action::NextTab
        | Action::PreviousTab
        | Action::NextSong
        | Action::PreviousSong
        | Action::Transpose(_)
        | Action::Pickup(..)
        | Action::TransposeTo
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
        | Action::GoTo
        | Action::HearNotes
        | Action::Mix(_)
        | Action::Speed(_)
        | Action::Loop
        | Action::Click
        | Action::Plays
        | Action::Annotate
        | Action::Help
        | Action::Play
        | Action::Repeat
        | Action::Stop => false,
    }
}

/// What to do before `action` can act on what `page` has selected (its cell
/// dimmed, its tooltip saying so), None when it can now.
#[must_use]
pub fn needs_first(action: Action, page: &PageState) -> Option<&'static str> {
    let nothing = matches!(page.selected, Selected::Nothing);
    let input = page.input.mode.is_input();
    let on_beat = matches!(page.selected, Selected::Beat { .. });
    // A bar's rests aren't notes; one selected by itself is changed as they are.
    let notes = page.notes.is_some_and(|notes| !notes.rests || on_beat);
    match action {
        Action::Slur | Action::Tenuto | Action::NoteMark(_) | Action::GraceNote if input => {
            Some("leave note input (Esc) and select the notes first")
        }
        Action::Articulate(Articulation::Stop) if input => Some("leave note input (Esc) and select the chord's beat first"),
        Action::Articulate(Articulation::Stop) if notes && on_beat => Some("select the beat of a chord first"),
        Action::SilentSpace if !input => Some("press N for note input first"),
        // The dot on a chord's beat is a kick of that length.
        Action::Dot if on_beat => None,
        Action::Tie
        | Action::Slur
        | Action::Dot
        | Action::Rest
        | Action::Tenuto
        | Action::NoteMark(_)
        | Action::GraceNote
        | Action::Tuplet(_)
        | Action::Accidental(_)
            if !input && !notes =>
        {
            Some("select a note first")
        }
        _ => (nothing && needs_selection(action)).then_some("select a beat first"),
    }
}

/// Where the next thing pressed goes: the input's cursor in note input,
/// else what's selected.
#[must_use]
pub fn place(state: &PageState, page: &chart::ChartPage) -> String {
    if state.input.mode.is_input() {
        let at = state.input.cursor;
        let bar = u32::try_from(at.bar).unwrap_or(u32::MAX).saturating_add(1);
        let beat = page.bar(bar).map_or(chart::TICKS_PER_WHOLE / 4, chart::PageBar::beat_ticks).max(1);
        // Past its last beat, the chart's last bar full: where the next begins.
        let full = page.bar(bar).is_some_and(|bar| at.tick / beat >= bar.beats());
        return if full {
            position_at(page, bar + 1, 0)
        } else {
            position_at(page, bar, at.tick)
        };
    }
    let over = state
        .notes
        .filter(|_| matches!(state.selected, Selected::Beat { .. }))
        .map(|notes| notes.over);
    match state.selected {
        _ if let Some([(from, _), (to, _)]) = over.filter(|[from, to]| from.0 != to.0) => page.called_from_to(from, to, "–"),
        _ if let Some([(bar, from), (_, to)]) = over.filter(|[from, to]| from != to) => {
            format!("{}–{}", on_beat(page, bar, u32::from(from)), on_beat(page, bar, u32::from(to)))
        }
        Selected::Beat { bar, beat } => on_beat(page, bar, beat),
        Selected::Bar(bar) => page.called(bar),
        Selected::Bars { from, to } => page.called_from_to(from, to, "–"),
        Selected::Section(n) => format!("Section {n}"),
        Selected::Nothing => "Press a beat to insert there".into(),
    }
}

/// The marks of what is selected, lit: those of the first bar of a range,
/// the dynamic on the selected beat, or where the notes selected start.
pub(crate) fn marks_selected(text: &str, page: &PageState) -> Vec<BarMark> {
    let notes = page.notes.filter(|_| matches!(page.selected, Selected::Beat { .. }));
    match page.selected {
        _ if let Some(notes) = notes => marks_on(text, notes.over[0].0, u32::from(notes.over[0].1)),
        Selected::Beat { bar, beat } => marks_on(text, bar, beat),
        Selected::Bar(bar) | Selected::Bars { from: bar, .. } => marks_on(text, bar, 1),
        Selected::Section(_) | Selected::Nothing => Vec::new(),
    }
}

/// Bar `bar`'s marks with beat `beat` selected: of its dynamics and
/// hairpins, those from that beat.
#[must_use]
pub fn marks_on(text: &str, bar: u32, beat: u32) -> Vec<BarMark> {
    let mut marks = chart_editing::bar_marks(text, bar);
    marks.retain(|mark| !matches!(mark, BarMark::Dynamic { beat: on, .. } | BarMark::Hairpin { beat: on, .. } | BarMark::Gradual { beat: on, .. } | BarMark::ATempo { beat: on } if u32::from(*on) != beat));
    marks
}

/// Whether `action`'s button is lit, in the palette and the toolbar: what
/// the notes selected have in common, the next note's choices while notes
/// are being entered, a mark the selected bar has (`marks`).
#[must_use]
pub fn lit(action: Action, page: &PageState, marks: &[BarMark]) -> bool {
    let input = &page.input;
    match action {
        Action::Mark(mark) => return mark.on(marks),
        Action::Input(mode) => return input.mode == mode.mode() && input.by_degree.is_some() == (mode == InputMode::Degrees),
        _ => {}
    }
    if input.mode.is_input() {
        return match action {
            Action::Note(value) => input.duration.value == value,
            Action::Dot => input.duration.dots > 0,
            Action::Rest => input.rest,
            Action::Tuplet(n) => input.duration.tuplet.is_some_and(|ratio| ratio.numerator == n),
            Action::Accidental(by) => input.accidental == Some(by),
            _ => false,
        };
    }
    page.notes.is_some_and(|notes| match action {
        Action::Note(value) => notes.value == Some(value),
        Action::Dot => notes.dotted,
        Action::Rest => notes.rests,
        Action::Tuplet(n) => notes.tuplet.is_some_and(|ratio| ratio.numerator == n),
        Action::Tie => notes.tied,
        Action::Slur => notes.slurred,
        Action::Beam => notes.beamed,
        Action::Tenuto => notes.marked("tenuto"),
        Action::NoteMark(NoteMark::Cross) => notes.marked("cross"),
        Action::NoteMark(NoteMark::Ghost) => notes.marked("ghost"),
        Action::NoteMark(NoteMark::Staccatissimo) => notes.marked("staccatissimo"),
        Action::NoteMark(NoteMark::Fall) => notes.marked("fall"),
        Action::NoteMark(NoteMark::Flam) => notes.marked("flam"),
        Action::NoteMark(NoteMark::Drag) => notes.marked("drag"),
        Action::NoteMark(NoteMark::LetRing) => notes.marked("let-ring"),
        Action::GraceNote => notes.marked("grace"),
        Action::NoteMark(NoteMark::Tremolo) => ["tremolo1", "tremolo2", "tremolo3"].iter().any(|mark| notes.marked(mark)),
        Action::Articulate(articulation) => notation_view::picks::mark_name(articulation).is_some_and(|name| notes.marked(name)),
        Action::Accidental(by) => notes.accidental == Some(by),
        _ => false,
    })
}

/// `cell` as it is with what `page` has selected: with notes picked, the
/// bar's Remove takes them out and closes up.
#[must_use]
pub fn named_for(cell: Cell, page: &PageState) -> Cell {
    let noted = page.notes.is_some() && !page.input.mode.is_input() && matches!(page.selected, Selected::Beat { .. });
    if cell.action == Action::RemoveBar && noted {
        return Cell {
            name: "Delete and close up".into(),
            ..cell
        };
    }
    cell
}

/// The tooltip: the cell's name and its key, when it has one.
#[must_use]
pub fn tooltip(cell: &Cell) -> String {
    cell.action.tip(&cell.name)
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
    // Every cell of every palette is this square, or a little over: the
    // columns share what's left of the panel's width evenly.
    let (side, gap) = if keyflow.phone() {
        (crate::arrangement::TOUCH as u32, 6)
    } else {
        (38, 4)
    };
    let (search_h, search_font, header_pad) = if keyflow.phone() {
        (crate::arrangement::TOUCH, 16, 12)
    } else {
        (26.0, 12, 4)
    };
    let shown_sections = matching(sections(key, numbers, tempo(), &snippets), &query());
    let first_found = shown_sections
        .iter()
        .flat_map(|section| &section.cells)
        .map(|cell| cell.action)
        .next();
    let marked = marks_selected(&keyflow.chart.read().text, &state);
    let at = place(&state, &page);
    rsx! {
        div { "data-panel": "palette", style: "flex:1 1 0; min-height:0; overflow-y:scroll; overflow-x:hidden; padding:8px 8px 12px; color:{INK};",
            div { style: "display:flex; align-items:center; gap:6px; margin-bottom:6px;",
                input {
                    "data-palette-search": "",
                    r#type: "text",
                    placeholder: "Search palettes",
                    value: "{query}",
                    style: "flex:1 1 0; min-width:0; height:{search_h}px; box-sizing:border-box; padding:0 8px; border-radius:6px; border:1px solid {RIM}; background:{PILL}; color:{INK}; font-size:{search_font}px;",
                    oninput: move |event| query.set(event.value()),
                    // The field's keys are its own, never the window's:
                    // Enter puts the first found, Escape clears it, and
                    // done with it the keys are the page's again.
                    onkeydown: move |event| {
                        event.stop_propagation();
                        let searched = !query.peek().trim().is_empty();
                        match event.key().to_string().as_str() {
                            "Enter" => {
                                if let Some(action) = first_found.filter(|_| searched) {
                                    query.set(String::new());
                                    keyflow.run(action);
                                    keyflow.page_takes_keys();
                                }
                            }
                            "Escape" if searched => query.set(String::new()),
                            "Escape" => keyflow.page_takes_keys(),
                            _ => {}
                        }
                    },
                }
            }
            div { style: "font-size:11px; color:{DIM}; margin:0 2px 4px; font-variant-numeric:tabular-nums;", role: "img", aria_label: in_words(&at), "{at}" }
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
                                    "Tempo change at"
                                    {NoteValue::counted_in(page.meter.0.into(), page.meter.1.into()).drawn(DIM)}
                                    "="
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
                                            back_to_the_page(keyflow, &event);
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
                                        onkeydown: move |event| {
                                            event.stop_propagation();
                                            back_to_the_page(keyflow, &event);
                                        },
                                    }
                                    "bars"
                                }
                            }
                            if open {
                                div { style: "display:grid; grid-template-columns:repeat(auto-fill, minmax({side}px, 1fr)); gap:{gap}px;",
                                    for each in section.cells {
                                        CellFace { key: "{each.action.id()}", lit: lit(each.action, &state, &marked) || (each.action == Action::HearNotes && (keyflow.hear_notes)()), needs: needs_first(each.action, &state), cell: named_for(each, &state) }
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

/// Enter or Escape in a palette's own field: done with it, the keys the
/// page's again.
fn back_to_the_page(keyflow: Keyflow, event: &KeyboardEvent) {
    if matches!(event.key().to_string().as_str(), "Enter" | "Escape") {
        keyflow.page_takes_keys();
    }
}

/// The size `words` are drawn at in a cell, px, and whether they wrap: a
/// sign (`♭`, `3/4`) large on its one line, words small on as many as fit.
#[must_use]
pub fn lettering(words: &str) -> (u32, bool) {
    let longest = words.split_whitespace().map(|word| word.chars().count()).max().unwrap_or(0);
    match (words.chars().count(), longest) {
        (0..=2, _) => (16, false),
        (3..=4, _) => (13, false),
        (_, 0..=5) => (10, true),
        (_, 6) => (9, true),
        (_, 7) => (8, true),
        _ => (7, true),
    }
}

/// A cell drawn and pressed, dimmed while it `needs` something first.
#[component]
fn CellFace(cell: Cell, lit: bool, needs: Option<&'static str>) -> Element {
    let keyflow: Keyflow = use_context();
    let action = cell.action;
    let (bg, ink, rim) = if lit { (ACCENT, "#ffffff", ACCENT) } else { (PILL, INK, RIM) };
    // A degree's chord has the colour its key has.
    let tint = match action {
        Action::Degree(degree) if !lit => crate::degree_tints::of(degree),
        _ => None,
    };
    let ink = tint.map_or(ink, |tint| tint.ink);
    let breath = tint.map_or_else(String::new, |tint| {
        let ground = tint.ground(crate::degree_tints::BREATH);
        format!("background-image:linear-gradient({ground},{ground});")
    });
    // A chord's cell held, or pressed with the right button: its shapes.
    let degree = match action {
        Action::Degree(degree) if needs.is_none() => Some(degree),
        _ => None,
    };
    let mut face = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut turn = use_signal(|| 0_u32);
    let mut opened = use_signal(|| false);
    let mut next = move || {
        let next = turn.peek().wrapping_add(1);
        turn.set(next);
        next
    };
    let opacity = if needs.is_some() { "0.45" } else { "1" };
    let title = needs.map_or_else(|| tooltip(&cell), |first| format!("{} — {first}", tooltip(&cell)));
    rsx! {
        div {
            "data-palette": "{action.id()}",
            "data-lit": "{lit}",
            title: "{title}",
            style: "aspect-ratio:1; min-width:0; box-sizing:border-box; display:flex; flex-direction:column; align-items:center; justify-content:center; padding:0 1px; \
                    border-radius:6px; border:1px solid {rim}; background:{bg}; {breath} color:{ink}; opacity:{opacity}; cursor:pointer; overflow:hidden; position:relative;",
            onmounted: move |event: MountedEvent| face.set(Some(event.data())),
            onpointerdown: move |event| {
                opened.set(false);
                let mine = next();
                let first = event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary);
                let Some(degree) = degree.filter(|_| first) else { return };
                spawn(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(crate::touch_bar::SHAPES)).await;
                    let key = crate::touch_bar::place_of(face).await;
                    if let Some(key) = key.filter(|_| *turn.peek() == mine) {
                        opened.set(true);
                        keyflow.slides(degree, Slide::Open(key), true);
                    }
                });
            },
            onpointerup: move |_| {
                next();
            },
            onpointerleave: move |_| {
                next();
            },
            oncontextmenu: move |event| {
                let Some(degree) = degree else { return };
                event.prevent_default();
                event.stop_propagation();
                next();
                spawn(async move {
                    if let Some(key) = crate::touch_bar::place_of(face).await {
                        keyflow.slides(degree, Slide::Open(key), true);
                        keyflow.slides(degree, Slide::Lift(f64::from(key[0]) + 1.0, f64::from(key[1]) + 1.0), true);
                    }
                });
            },
            onclick: move |_| {
                if !std::mem::take(&mut *opened.write()) {
                    keyflow.run(action);
                }
            },
            if degree.is_some() {
                crate::shapes::HoldMark {}
            }
            match &cell.face {
                Face::Glyph(glyph) => glyph.drawn(ink),
                Face::Icon(path) => rsx! {
                    svg { width: "20", height: "20", view_box: "0 0 24 24", style: "flex:none; width:20px; height:20px;",
                        path { d: *path, fill: "none", stroke: ink, stroke_width: "1.7", stroke_linecap: "round", stroke_linejoin: "round" }
                    }
                },
                Face::Text(words) => {
                    let (size, wraps) = lettering(words);
                    let (line, space) = (size + 1, if wraps { "normal" } else { "nowrap" });
                    // The note is drawn: the letters' face may not have one.
                    let (note, words) = words.strip_prefix('♩').map_or((false, words.as_str()), |rest| (true, rest));
                    rsx! {
                        if note { {NoteValue::Quarter.drawn(ink)} }
                        span { style: "max-width:100%; font-size:{size}px; line-height:{line}px; font-weight:600; text-align:center; white-space:{space}; overflow-wrap:anywhere;", "{words}" }
                    }
                }
                Face::Chord { name, numeral } => rsx! {
                    span { style: "font-size:13px; line-height:15px; font-weight:700; white-space:nowrap;", "{name}" }
                    span { style: "font-size:9px; line-height:10px; color:{DIM};", "{numeral}" }
                },
            }
        }
    }
}
