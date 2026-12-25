//! A phone's chart written as text: the phone's own keyboard, four lines of
//! the chart's text over it, and the rest of the window the chart, showing
//! the section the text's caret is in ([`notation_view::touch::section_of`]).

use dioxus::prelude::*;
use notation_view::gesture::Selected;

use crate::parts::TextEditor;
use crate::state::Keyflow;
use crate::touch_bar::{GROUND, HAIR, Key, SIDE, WRITE};
use crate::touch_edit::Pane;
use crate::turning::WayKey;

/// What its editor is reached by.
const ENTRY: &str = "keyflow-text-entry";
/// A line of it, px. Its letters are 16 px: smaller, Safari zooms the page
/// to what is typed in.
const LINE: f64 = 24.0;
/// How many lines it shows.
pub const LINES: f64 = 4.0;

impl Keyflow {
    /// Whether a phone's chart is being written as text.
    #[must_use]
    pub fn text_entry(&self) -> bool {
        self.phone() && self.touch_pane() == Some(Pane::Text)
    }

    /// How high the keys may stand over the keyboard: words sung are typed on
    /// a phone in one row, the least the chart can lose.
    pub(crate) fn words_room(self) -> Option<f64> {
        let words = || {
            let page = self.page.read();
            page.typing
                .as_ref()
                .is_some_and(|typing| matches!(typing.entry, notation_view::gesture::Entry::Syllable(_)))
        };
        (self.phone() && !self.sideways() && words()).then_some(SIDE)
    }

    /// Where on the chart a phone's text is being written: its caret's bar
    /// or section, whatever is on its line. `was` while the text doesn't
    /// read, as it often doesn't within a word: the chart stays put.
    pub(crate) fn written_at(self, was: Option<Selected>) -> Option<Selected> {
        if !self.text_entry() {
            return None;
        }
        let buffer = self.editor.read();
        let places = crate::link::places(&buffer.doc.to_string());
        places.map_or(was, |places| crate::link::within(&places, buffer.selection.primary().head))
    }
}

/// The four lines, in the palette's place.
#[component]
pub fn TextEntry() -> Element {
    let keyflow: Keyflow = use_context();
    let selected = use_memo(move || keyflow.page.read().selected);
    // The keyboard as it opens, and again when the chart is pressed: the
    // caret is there then. Not when the keyboard is put away.
    use_effect(move || {
        let _ = selected();
        if !*keyflow.text_focused.peek() {
            let _ = chord_chart_view::view::focus(ENTRY);
        }
    });
    let problem = use_context::<crate::state::Problems>().0.read().first().cloned();
    rsx! {
        style { ".kf-code-editor .kf-code-editor-frame, .kf-code-editor .editor-root, .kf-code-editor .editor-root .cm-line {{ font-size:16px; line-height:{LINE}px; }}" }
        div {
            "data-text-entry": "",
            style: "position:relative; flex:none; z-index:3; display:flex; padding-bottom:env(safe-area-inset-bottom, 0px); background:{GROUND}; border-top:1px solid {HAIR}; color:#EDEDEF;",
            // Over the chart's foot: the chart doesn't move as it comes and goes.
            if let Some(problem) = problem {
                div {
                    "data-text-problem": "",
                    role: "status",
                    style: "position:absolute; left:0; right:0; bottom:100%; box-sizing:border-box; padding:4px 16px; background:{GROUND}; color:#FD7273; font-size:13px; line-height:18px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; pointer-events:none;",
                    "Line {problem.line}: {problem.message}"
                }
            }
            div {
                "data-text-lines": "",
                style: "flex:1 1 0; min-width:0; height:{LINE * LINES}px; display:flex; flex-direction:column;",
                TextEditor { entry: ENTRY }
            }
            // On its side the phone has no bar over the chart: the ways out are here.
            if keyflow.sideways() {
                div { style: "flex:none; width:{SIDE * 4.0}px; height:{SIDE}px; display:flex;",
                    onmousedown: move |event: MouseEvent| event.prevent_default(),
                    WayKey { wide: 2.0 }
                    Key { mark: "done", says: "Done", lit: false, plain: true, icon: WRITE, onpress: move |()| keyflow.touch_done() }
                }
            }
        }
    }
}
