//! Keyflow's configuration of the family's window: its spaces, and the
//! parts that fill their slots (the note-value toolbar, the palette, the
//! Text and Inspector panel, the status line).

use app_frame::look::{DIM, FAINT, INK, PILL, RIM};
use app_frame::slots::{Filled, Layout, Part, PartKind, Registry, Space};
use chart::ChartPage;
use dioxus::prelude::*;
use notation_view::gesture::Selected;

use crate::actions::{Action, InputMode, NOTE_VALUES, SpaceId, value_name};
use crate::state::Keyflow;
use crate::theory::{Key, shown};

/// Keyflow's accent (docs/apps.md, "Keyflow"): magenta, with its hover.
pub const ACCENT: &str = "#E8479A";
pub const ACCENT_HOVER: &str = "#F06BAE";

pub const TOOLBAR: &str = "notes";
pub const PALETTE: &str = "palette";
pub const TEXT: &str = "text";
pub const INSPECTOR: &str = "inspector";
pub const STATUS: &str = "status";

/// Every part Keyflow offers.
#[must_use]
pub fn registry() -> Registry {
    Registry::of([
        Part {
            id: TOOLBAR,
            name: "Input and note values",
            kind: PartKind::Toolbar,
            draw: Toolbar,
        },
        Part {
            id: PALETTE,
            name: "Palette",
            kind: PartKind::Panel,
            draw: Palette,
        },
        Part {
            id: TEXT,
            name: "Text",
            kind: PartKind::Panel,
            draw: TextPanel,
        },
        Part {
            id: INSPECTOR,
            name: "Inspector",
            kind: PartKind::Panel,
            draw: Inspector,
        },
        Part {
            id: STATUS,
            name: "Status",
            kind: PartKind::Status,
            draw: Status,
        },
    ])
}

/// Home (join a session, then the library) and the chart.
#[must_use]
pub fn spaces() -> Vec<Space> {
    vec![
        Space {
            id: SpaceId::Home.id(),
            title: "Home",
            layout: Layout {
                status: Filled::with(STATUS),
                ..Layout::CENTRE_ONLY
            },
        },
        Space {
            id: SpaceId::Chart.id(),
            title: "Chart",
            layout: Layout {
                toolbar: Filled::with(TOOLBAR),
                left: Filled {
                    width: 220.0,
                    ..Filled::with(PALETTE)
                },
                right: Filled {
                    width: 360.0,
                    ..Filled::with(TEXT)
                },
                status: Filled::with(STATUS),
            },
        },
    ]
}

/// The page the chart draws: as its text last read.
fn page_now(keyflow: Keyflow) -> ChartPage {
    keyflow.last_page.read().clone()
}

// ── The toolbar ─────────────────────────────────────────────────────────

/// A toolbar button that sends `action`, lit while `lit`.
#[component]
fn Tool(action: Action, label: String, lit: bool, #[props(default)] wide: bool, #[props(default)] glyph: Option<Glyph>) -> Element {
    let keyflow: Keyflow = use_context();
    let (bg, ink) = if lit { (ACCENT, "#ffffff") } else { ("transparent", INK) };
    let width = if wide { "auto" } else { "26px" };
    let title = format!("{} ({})", action.label(), action.key());
    rsx! {
        div {
            "data-tool": "{action.id()}",
            "data-lit": "{lit}",
            title: "{title}",
            style: "flex:none; min-width:{width}; height:24px; box-sizing:border-box; padding:0 8px; display:flex; align-items:center; justify-content:center; \
                    border-radius:999px; background:{bg}; color:{ink}; font-size:13px; font-weight:600; cursor:pointer; white-space:nowrap;",
            onclick: move |_| keyflow.run(action),
            if let Some(glyph) = glyph {
                {glyph.drawn(ink)}
            } else {
                "{label}"
            }
        }
    }
}

/// Buttons as one pill.
#[component]
fn ToolPill(children: Element) -> Element {
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:2px; padding:2px; border-radius:999px; background:{PILL}; border:1px solid {RIM};",
            {children}
        }
    }
}

/// What a toolbar button draws instead of words: a note value, the dot,
/// the tie, the rest. Drawn as SVG: the text font has no music glyphs
/// that read at this size, and the engraver's SMuFL font paints only into
/// its own canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Note(keyflow_lang::edit::Value),
    Dot,
    Tie,
    Rest,
}

