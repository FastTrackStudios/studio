//! The chart editor: one chart, three ways to make it, side by side or one
//! at a time. The chart item's notated MIDI is the one truth; each mode is
//! a view of it, and every edit, in any mode, is a `chart` action sent to
//! the one `execute`:
//!
//! - **chart** (`chart-view`): bars and chords, by pointer and keyboard;
//! - **engraved** (`notation-view`): the engraved page, pressed and typed on;
//! - **text** (`chord-chart-view`'s Keyflow editor): the `.kf` source, sent
//!   as `chart.set_chart_text` whenever what is typed reads.
//!
//! An edit in one shows in the others at once. A press on the engraved
//! page puts the text's caret on that chord's line.

use chart::{ChartAction, ChartPage};
use chart_view::{ChartLook, ChartView};
use chord_chart_view::view::KeyflowEditor;
use dioxus::prelude::*;
use notation_view::EngravedPage;
use project::ProjectState;

/// The names scripts and the showcase find things by.
pub const POINTING: &[(&str, &str)] = &[
    ("the chart editor", "[data-chart-editor]"),
    ("the {mode} mode", "[data-chart-mode={mode}]"),
    ("the text's problem", "[data-chart-text-problem]"),
];

/// The id the text mode's editor is reached by.
pub const TEXT_EDITOR: &str = "chart-text";

/// Which modes show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Bars and chords.
    Chart,
    /// The engraved page.
    Engraved,
    /// The `.kf` text.
    Text,
    /// All three side by side: the text, the chart, the engraved page.
    All,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Chart, Mode::Engraved, Mode::Text, Mode::All];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Chart => "chart",
            Mode::Engraved => "engraved",
            Mode::Text => "text",
            Mode::All => "all",
        }
    }

    pub fn parse(name: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|mode| mode.name() == name.trim())
    }
}

/// What the modes draw, read from the song: the chart as the chart view
/// reads it, and as its author wrote it (`chart_editing::chart_source`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    pub page: ChartPage,
    pub text: String,
}

/// The song's chart, read for the editor.
pub fn read(project: &ProjectState) -> Reading {
    Reading {
        page: chart_editing::page(project, chart_editing::UNTITLED),
        text: chart_editing::chart_source(project, chart_editing::UNTITLED).unwrap_or_default(),
    }
}

/// The widths of the modes shown side by side, out of `width`: the text,
/// the chart, the engraved page (0 for a mode not shown).
pub fn widths(mode: Mode, width: f32) -> (f32, f32, f32) {
    match mode {
        Mode::Chart => (0.0, width, 0.0),
        Mode::Engraved => (0.0, 0.0, width),
        Mode::Text => (width, 0.0, 0.0),
        Mode::All => {
            let text = (width * 0.28).floor();
            let chart = (width * 0.30).floor();
            (text, chart, width - text - chart)
        }
    }
}

/// The chart editor at `width` × `height` pixels, showing `mode`.
#[component]
pub fn ChartEditor(
    mode: Mode,
    reading: Reading,
    /// A count of the song's changes.
    revision: u64,
    playhead: f64,
    width: f32,
    height: f32,
    #[props(default)] look: ChartLook,
    execute: Callback<ChartAction, Result<(), String>>,
    onseek: EventHandler<f64>,
) -> Element {
    let (text_w, chart_w, engraved_w) = widths(mode, width);
    let rule = look.rule.clone();
    rsx! {
        div {
            "data-chart-editor": "{mode.name()}",
            style: "position:relative; width:{width}px; height:{height}px; display:flex; flex-direction:row; overflow:hidden; background:{look.ground}; color:{look.ink};",
            if text_w > 0.0 {
                div {
                    "data-chart-mode": "text",
                    style: "flex:0 0 {text_w}px; width:{text_w}px; height:100%; min-height:0; display:flex; flex-direction:column; border-right:1px solid {rule};",
                    TextPane { text: reading.text.clone(), execute }
                }
            }
            if chart_w > 0.0 {
                div {
                    "data-chart-mode": "chart",
                    style: "flex:0 0 {chart_w}px; width:{chart_w}px; height:100%; min-height:0; overflow:hidden; border-right:1px solid {rule};",
                    ChartView { page: reading.page.clone(), playhead, width: chart_w, height, look: look.clone(), execute, onseek }
                }
            }
            if engraved_w > 0.0 {
                div {
                    "data-chart-mode": "engraved",
                    style: "flex:1 1 0; min-width:0; height:100%; min-height:0;",
                    EngravedPage {
                        text: reading.text.clone(),
                        page: reading.page.clone(),
                        execute,
                        revision,
                        on_line: move |line: u32| {
                            // No text mode shown: nothing to move.
                            let _ = chord_chart_view::view::set_cursor_at(TEXT_EDITOR, line.saturating_sub(1) as usize, 0);
                        },
                    }
                }
            }
        }
    }
}

/// The text mode: the Keyflow editor on the chart's source. What is typed
/// is sent whenever it reads; until then the last good chart stays (in the
/// other modes too) and the problem shows under the text, at its line.
#[component]
fn TextPane(text: String, execute: Callback<ChartAction, Result<(), String>>) -> Element {
    // What the editor holds, as far as the document knows: a text that
    // comes back as sent is the editor's own and leaves it alone; any
    // other (an edit made in another mode) starts it again with that text.
    let mut sent = use_signal(|| text.clone());
    let mut generation = use_signal(|| 0_u64);
    let mut problem = use_signal(|| None::<String>);
    use_effect(use_reactive((&text,), move |(text,)| {
        if *sent.peek() != text {
            sent.set(text);
            problem.set(None);
            generation += 1;
        }
    }));
    let initial = sent.peek().clone();
    rsx! {
        div {
            style: "flex:1 1 0; min-height:0;",
            // The text's own keys (its undo too) stay the editor's.
            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            KeyflowEditor {
                key: "{generation}",
                id: TEXT_EDITOR.to_owned(),
                initial,
                on_change: move |typed: String| {
                    if *sent.peek() == typed {
                        return;
                    }
                    if let Err(why) = chart_editing::reads(&typed) {
                        problem.set(Some(why.to_string()));
                        return;
                    }
                    sent.set(typed.clone());
                    problem.set(execute.call(ChartAction::SetChartText { text: typed }).err());
                },
            }
        }
        if let Some(why) = problem() {
            div {
                "data-chart-text-problem": "",
                style: "flex:0 0 auto; padding:6px 10px; font-size:12px; color:#ff6b5e; border-top:1px solid currentColor;",
                "{why}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_by_its_name() {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.name()), Some(mode));
        }
        assert_eq!(Mode::parse("score"), None);
    }

    #[test]
    fn one_mode_takes_the_width_and_all_three_share_it() {
        assert_eq!(widths(Mode::Chart, 800.0), (0.0, 800.0, 0.0));
        assert_eq!(widths(Mode::Engraved, 800.0), (0.0, 0.0, 800.0));
        assert_eq!(widths(Mode::Text, 800.0), (800.0, 0.0, 0.0));
        let (text, chart, engraved) = widths(Mode::All, 1600.0);
        assert_eq!(text + chart + engraved, 1600.0);
        assert!(engraved > chart && chart > text, "the page widest: {text} {chart} {engraved}");
    }

    #[test]
    fn an_empty_song_reads_as_no_chart() {
        let reading = read(&ProjectState::default());
        assert!(reading.page.sections.is_empty());
    }
}
