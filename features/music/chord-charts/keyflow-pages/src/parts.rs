//! Keyflow's configuration of the family's window: its spaces, and the
//! parts that fill their slots (the note-value toolbar, the palette, the
//! Text and Inspector panel, the status line).

use app_frame::look::{DIM, FAINT, INK, PILL, RIM};
use app_frame::slots::{Filled, Layout, Part, PartKind, Registry, Space};
use chart::ChartPage;
use dioxus::prelude::*;
use notation_view::gesture::{Selected, on_beat, position_at};

use crate::actions::{Action, NOTE_VALUES, SpaceId, value_name};
use crate::state::Keyflow;
use crate::theory::shown;

/// Keyflow's accent (docs/apps.md, "Keyflow"): a deep purple, for fills
/// and borders. What is written on it is [`ON_ACCENT`].
pub const ACCENT: &str = "#6D28D9";
pub const ON_ACCENT: &str = "#ffffff";
/// The accent as text on the dark grounds, where the deep one is too dark
/// to read.
pub const ACCENT_TEXT: &str = "#A78BFA";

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
            draw: crate::palette::Palette,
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

/// Home (editing together, then the library) and the chart.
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
            id: SpaceId::Setlists.id(),
            title: "Setlists",
            layout: Layout::CENTRE_ONLY,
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
    let needs = crate::palette::needs_first(action, &keyflow.page.read());
    let opacity = if needs.is_some() { "0.45" } else { "1" };
    let name = action.tip(&action.label());
    let title = needs.map_or_else(|| name.clone(), |first| format!("{name} — {first}"));
    rsx! {
        div {
            "data-tool": "{action.id()}",
            "data-lit": "{lit}",
            title: "{title}",
            style: "flex:none; min-width:{width}; height:24px; box-sizing:border-box; padding:0 8px; display:flex; align-items:center; justify-content:center; \
                    border-radius:999px; background:{bg}; color:{ink}; opacity:{opacity}; font-size:13px; font-weight:600; cursor:pointer; white-space:nowrap;",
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
    /// A slur over two notes.
    Slur,
    Beam,
    Rest,
    /// A fermata: held as long as it's wanted.
    Fermata,
    /// A hairpin: louder, or softer.
    Hairpin(chart::Swell),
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

    pub(crate) fn drawn(self, ink: &'static str) -> Element {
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
            Glyph::Slur => rsx! {
                path { d: "M3 9q6 -7.5 12 0", fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round" }
                ellipse { cx: "3.8", cy: "13", rx: "2.2", ry: "1.6", fill: ink }
                ellipse { cx: "14.2", cy: "13", rx: "2.2", ry: "1.6", fill: ink }
            },
            Glyph::Beam => rsx! {
                path { d: "M5.6 13V4.2M15.4 13V4.2", fill: "none", stroke: ink, stroke_width: "1.2" }
                path { d: "M5 2.8H16V5.6H5z", fill: ink }
                ellipse { cx: "3.8", cy: "13.4", rx: "2.2", ry: "1.6", fill: ink }
                ellipse { cx: "13.6", cy: "13.4", rx: "2.2", ry: "1.6", fill: ink }
            },
            Glyph::Fermata => rsx! {
                path { d: "M2.5 13a6.5 6.5 0 0 1 13 0", fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round" }
                circle { cx: "9", cy: "11.6", r: "1.5", fill: ink }
            },
            Glyph::Hairpin(swell) => {
                let wedge = match swell {
                    chart::Swell::Crescendo => "M16 5L2 9.5L16 14",
                    chart::Swell::Diminuendo => "M2 5L16 9.5L2 14",
                };
                rsx! { path { d: wedge, fill: "none", stroke: ink, stroke_width: "1.6", stroke_linejoin: "round", stroke_linecap: "round" } }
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
    let page = keyflow.page.read().clone();
    let lit = |action| crate::palette::lit(action, &page, &[]);
    rsx! {
        div { "data-toolbar": "keyflow", style: "display:flex; align-items:center; gap:8px; width:100%; min-width:0; color:{INK};",
            ToolPill {
                crate::turning::WayButton { tall: 24.0 }
            }
            ToolPill {
                for value in NOTE_VALUES {
                    Tool { key: "{value_name(value).0}", action: Action::Note(value), label: value_name(value).0, glyph: Glyph::Note(value), lit: lit(Action::Note(value)) }
                }
            }
            ToolPill {
                Tool { action: Action::Dot, label: "Dot", glyph: Glyph::Dot, lit: lit(Action::Dot) }
                Tool { action: Action::Tie, label: "Tie", glyph: Glyph::Tie, lit: lit(Action::Tie) }
                Tool { action: Action::Rest, label: "Rest", glyph: Glyph::Rest, lit: lit(Action::Rest) }
                Tool { action: Action::Tuplet(3), label: "3", lit: lit(Action::Tuplet(3)) }
            }
            ToolPill {
                Tool { action: Action::Accidental(-1), label: "♭", lit: lit(Action::Accidental(-1)) }
                Tool { action: Action::Accidental(0), label: "♮", lit: lit(Action::Accidental(0)) }
                Tool { action: Action::Accidental(1), label: "♯", lit: lit(Action::Accidental(1)) }
            }
        }
    }
}

// ── The palette ─────────────────────────────────────────────────────────

// ── The right panel ─────────────────────────────────────────────────────

/// Keyflow's colours for the Text panel: its near-black, its purple for
/// the chords, the rest the house theme's.
fn text_theme() -> chord_chart_view::lang::HighlightTheme {
    use chord_chart::syntax::highlighting::Color;
    let hex = |hex: &str| Color::from_hex(hex).expect("a colour written here");
    let mut theme = chord_chart_view::lang::HighlightTheme::default_dark();
    theme.name = "Keyflow".into();
    theme.background = hex("#0D0E10");
    theme.foreground = hex("#E5E7EB");
    for chord in [&mut theme.root, &mut theme.scale_degree, &mut theme.roman_numeral] {
        chord.color = hex(ACCENT_TEXT);
        chord.bold = true;
    }
    theme.section.color = hex("#F4C352");
    theme.push_pull.color = hex("#8B5CF6");
    // The marks, each its own colour on the near-black, apart from the
    // chords: repeats and endings cyan, tempo and meter sky, keys green,
    // cues pale slate, dynamics coral, barlines quiet.
    theme.memory_recall.color = hex("#5EEAD4");
    theme.memory_recall.bold = true;
    for meter in [&mut theme.tempo, &mut theme.time_signature] {
        meter.color = hex("#7DD3FC");
    }
    theme.key.color = hex("#86EFAC");
    theme.command.color = hex("#CBD5E1");
    theme.command.italic = true;
    theme.dynamic.color = hex("#FDA4AF");
    theme.dynamic.italic = true;
    theme.measure_separator.color = hex("#8B9099");
    theme
}

/// Someone's colour as a class: their hue to the nearest ten degrees. The
/// text's marks take a class only (the window's editor draws no style a
/// mark carries), and the window reads only a sheet written in the source
/// (one made as it runs is never read): 36 classes, in [`TEXT_CSS`].
fn hue_class(hue: u16) -> u16 {
    (hue + 5) / 10 % 36 * 10
}

/// Keyflow's look over the editor's own sheet: its ground, its rule, its
/// caret and selection, the chart's selection marked in the text.
const TEXT_CSS: &str = "
.kf-code-editor { background: #141518; color: #E5E7EB; height: 100%; display: flex; flex-direction: column; }
.kf-code-editor .kf-pane-foot { background: #141518; border-top: 1px solid #2A2C31; }
.kf-code-editor-pane, .kf-code-editor-frame { background: #0D0E10; flex: 1 1 0; min-height: 0; }
/* The editor keeps 60px at the left for line numbers it draws with a CSS
   counter, which the window doesn't paint: an empty margin. The text
   starts near the edge instead. */
.kf-code-editor .editor-root { padding-left: 12px; }
/* Chart text is read as written: `->` stays two signs, not an arrow. */
.kf-code-editor .editor-root, .kf-code-editor .editor-root * { font-variant-ligatures: none; font-feature-settings: 'liga' 0, 'calt' 0; }
.kf-code-editor .editor-root .cm-line::before { display: none; }
.kf-chart-picked { background: rgba(109, 40, 217, 0.45); border-radius: 2px; outline: 1px solid #8B5CF6; }
.kf-chart-hovered { background: rgba(109, 40, 217, 0.25); border-radius: 2px; text-decoration: underline dashed #8B5CF6; }
/* Everyone else's caret and selection, by their hue to ten degrees (`hue_class`):
   underlined in their colour (the window paints no background on a word). */
.kf-peer-0 { text-decoration: underline solid hsl(0, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-0, .kf-peer-caret-end-0 { text-decoration: underline overline solid hsl(0, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-10 { text-decoration: underline solid hsl(10, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-10, .kf-peer-caret-end-10 { text-decoration: underline overline solid hsl(10, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-20 { text-decoration: underline solid hsl(20, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-20, .kf-peer-caret-end-20 { text-decoration: underline overline solid hsl(20, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-30 { text-decoration: underline solid hsl(30, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-30, .kf-peer-caret-end-30 { text-decoration: underline overline solid hsl(30, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-40 { text-decoration: underline solid hsl(40, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-40, .kf-peer-caret-end-40 { text-decoration: underline overline solid hsl(40, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-50 { text-decoration: underline solid hsl(50, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-50, .kf-peer-caret-end-50 { text-decoration: underline overline solid hsl(50, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-60 { text-decoration: underline solid hsl(60, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-60, .kf-peer-caret-end-60 { text-decoration: underline overline solid hsl(60, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-70 { text-decoration: underline solid hsl(70, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-70, .kf-peer-caret-end-70 { text-decoration: underline overline solid hsl(70, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-80 { text-decoration: underline solid hsl(80, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-80, .kf-peer-caret-end-80 { text-decoration: underline overline solid hsl(80, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-90 { text-decoration: underline solid hsl(90, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-90, .kf-peer-caret-end-90 { text-decoration: underline overline solid hsl(90, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-100 { text-decoration: underline solid hsl(100, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-100, .kf-peer-caret-end-100 { text-decoration: underline overline solid hsl(100, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-110 { text-decoration: underline solid hsl(110, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-110, .kf-peer-caret-end-110 { text-decoration: underline overline solid hsl(110, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-120 { text-decoration: underline solid hsl(120, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-120, .kf-peer-caret-end-120 { text-decoration: underline overline solid hsl(120, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-130 { text-decoration: underline solid hsl(130, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-130, .kf-peer-caret-end-130 { text-decoration: underline overline solid hsl(130, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-140 { text-decoration: underline solid hsl(140, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-140, .kf-peer-caret-end-140 { text-decoration: underline overline solid hsl(140, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-150 { text-decoration: underline solid hsl(150, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-150, .kf-peer-caret-end-150 { text-decoration: underline overline solid hsl(150, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-160 { text-decoration: underline solid hsl(160, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-160, .kf-peer-caret-end-160 { text-decoration: underline overline solid hsl(160, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-170 { text-decoration: underline solid hsl(170, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-170, .kf-peer-caret-end-170 { text-decoration: underline overline solid hsl(170, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-180 { text-decoration: underline solid hsl(180, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-180, .kf-peer-caret-end-180 { text-decoration: underline overline solid hsl(180, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-190 { text-decoration: underline solid hsl(190, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-190, .kf-peer-caret-end-190 { text-decoration: underline overline solid hsl(190, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-200 { text-decoration: underline solid hsl(200, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-200, .kf-peer-caret-end-200 { text-decoration: underline overline solid hsl(200, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-210 { text-decoration: underline solid hsl(210, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-210, .kf-peer-caret-end-210 { text-decoration: underline overline solid hsl(210, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-220 { text-decoration: underline solid hsl(220, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-220, .kf-peer-caret-end-220 { text-decoration: underline overline solid hsl(220, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-230 { text-decoration: underline solid hsl(230, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-230, .kf-peer-caret-end-230 { text-decoration: underline overline solid hsl(230, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-240 { text-decoration: underline solid hsl(240, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-240, .kf-peer-caret-end-240 { text-decoration: underline overline solid hsl(240, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-250 { text-decoration: underline solid hsl(250, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-250, .kf-peer-caret-end-250 { text-decoration: underline overline solid hsl(250, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-260 { text-decoration: underline solid hsl(260, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-260, .kf-peer-caret-end-260 { text-decoration: underline overline solid hsl(260, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-270 { text-decoration: underline solid hsl(270, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-270, .kf-peer-caret-end-270 { text-decoration: underline overline solid hsl(270, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-280 { text-decoration: underline solid hsl(280, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-280, .kf-peer-caret-end-280 { text-decoration: underline overline solid hsl(280, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-290 { text-decoration: underline solid hsl(290, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-290, .kf-peer-caret-end-290 { text-decoration: underline overline solid hsl(290, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-300 { text-decoration: underline solid hsl(300, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-300, .kf-peer-caret-end-300 { text-decoration: underline overline solid hsl(300, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-310 { text-decoration: underline solid hsl(310, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-310, .kf-peer-caret-end-310 { text-decoration: underline overline solid hsl(310, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-320 { text-decoration: underline solid hsl(320, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-320, .kf-peer-caret-end-320 { text-decoration: underline overline solid hsl(320, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-330 { text-decoration: underline solid hsl(330, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-330, .kf-peer-caret-end-330 { text-decoration: underline overline solid hsl(330, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-340 { text-decoration: underline solid hsl(340, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-340, .kf-peer-caret-end-340 { text-decoration: underline overline solid hsl(340, 80%, 62%); text-decoration-thickness: 2px; }
.kf-peer-350 { text-decoration: underline solid hsl(350, 80%, 62%); text-decoration-thickness: 3px; }
.kf-peer-caret-350, .kf-peer-caret-end-350 { text-decoration: underline overline solid hsl(350, 80%, 62%); text-decoration-thickness: 2px; }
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
    rsx! {
        TextEditor {}
    }
}

/// The chart's text in its editor, and what doesn't read in it. `entry`: a
/// phone's few lines over its keyboard ([`crate::text_mode`]).
#[component]
pub(crate) fn TextEditor(#[props(default)] entry: bool) -> Element {
    use chord_chart_view::view::editor_state::{Range, Selection, TransactionSpec};
    use chord_chart_view::view::editor_view::DecorationSource;
    let keyflow: Keyflow = use_context();
    let editor = keyflow.editor;
    let initial = use_hook(|| keyflow.chart.peek().text.clone());
    let problems = use_context::<crate::state::Problems>().0.read().clone();
    let count = problems.len();
    // What the text's selection was last set to from the chart: it selects nothing back.
    let mut from_chart = use_signal(|| None::<(usize, usize)>);
    use_hook(move || TEXT_HOVER.with(|cell| cell.set(Some(keyflow.text_hover))));

    // The chart's text into the buffer when the chart changed elsewhere (an
    // edit on the page, the palette, someone else's).
    use_effect(move || {
        let _changed = keyflow.chart.read();
        // The caret moved by the edit, not by the person: it selects
        // nothing on the chart (an edit there would select where the
        // old caret now falls).
        if let Some(caret) = keyflow.text_follows() {
            from_chart.set(Some((caret, caret)));
        }
    });
    // Chart → text: what's selected on the chart, selected in the text.
    let mut follow = move |selected: Selected, text: &str| {
        // The page answering the caret: the caret stays where it was put.
        if keyflow.text_picked.peek().contains(&selected) {
            return;
        }
        let page = keyflow.last_page.peek().clone();
        let Some(places) = crate::link::places(text) else { return };
        let Some((start, end)) = crate::link::range_of(&places, &page, selected) else {
            return;
        };
        // A phone's text is typed on in: selected, the next letter would take its place.
        let start = if entry { end } else { start };
        let now = editor.peek().selection.primary();
        if (now.from(), now.to()) != (start, end) && end <= editor.peek().doc.len() {
            from_chart.set(Some((start, end)));
            let spec = TransactionSpec::new()
                .selection(Selection::single(Range { anchor: start, head: end }))
                .user_event("select.chart");
            let next = editor.peek().update(spec);
            let mut editor = editor;
            editor.set(next);
        }
    };
    // What its editor is reached by, one of its own: two windows may each have one.
    let id = use_hook(|| {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        entry.then(|| format!("keyflow-text-{}", MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))
    });
    let reached = id.clone();
    let mut chosen = use_hook(|| CopyValue::new(None));
    let mut presses = use_hook(|| CopyValue::new(0));
    // The text as it was when the chart was pressed, until something is typed.
    let mut pressed_at = use_hook(|| CopyValue::new(None::<String>));
    use_effect(move || {
        let selected = keyflow.page.read().selected;
        let text = keyflow.chart.read().text.clone();
        let anew = chosen.replace(Some(selected)) != Some(selected);
        let count = (keyflow.text_pressed)();
        let pressed = presses.replace(count) != count;
        if pressed {
            pressed_at.set(Some(editor.peek().doc.to_string()));
        }
        // What the press selects is told after it.
        let answers = pressed_at.peek().as_ref().is_some_and(|had| *had == editor.peek().doc.to_string());
        // While someone types here the caret is theirs: the page picks
        // another bar as the bars change under it, and selecting that here
        // would put the next letter over it. It follows once they leave.
        let mut focused = keyflow.text_focused;
        if focused() && !(anew && answers) {
            return;
        }
        if anew || !pressed {
            follow(selected, &text);
        }
        // A phone's lines have the keyboard as they open, and again when the
        // chart is pressed, the caret there by then. Not when it's put away.
        if let Some(id) = reached.as_ref().filter(|_| anew || pressed)
            && chord_chart_view::view::focus(id).is_ok()
            && !cfg!(target_arch = "wasm32")
        {
            // An app's window tells of a focus pressed, never of one asked
            // for. Unknown, the caret would go to what the chart selects
            // between two letters.
            focused.set(true);
        }
    });
    // Text → chart: where the caret is, selected on the chart.
    use_effect(move || {
        let (range, text) = {
            let buffer = editor.read();
            (buffer.selection.primary(), buffer.doc.to_string())
        };
        // Typing the chart hasn't yet: its bars aren't these. It says so as it catches up.
        if keyflow.chart.read().text != text || *from_chart.peek() == Some((range.from(), range.to())) {
            return;
        }
        let page = keyflow.last_page.peek().clone();
        let Some(places) = crate::link::places(&text) else { return };
        keyflow.pick_from_text(crate::link::selected_at(&places, &page, range.head));
    });
    // Someone else moved: the text's marks made again (the editor makes
    // them only when its buffer changes).
    use_effect(move || {
        let _others = keyflow.others.read();
        let mut buffer = editor;
        buffer.write();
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
            let Some(places) = crate::link::places(&text) else {
                return Vec::new();
            };
            let mark = |selected, class: &str| {
                crate::link::range_of(&places, &page, selected)
                    .filter(|(_, end)| *end <= text.len())
                    .map(|(start, end)| chord_chart_view::view::editor_state::DecoratedRange::mark(start..end, class))
            };
            // Everyone else's caret and selection in the text, in their colour.
            let others = keyflow.others.read().clone();
            let theirs = others.iter().flat_map(|other| {
                let Some(caret) = other.chart.caret else { return Vec::new() };
                let (from, to) = (caret.from as usize, caret.to as usize);
                // Theirs may be of another text by now: a place in the middle of a character is before it.
                let at = |place: usize| (0..=place.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
                let (from, to) = (at(from.min(to)), at(from.max(to)));
                let hue = hue_class(other.hue);
                let marked =
                    |range: std::ops::Range<usize>, class: String| chord_chart_view::view::editor_state::DecoratedRange::mark(range, class);
                if from == to {
                    // A caret: the character after it, its left edge drawn;
                    // at a line's end, the one before it, its right edge.
                    let (range, class) = match text[from..].chars().next() {
                        Some(next) if next != '\n' => (from..from + next.len_utf8(), format!("kf-peer-caret-{hue}")),
                        _ => {
                            let before = text[..from].chars().next_back().filter(|c| *c != '\n').map_or(0, char::len_utf8);
                            (from - before..from, format!("kf-peer-caret-end-{hue}"))
                        }
                    };
                    return if range.is_empty() { Vec::new() } else { vec![marked(range, class)] };
                }
                vec![marked(from..to, format!("kf-peer-{hue}"))]
            });
            // What's hovered on the chart, then what's selected over it.
            let theirs: Vec<_> = theirs.collect();
            mark(hovered, "kf-chart-hovered")
                .into_iter()
                .chain(theirs)
                .chain(mark(selected, "kf-chart-picked"))
                .collect()
        })
    });
    // One sheet (the window reads a sheet once, as it's put in): Keyflow's
    // look and everyone's colours.
    rsx! {
        style { dangerous_inner_html: TEXT_CSS }
        if keyflow.phone() {
            // The foot's row is the text's: problems are listed under it, and Vim wants keys.
            style { ".kf-code-editor .kf-pane-foot {{ display:none; }} .kf-code-editor .kf-code-editor-pane {{ border:none; border-radius:0; }} .kf-code-editor .kf-code-editor-frame {{ padding:0 4px; }}" }
        }
        div { "data-panel": "text", style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column;",
            div { style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column; overflow:hidden;",
                chord_chart_view::view::KeyflowEditor {
                    initial,
                    id,
                    state: Some(editor),
                    on_change: move |text: String| keyflow.type_in(text),
                    extra_decorations: Some(marked.clone()),
                    highlight_theme: Some(text_theme()),
                    hover: Some(chord_chart_view::view::Hover(text_hover)),
                    focused: Some(keyflow.text_focused),
                    on_leave: move |()| keyflow.page_takes_keys(),
                    // Whether the text reads, in the editor's foot beside Vim.
                    note: if count == 0 { "Reads".to_owned() } else if count == 1 { "1 problem".to_owned() } else { format!("{count} problems") },
                }
            }
            div { "data-text-problems": "{count}", style: if count == 0 || entry { "display:none;" } else { "flex:none; max-height:30%; overflow-y:scroll; padding:6px 10px 10px; font-size:12px; border-top:1px solid {RIM};" },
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

/// One header line, typed: Enter or leaving the field writes it to the chart,
/// Escape leaves it as it was.
#[component]
fn HeaderInput(field: chart::HeaderField, label: &'static str, value: String, hint: &'static str) -> Element {
    let keyflow: Keyflow = use_context();
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or_else(|| value.clone());
    let mut keep = move || {
        let text = typed.peek().clone();
        typed.set(None);
        if let Some(text) = text {
            keyflow.set_header_line(field, text);
        }
    };
    // 16 px on a phone, or Safari zooms the page to the field.
    let (height, font) = if keyflow.phone() {
        (crate::arrangement::TOUCH, 16)
    } else {
        (24.0, 12)
    };
    rsx! {
        div { style: "display:flex; align-items:center; gap:10px; padding:3px 0; font-size:13px;",
            span { style: "flex:none; width:70px; color:{DIM};", "{label}" }
            input {
                "data-header": "{label}",
                r#type: "text",
                value: "{shown}",
                placeholder: "{hint}",
                style: "flex:1 1 0; min-width:0; height:{height}px; box-sizing:border-box; padding:0 6px; border-radius:6px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:{font}px;",
                oninput: move |event| typed.set(Some(event.value())),
                onblur: move |_| keep(),
                // Its keys are its own; Enter writes the line.
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => keep(),
                        "Escape" => typed.set(None),
                        _ => {}
                    }
                },
            }
        }
    }
}

/// A setting of the chart's header, typed.
#[component]
fn SettingInput(field: chart::HeaderField, label: &'static str, hint: &'static str) -> Element {
    let keyflow: Keyflow = use_context();
    let value = chart_editing::setting_of(&keyflow.chart.read().text, field);
    rsx! {
        HeaderInput { field, label, value, hint }
    }
}

/// A setting of the chart's header, one of a few: `choices` are what is
/// written and what it is called, the usual one blank.
#[component]
fn HeaderChoice(field: chart::HeaderField, label: &'static str, choices: Vec<(&'static str, &'static str)>, hint: &'static str) -> Element {
    let keyflow: Keyflow = use_context();
    let height = if keyflow.phone() { crate::arrangement::TOUCH } else { 26.0 };
    let set = chart_editing::setting_of(&keyflow.chart.read().text, field).to_lowercase();
    // One written another way (`\swing = 0.6`) is not the usual one: the last.
    let now = match set.as_str() {
        "" | "straight" | "none" | "a4" | "true" => 0,
        set => choices.iter().position(|(value, _)| *value == set).unwrap_or(choices.len() - 1),
    };
    rsx! {
        div { title: hint, style: "display:flex; align-items:center; gap:10px; padding:3px 0; font-size:13px;",
            span { style: "flex:none; width:70px; color:{DIM};", "{label}" }
            div { style: "flex:1 1 0; min-width:0; display:flex; flex-wrap:wrap; gap:4px;",
                for (n, (value, name)) in choices.into_iter().enumerate() {
                    button {
                        key: "{name}",
                        "data-header-choice": "{name}",
                        "data-lit": "{now == n}",
                        aria_pressed: "{now == n}",
                        style: format!(
                            "height:{height}px; padding:0 9px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:{}; color:{}; font-size:12px; font-weight:700; cursor:pointer;",
                            if now == n { ACCENT } else { "#1D1E22" },
                            if now == n { ON_ACCENT } else { INK },
                        ),
                        onclick: move |_| if now != n { keyflow.set_header_line(field, value.to_owned()) },
                        "{name}"
                    }
                }
            }
        }
    }
}

/// The clef the chart's staves open with, chosen: the one it has by itself
/// ([`clef_of_notes`](chord_chart::Chart::clef_of_notes)) takes the word off
/// the header.
#[component]
fn ClefChoice(clef: String) -> Element {
    let keyflow: Keyflow = use_context();
    let height = if keyflow.phone() { crate::arrangement::TOUCH } else { 26.0 };
    let by_itself = use_memo(move || {
        keyflow_lang::parse(keyflow.chart.read().text.as_str()).map_or(chart::CLEFS[0], |chart| chart.clef_of_notes().word())
    });
    let now = if clef.is_empty() { by_itself().to_owned() } else { clef };
    rsx! {
        div { style: "display:flex; align-items:center; gap:10px; padding:3px 0; font-size:13px;",
            span { style: "flex:none; width:70px; color:{DIM};", "Clef" }
            div { style: "flex:1 1 0; min-width:0; display:flex; flex-wrap:wrap; gap:4px;",
                for name in chart::CLEFS {
                    button {
                        key: "{name}",
                        "data-clef": "{name}",
                        "data-lit": "{now == name}",
                        aria_pressed: "{now == name}",
                        style: format!(
                            "height:{height}px; padding:0 9px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:{}; color:{}; font-size:12px; font-weight:700; text-transform:capitalize; cursor:pointer;",
                            if now == name { ACCENT } else { "#1D1E22" },
                            if now == name { ON_ACCENT } else { INK },
                        ),
                        onclick: move |_| keyflow.set_header_line(chart::HeaderField::Clef, if name == by_itself() { String::new() } else { name.to_owned() }),
                        "{name}"
                    }
                }
            }
        }
    }
}

/// The selected section's bar count, typed: Enter makes it that many bars
/// (added at its end, or taken from it), one step.
#[component]
fn SectionBars(section: u32, bars: u32) -> Element {
    let keyflow: Keyflow = use_context();
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or_else(|| bars.to_string());
    let (height, font) = if keyflow.phone() {
        (crate::arrangement::TOUCH, 16)
    } else {
        (24.0, 12)
    };
    rsx! {
        div { style: "display:flex; align-items:center; gap:10px; padding:3px 0 6px; font-size:13px;",
            span { style: "flex:none; width:70px; color:{DIM};", "Its bars" }
            input {
                "data-section-bars": "{section}",
                r#type: "text",
                value: "{shown}",
                style: "width:56px; height:{height}px; box-sizing:border-box; padding:0 6px; border-radius:6px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:{font}px;",
                oninput: move |event| typed.set(Some(event.value())),
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => {
                            if let Some(count) = typed.peek().as_deref().and_then(|t| t.trim().parse::<u32>().ok()) {
                                keyflow.resize_section(section, count);
                            }
                            typed.set(None);
                        }
                        "Escape" => typed.set(None),
                        _ => {}
                    }
                },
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
                rows.extend(bar.slots.iter().filter_map(|slot| match &slot.kind {
                    chart::SlotKind::Chord { symbol, pushed } => {
                        let push = pushed.map_or_else(String::new, |by| format!(", {}", by.said()));
                        Some(("Chord", format!("{} · {}{push}", shown(symbol), position_at(&page, n, slot.at))))
                    }
                    chart::SlotKind::Rest => Some(("Rest", position_at(&page, n, slot.at))),
                    chart::SlotKind::Hold => None,
                }));
                if let Some(words) = &bar.lyric {
                    rows.push(("Words", words.clone()));
                }
                rows.extend(bar.verses.iter().map(|(n, words)| ("Verse", format!("{n}. {words}"))));
                if let Selected::Beat { beat, .. } = selected {
                    rows.insert(1, ("At", on_beat(&page, n, beat)));
                }
                rows
            }
            None => vec![("Bar", format!("{n}: not in the chart"))],
        },
        Selected::Section(n) => page.sections.get(n.saturating_sub(1) as usize).map_or_else(Vec::new, |section| {
            vec![("Section", section.name.clone()), ("Bars", section.bars.len().to_string())]
        }),
    };
    let chart_editing::Header {
        title,
        subtitle,
        credit,
        count,
        clef,
        part,
    } = chart_editing::header_of(&keyflow.chart.read().text);
    let heading = if keyflow.phone() { 12 } else { 10 };
    rsx! {
        div { "data-panel": "inspector", style: "flex:1 1 0; min-height:0; overflow:auto; padding:10px; color:{INK};",
            if keyflow.phone() {
                crate::phone::SongFields {}
            }
            div { style: "font-size:{heading}px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", "Chart" }
            HeaderInput { field: chart::HeaderField::Title, label: "Title", value: title, hint: "Title - Artist" }
            HeaderInput { field: chart::HeaderField::Subtitle, label: "Subtitle", value: subtitle, hint: "under the title (blank: none)" }
            HeaderInput { field: chart::HeaderField::Credit, label: "Written by", value: credit, hint: "Transcribed By …" }
            HeaderInput { field: chart::HeaderField::Part, label: "Part", value: part, hint: "Alto sax, Rhythm …" }
            HeaderInput { field: chart::HeaderField::CountIn, label: "Count-in", value: count, hint: "bars (0: none)" }
            ClefChoice { clef }
            HeaderChoice {
                field: chart::HeaderField::Swing,
                label: "Feel",
                choices: vec![("", "Straight"), ("triplet", "Swing")],
                hint: "Swing prints over the first bar and plays off-beat eighths late",
            }
            HeaderChoice {
                field: chart::HeaderField::Fretboards,
                label: "Fretboards",
                choices: vec![("", "None"), ("guitar", "Guitar"), ("ukulele", "Ukulele")],
                hint: "How each chord is held, under the title",
            }
            SettingInput { field: chart::HeaderField::Frets, label: "Own shapes", hint: "C x32010, G 320033" }
            div { style: "font-size:{heading}px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", "Printed page" }
            HeaderChoice {
                field: chart::HeaderField::Paper,
                label: "Paper",
                choices: vec![("", "A4"), ("letter", "Letter")],
                hint: "The sheet it is laid out and printed on",
            }
            HeaderChoice {
                field: chart::HeaderField::CourtesySigns,
                label: "Courtesy",
                choices: vec![("", "On"), ("false", "Off")],
                hint: "A key or meter that changes on the next line, also printed at the end of this one",
            }
            SettingInput { field: chart::HeaderField::StaffSize, label: "Staff size", hint: "100 (percent)" }
            SettingInput { field: chart::HeaderField::BarsPerLine, label: "Bars a line", hint: "4 at the most" }
            SettingInput { field: chart::HeaderField::Footer, label: "Footer", hint: "at the foot of each page (-: none)" }
            crate::shown::ShownForChoice {}
            crate::handout::HandOutChoice {}
            crate::sharing::ShareChoice {}
            // On a phone, only what's selected: its song is in the fields above.
            if !keyflow.phone() || !matches!(selected, Selected::Nothing) {
                div { style: "font-size:{heading}px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", if keyflow.phone() { "Selected" } else { "Inspector" } }
            }
            if let Selected::Section(n) = selected
                && let Some(section) = page.sections.get(n.saturating_sub(1) as usize)
            {
                SectionBars { section: n, bars: section.bars.iter().filter(|bar| !bar.pickup).count() as u32 }
            }
            for (n, (name, value)) in rows.into_iter().enumerate().filter(|_| !keyflow.phone() || !matches!(selected, Selected::Nothing)) {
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
    let errors = use_context::<crate::state::Problems>()
        .0
        .read()
        .iter()
        .filter(|problem| problem.error)
        .count();
    let said = keyflow
        .said
        .read()
        .clone()
        .or_else(|| keyflow.note.read().clone())
        .unwrap_or(state.status);
    let mode = mode_name(state.input.mode);
    // The mode is said beside it.
    let said = said.strip_prefix("Normal mode · ").unwrap_or(&said);
    let errors = if errors == 1 {
        "1 error".to_owned()
    } else {
        format!("{errors} errors")
    };
    let error_ink = if errors.starts_with('0') { "inherit" } else { "#FD7273" };
    rsx! {
        div { "data-keyflow-status": "", style: "display:flex; align-items:center; gap:14px; width:100%; min-width:0; color:{DIM}; white-space:nowrap; overflow:hidden;",
            span { style: "color:{ACCENT_TEXT}; font-weight:700;", "{mode}" }
            span { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis;", "{said}" }
            if let Some(joined) = keyflow.live.read().as_ref().and_then(|live| live.keeper.with()) {
                span { "data-joined": "{joined}", style: "color:{FAINT};", "With {joined}" }
            }
            crate::notes::DocumentNote {}
            crate::notes::SaveMark {}
            // Always written: a colour left out would stay as it was.
            span { style: "color:{error_ink};", "{errors}" }
            span { class: "kf-by-key", style: "color:{FAINT};", "? for keys" }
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