impl Glyph {
    /// How many flags a note value's stem carries.
    #[must_use]
    pub fn flags(value: keyflow_lang::edit::Value) -> usize {
        use keyflow_lang::edit::Value;
        match value {
            Value::Whole | Value::Half | Value::Quarter => 0,
            Value::Eighth => 1,
            Value::Sixteenth => 2,
            Value::ThirtySecond => 3,
            Value::SixtyFourth => 4,
        }
    }

    fn drawn(self, ink: &'static str) -> Element {
        use keyflow_lang::edit::Value;
        let body = match self {
            Glyph::Note(Value::Whole) => rsx! {
                ellipse { cx: "9", cy: "11", rx: "4.6", ry: "3", fill: "none", stroke: ink, stroke_width: "1.8" }
            },
            Glyph::Note(value) => {
                let hollow = value == Value::Half;
                let flags = Glyph::flags(value);
                rsx! {
                    ellipse { cx: "7", cy: "14", rx: "3.6", ry: "2.6", transform: "rotate(-20 7 14)", fill: if hollow { "none" } else { ink }, stroke: ink, stroke_width: "1.4" }
                    path { d: "M10.2 13.4V2.2", stroke: ink, stroke_width: "1.3" }
                    for n in 0..flags {
                        path { key: "{n}", d: "M10.2 {2.2 + n as f64 * 3.0}c0 2.4 3.8 2.8 3.8 6", fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round" }
                    }
                }
            }
            Glyph::Dot => rsx! { circle { cx: "9", cy: "9", r: "2.2", fill: ink } },
            Glyph::Tie => {
                rsx! { path { d: "M2.5 8.5q6.5 6 13 0", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round" } }
            }
            Glyph::Rest => rsx! {
                path { d: "M7.5 1.8l3.4 4.2-3 3.4 3.4 4.2c-2.4-1.2-4.6-.4-2.6 2.8", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linejoin: "round", stroke_linecap: "round" }
            },
        };
        rsx! {
            svg { width: "18", height: "18", view_box: "0 0 18 18", style: "flex:none; width:18px; height:18px;", {body} }
        }
    }
}

/// The input mode, the note values, dot, tie, rest, triplet, the
/// accidentals, then the chart's key and meter.
#[component]
fn Toolbar() -> Element {
    let keyflow: Keyflow = use_context();
    let state = keyflow.page.read().input.clone();
    let page = page_now(keyflow);
    let mode = state.mode;
    // The next note's choices light only while notes are being entered.
    let input = mode.is_input();
    let key = page.key.clone().unwrap_or_else(|| "–".into());
    let (top, bottom) = page.meter;
    rsx! {
        div { "data-toolbar": "keyflow", style: "display:flex; align-items:center; gap:8px; width:100%; min-width:0; color:{INK};",
            ToolPill {
                for each in InputMode::ALL {
                    Tool { key: "{each.name()}", action: Action::Input(each), label: each.name(), lit: mode == each.mode(), wide: true }
                }
            }
            ToolPill {
                for value in NOTE_VALUES {
                    Tool { key: "{value_name(value).0}", action: Action::Note(value), label: value_name(value).0, glyph: Glyph::Note(value), lit: input && state.duration.value == value }
                }
            }
            ToolPill {
                Tool { action: Action::Dot, label: "Dot", glyph: Glyph::Dot, lit: input && state.duration.dots > 0 }
                Tool { action: Action::Tie, label: "Tie", glyph: Glyph::Tie, lit: false }
                Tool { action: Action::Rest, label: "Rest", glyph: Glyph::Rest, lit: input && state.rest }
                Tool { action: Action::Triplet, label: "3", lit: input && state.duration.triplet }
            }
            ToolPill {
                Tool { action: Action::Accidental(-1), label: "♭", lit: input && state.accidental == Some(-1) }
                Tool { action: Action::Accidental(0), label: "♮", lit: input && state.accidental == Some(0) }
                Tool { action: Action::Accidental(1), label: "♯", lit: input && state.accidental == Some(1) }
            }
            div { style: "flex:1 1 0;" }
            ToolPill {
                Tool { action: Action::KeyChange, label: format!("Key {}", shown(&key)), lit: false, wide: true }
                div { title: "The chart's meter", style: "padding:0 10px; font-size:13px; font-weight:600; color:{INK}; font-variant-numeric:tabular-nums;", "{top}/{bottom}" }
            }
            ToolPill {
                Tool { action: Action::Palette, label: "Palette", lit: keyflow.spaces.read().current().layout.left.shown, wide: true }
                Tool { action: Action::TextPanel, label: "Text", lit: keyflow.spaces.read().current().layout.right.showing() == Some(TEXT), wide: true }
                Tool { action: Action::Inspector, label: "Inspector", lit: keyflow.spaces.read().current().layout.right.showing() == Some(INSPECTOR), wide: true }
            }
        }
    }
}

// ── The palette ─────────────────────────────────────────────────────────

/// A palette entry: what it says, under it a hint, and the action it sends.
#[component]
fn Entry(action: Action, label: String, #[props(default)] hint: String) -> Element {
    let keyflow: Keyflow = use_context();
    rsx! {
        div {
            "data-palette": "{action.id()}",
            title: "{action.label()} ({action.key()})",
            style: "display:flex; flex-direction:column; justify-content:center; min-height:30px; padding:4px 8px; border-radius:6px; border:1px solid {RIM}; background:{PILL}; cursor:pointer;",
            onclick: move |_| keyflow.run(action),
            span { style: "font-size:14px; font-weight:600; color:{INK};", "{label}" }
            if !hint.is_empty() {
                span { style: "font-size:10px; color:{FAINT};", "{hint}" }
            }
        }
    }
}

#[component]
fn Heading(text: &'static str) -> Element {
    rsx! { div { style: "margin:12px 0 6px; font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT};", "{text}" } }
}

/// What to put in the chart, at the selection: the chords in the key,
/// rhythm, the structure, and words.
#[component]
fn Palette() -> Element {
    let keyflow: Keyflow = use_context();
    let page = page_now(keyflow);
    let chords = page.key.as_deref().and_then(Key::read).map(Key::chords);
    let selected = keyflow.page.read().selected;
    let at = match selected {
        Selected::Beat { bar, beat } => format!("Bar {bar}, beat {beat}"),
        Selected::Bar(bar) => format!("Bar {bar}"),
        Selected::Bars { from, to } => format!("Bars {from}–{to}"),
        Selected::Section(n) => format!("Section {n}"),
        Selected::Nothing => "Press a beat to insert there".into(),
    };
    rsx! {
        div { "data-panel": "palette", style: "flex:1 1 0; min-height:0; overflow:auto; padding:10px; color:{INK};",
            div { style: "font-size:11px; color:{DIM};", "{at}" }
            Heading { text: "Chords in the key" }
            if let Some(chords) = chords {
                div { style: "display:grid; grid-template-columns:1fr 1fr; gap:4px;",
                    for (n, (name, numeral)) in chords.into_iter().enumerate() {
                        Entry { key: "{n}", action: Action::Degree(n as u8 + 1), label: shown(&name), hint: numeral }
                    }
                }
            } else {
                div { style: "font-size:12px; color:{FAINT};", "The chart has no key" }
            }
            div { style: "margin-top:4px; display:grid; grid-template-columns:1fr; gap:4px;",
                Entry { action: Action::TypeChord, label: "Another chord…", hint: "typed on the beat" }
            }
            Heading { text: "Rhythm" }
            div { style: "display:grid; grid-template-columns:1fr 1fr; gap:4px;",
                Entry { action: Action::Push, label: "Push", hint: "an eighth early" }
                Entry { action: Action::Rest, label: "Rest", hint: "on the beat" }
                Entry { action: Action::Tie, label: "Tie", hint: "to the next" }
                Entry { action: Action::Input(InputMode::Note), label: "Notes", hint: "rhythm by note" }
            }
            Heading { text: "Structure" }
            div { style: "display:grid; grid-template-columns:1fr 1fr; gap:4px;",
                Entry { action: Action::AddBar, label: "Add a bar", hint: "after it" }
                Entry { action: Action::RemoveBar, label: "Remove", hint: "the bar" }
                Entry { action: Action::RenameSection, label: "Section", hint: "name it" }
                Entry { action: Action::KeyChange, label: "Key change", hint: "from the bar" }
            }
            Heading { text: "Song structure" }
            div { style: "display:grid; grid-template-columns:1fr 1fr; gap:4px;",
                Entry { action: Action::SectionAgain, label: "Again", hint: "linked copy after it" }
                Entry { action: Action::UnlinkSection, label: "Unlink", hint: "a copy of its own" }
                Entry { action: Action::SectionEarlier, label: "Earlier", hint: "audio moves with it" }
                Entry { action: Action::SectionLater, label: "Later", hint: "audio moves with it" }
                Entry { action: Action::RemoveSection, label: "Take out", hint: "the song closes up" }
            }
            Heading { text: "Text" }
            div { style: "display:grid; grid-template-columns:1fr; gap:4px;",
                Entry { action: Action::Words, label: "Words", hint: "for the bar" }
            }
        }
    }
}

// ── The right panel ─────────────────────────────────────────────────────

/// Keyflow's colours for the Text panel: its near-black, its magenta for
/// the chords, the rest the house theme's.
fn text_theme() -> chord_chart_view::lang::HighlightTheme {
    use chord_chart::syntax::highlighting::Color;
    let hex = |hex: &str| Color::from_hex(hex).expect("a colour written here");
    let mut theme = chord_chart_view::lang::HighlightTheme::default_dark();
    theme.name = "Keyflow".into();
    theme.background = hex("#0A0609");
    theme.foreground = hex("#E5E7EB");
    for chord in [&mut theme.root, &mut theme.scale_degree, &mut theme.roman_numeral] {
        chord.color = hex(ACCENT);
        chord.bold = true;
    }
    theme.section.color = hex("#F4C352");
    theme.push_pull.color = hex(ACCENT_HOVER);
    theme
}

/// Keyflow's look over the editor's own sheet: its ground, its rule, its
/// caret and selection, the chart's selection marked in the text.
const TEXT_CSS: &str = "
.kf-code-editor { background: #120C11; color: #E5E7EB; height: 100%; display: flex; flex-direction: column; }
.kf-code-editor .kf-pane-head { background: #120C11; border-bottom: 1px solid #33282F; }
.kf-code-editor-pane, .kf-code-editor-frame { background: #0A0609; flex: 1 1 0; min-height: 0; }
.kf-chart-picked { background: rgba(232, 71, 154, 0.28); border-radius: 2px; outline: 1px solid #E8479A; }
.kf-chart-hovered { background: rgba(232, 71, 154, 0.14); border-radius: 2px; text-decoration: underline dashed #E8479A; }
";

thread_local! {
    // layout:allow(static) where the Text panel's hover is told: the editor's hover is a plain fn, so it reaches the window's signal through this
    static TEXT_HOVER: std::cell::Cell<Option<Signal<Option<usize>>>> = const { std::cell::Cell::new(None) };
}

/// The editor's hover: Keyflow's own tooltip, and where the pointer is
/// told to the window (the chart outlines what it's over).
pub(crate) fn text_hover(
    state: &chord_chart_view::view::editor_state::EditorState,
    at: usize,
) -> Option<chord_chart_view::view::editor_state::HoverTooltip> {
    if let Some(mut told) = TEXT_HOVER.with(std::cell::Cell::get)
        && *told.peek() != Some(at)
    {
        told.set(Some(at));
    }
    chord_chart_view::lang::keyflow_hover(state, at)
}

/// The chart as Keyflow text in the editor: Keyflow's colours, what
/// doesn't read squiggled where it is (and listed under it by line), hover
/// on a chord or a directive; and the chart and the text selecting each
/// other (what's selected on the chart is its source in the text; the caret
/// in the text selects what it's in on the chart).
#[component]
fn TextPanel() -> Element {
    use chord_chart_view::view::editor_state::{Changes, Range, Selection, TransactionSpec};
    use chord_chart_view::view::editor_view::{DecorationSource, dispatch_spec};
    let keyflow: Keyflow = use_context();
    let editor = keyflow.editor;
    let initial = use_hook(|| keyflow.chart.peek().text.clone());
    let problems = keyflow.chart.read().problems();
    let count = problems.len();
    // What each side last set the other to: neither answers its own echo.
    let mut from_chart = use_signal(|| None::<(usize, usize)>);
    let mut from_text = use_signal(|| None::<notation_view::gesture::Selected>);
    use_hook(move || TEXT_HOVER.with(|cell| cell.set(Some(keyflow.text_hover))));

    // The chart's text into the buffer when the chart changed elsewhere (an
    // edit on the page, the palette, a chart opened).
    use_effect(move || {
        let text = keyflow.chart.read().text.clone();
        let (len, had) = {
            let buffer = editor.peek();
            (buffer.doc.len(), buffer.doc.to_string())
        };
        // Only the lines that changed: the caret and the rest stay.
        if let Some((range, lines)) = crate::link::changed_lines(&had, &text) {
            let caret = editor.peek().selection.primary().head;
            let shifted = if caret >= range.end {
                caret + lines.len() - (range.end - range.start)
            } else {
                caret.min(range.start + lines.len())
            };
            let spec = TransactionSpec::new()
                .changes(Changes::replace(range, lines.as_str()))
                .selection(Selection::caret(shifted.min(text.len())))
                .user_event("remote");
            dispatch_spec(editor, spec, None);
        }
        debug_assert_eq!(len, had.len(), "the buffer's length is its text's");
    });
    // Chart → text: what's selected on the chart, selected in the text.
    use_effect(move || {
        let selected = keyflow.page.read().selected;
        if *from_text.peek() == Some(selected) {
            return;
        }
        let text = keyflow.chart.read().text.clone();
        let page = keyflow.last_page.peek().clone();
        let Ok(places) = chart_document_text::places(&text) else { return };
        let Some((start, end)) = crate::link::range_of(&places, &page, selected) else {
            return;
        };
        let now = editor.peek().selection.primary();
        if (now.from(), now.to()) != (start, end) && end <= editor.peek().doc.len() {
            from_chart.set(Some((start, end)));
            let spec = TransactionSpec::new()
                .selection(Selection::single(Range { anchor: start, head: end }))
                .user_event("select.chart");
            dispatch_spec(editor, spec, None);
        }
    });
    // Text → chart: where the caret is, selected on the chart.
    use_effect(move || {
        let range = editor.read().selection.primary();
        if *from_chart.peek() == Some((range.from(), range.to())) {
            return;
        }
        let text = editor.peek().doc.to_string();
        let page = keyflow.last_page.peek().clone();
        let Ok(places) = chart_document_text::places(&text) else { return };
        let selected = crate::link::selected_at(&places, &page, range.head);
        if selected != keyflow.page.peek().selected && selected != notation_view::gesture::Selected::Nothing {
            from_text.set(Some(selected));
            // No chart shown (Home): nothing to select on.
            let _ = keyflow.keys().select(selected);
        }
    });
    // The chart's selection marked in the text, whatever the caret does.
    let marked = use_hook(move || {
        DecorationSource::new(move |state| {
            let text = state.doc.to_string();
            let page = keyflow.last_page.peek().clone();
            let (selected, hovered) = {
                let page = keyflow.page.read();
                (page.selected, page.hovered)
            };
            let Ok(places) = chart_document_text::places(&text) else {
                return Vec::new();
            };
            let mark = |selected, class: &str| {
                crate::link::range_of(&places, &page, selected)
                    .filter(|(_, end)| *end <= text.len())
                    .map(|(start, end)| chord_chart_view::view::editor_state::DecoratedRange::mark(start..end, class))
            };
            // What's hovered on the chart, then what's selected over it.
            mark(hovered, "kf-chart-hovered")
                .into_iter()
                .chain(mark(selected, "kf-chart-picked"))
                .collect()
        })
    });
    rsx! {
        style { dangerous_inner_html: TEXT_CSS }
        div { "data-panel": "text", style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column;",
            div { style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column; overflow:hidden;",
                chord_chart_view::view::KeyflowEditor {
                    initial,
                    state: Some(editor),
                    on_change: move |text: String| keyflow.change(|chart| chart.type_text(text)),
                    extra_decorations: Some(marked.clone()),
                    highlight_theme: Some(text_theme()),
                    hover: Some(chord_chart_view::view::Hover(text_hover)),
                }
            }
            div { "data-text-problems": "{count}", style: "flex:none; max-height:30%; overflow:auto; padding:6px 10px 10px; font-size:12px; border-top:1px solid {RIM};",
                if count == 0 {
                    span { style: "color:{FAINT};", "Reads" }
                }
                for (n, problem) in problems.into_iter().enumerate() {
                    div { key: "{n}", style: "display:flex; gap:8px; padding:2px 0;",
                        span { style: "flex:none; color:{FAINT}; font-variant-numeric:tabular-nums;", "Line {problem.line}" }
                        span { style: if problem.error { "color:#FD7273;" } else { "color:#F4C352;" }, "{problem.message}" }
                    }
                }
            }
        }
    }
}

/// What's selected, as the page reads it.
#[component]
fn Inspector() -> Element {
    let keyflow: Keyflow = use_context();
    let page = page_now(keyflow);
    let selected = keyflow.page.read().selected;
    let bar_of = |n: u32| {
        page.sections
            .iter()
            .flat_map(|section| section.bars.iter().map(move |bar| (section, bar)))
            .find(|(_, bar)| bar.number == n)
    };
    let rows: Vec<(&'static str, String)> = match selected {
        Selected::Nothing => vec![
            ("Chart", page.title.clone()),
            ("Key", page.key.clone().unwrap_or_default()),
            ("Meter", format!("{}/{}", page.meter.0, page.meter.1)),
            ("Sections", page.sections.len().to_string()),
        ],
        Selected::Bar(n) | Selected::Beat { bar: n, .. } | Selected::Bars { from: n, .. } => match bar_of(n) {
            Some((section, bar)) => {
                let mut rows = vec![("Bar", n.to_string()), ("Section", section.name.clone())];
                let beat_ticks = bar.beat_ticks().max(1);
                rows.extend(bar.slots.iter().filter_map(|slot| match &slot.kind {
                    chart::SlotKind::Chord { symbol, pushed } => {
                        let push = if *pushed { ", pushed" } else { "" };
                        Some(("Chord", format!("{} on beat {}{push}", shown(symbol), slot.at / beat_ticks + 1)))
                    }
                    chart::SlotKind::Rest => Some(("Rest", format!("beat {}", slot.at / beat_ticks + 1))),
                    chart::SlotKind::Hold => None,
                }));
                if let Some(words) = &bar.lyric {
                    rows.push(("Words", words.clone()));
                }
                if let Selected::Beat { beat, .. } = selected {
                    rows.insert(1, ("Beat", beat.to_string()));
                }
                rows
            }
            None => vec![("Bar", format!("{n}: not in the chart"))],
        },
        Selected::Section(n) => page.sections.get(n.saturating_sub(1) as usize).map_or_else(Vec::new, |section| {
            vec![("Section", section.name.clone()), ("Bars", section.bars.len().to_string())]
        }),
    };
    rsx! {
        div { "data-panel": "inspector", style: "flex:1 1 0; min-height:0; overflow:auto; padding:10px; color:{INK};",
            div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin-bottom:8px;", "Inspector" }
            for (n, (name, value)) in rows.into_iter().enumerate() {
                div { key: "{n}", style: "display:flex; gap:10px; padding:4px 0; border-bottom:1px solid {RIM}; font-size:13px;",
                    span { style: "flex:none; width:70px; color:{DIM};", "{name}" }
                    span { style: "flex:1 1 0; min-width:0;", "{value}" }
                }
            }
        }
    }
}

// ── The status line ─────────────────────────────────────────────────────

/// The mode, where the editing is, the key and what doesn't read.
#[component]
fn Status() -> Element {
    let keyflow: Keyflow = use_context();
    let state = keyflow.page.read().clone();
    let page = page_now(keyflow);
    let errors = keyflow.chart.read().problems().into_iter().filter(|problem| problem.error).count();
    let said = keyflow.said.read().clone().unwrap_or(state.status);
    let key = format!("Key {}", shown(&page.key.unwrap_or_default()));
    let mode = mode_name(state.input.mode);
    let errors = if errors == 1 {
        "1 error".to_owned()
    } else {
        format!("{errors} errors")
    };
    let error_ink = if errors.starts_with('0') { "" } else { "color:#FD7273;" };
    rsx! {
        div { "data-keyflow-status": "", style: "display:flex; align-items:center; gap:14px; width:100%; min-width:0; color:{DIM}; white-space:nowrap; overflow:hidden;",
            span { style: "color:{ACCENT}; font-weight:700;", "{mode}" }
            span { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis;", "{said}" }
            span { "{key}" }
            span { "{page.meter.0}/{page.meter.1}" }
            span { style: "{error_ink}", "{errors}" }
            span { style: "color:{FAINT};", "? for keys" }
        }
    }
}

fn mode_name(mode: keyflow_lang::edit::Mode) -> &'static str {
    use keyflow_lang::edit::Mode;
    match mode {
        Mode::Normal => "Normal",
        Mode::NoteName => "Note input",
        Mode::Duration => "Duration input",
        Mode::Syntax => "Text input",
    }
}
