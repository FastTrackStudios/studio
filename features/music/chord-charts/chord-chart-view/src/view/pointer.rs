//! The mouse in the text, on Blitz: a press puts the caret at the character
//! under it, a drag selects, Shift and a press reach the selection there,
//! and a double press selects the word.
//!
//! The editor alone puts the caret at the start of the run of text pressed
//! (a run is a whole credit line, or a chord), and has no drag. In a browser
//! its text is the page's own, which does all of this.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use editor_view::editor_state::{EditorState, Range, Selection, TransactionSpec};
use editor_view::{TransactionEvent, dispatch_spec};

/// Whether the editor draws its own text (Blitz), so its presses are ours to
/// place: the browser's text needs none of this.
const DRAWN_HERE: bool = cfg!(all(feature = "native", not(target_arch = "wasm32")));

/// The pointer in one editor's text.
#[derive(Clone)]
pub(super) struct TextPointer {
    state: Signal<EditorState>,
    sink: Callback<TransactionEvent>,
    pane: Rc<RefCell<Option<Rc<MountedData>>>>,
    /// Where the drag held now began.
    from: Rc<Cell<Option<usize>>>,
}

impl TextPointer {
    pub(super) fn new(state: Signal<EditorState>, sink: Callback<TransactionEvent>) -> TextPointer {
        TextPointer { state, sink, pane: Rc::default(), from: Rc::default() }
    }

    /// The pane the text is drawn in, once it's there.
    pub(super) fn mounted(&self, pane: Rc<MountedData>) {
        *self.pane.borrow_mut() = Some(pane);
    }

    /// Pressed: the caret there, or with Shift the selection reached to it.
    pub(super) fn down(&self, event: &PointerEvent) {
        self.from.set(None);
        if event.trigger_button() != Some(MouseButton::Primary) {
            return;
        }
        let Some(at) = self.offset(event) else { return };
        let from = if event.modifiers().shift() { self.state.peek().selection.primary().anchor } else { at };
        self.from.set(Some(from));
        // After the press is through: the editor takes it next, and puts the
        // caret at the start of the run pressed.
        let pointer = self.clone();
        spawn(async move { pointer.select(from, at) });
    }

    /// Moved: a drag selects as far as the pointer.
    pub(super) fn moved(&self, event: &PointerEvent) {
        let Some(from) = self.from.get() else { return };
        if !event.held_buttons().contains(MouseButton::Primary) {
            // Let go somewhere else.
            return self.up();
        }
        if let Some(to) = self.offset(event) {
            self.select(from, to);
        }
    }

    pub(super) fn up(&self) {
        self.from.set(None);
    }

    /// Pressed twice: the word there.
    pub(super) fn twice(&self) {
        if !DRAWN_HERE {
            return;
        }
        let word = {
            let state = self.state.peek();
            word_at(&state.doc.to_string(), state.selection.primary().head)
        };
        self.select(word.start, word.end);
    }

    fn select(&self, anchor: usize, head: usize) {
        let (anchor, head) = {
            let state = self.state.peek();
            let end = state.doc.len();
            let (anchor, head) = (anchor.min(end), head.min(end));
            let now = state.selection.primary();
            if state.selection.ranges().len() == 1 && (now.anchor, now.head) == (anchor, head) {
                return;
            }
            (anchor, head)
        };
        let spec = TransactionSpec::new().selection(Selection::single(Range::new(anchor, head)));
        dispatch_spec(self.state, spec, Some(self.sink));
    }

    /// The place in the text under the pointer; none off the text (a popup
    /// over it, the pane's edge), or where the text isn't drawn here.
    fn offset(&self, event: &PointerEvent) -> Option<usize> {
        #[cfg(all(feature = "native", not(target_arch = "wasm32")))]
        {
            let pane = self.pane.borrow().clone()?;
            let document = pane.downcast::<dioxus_native_dom::NodeHandle>()?.try_doc()?;
            let at = event.client_coordinates();
            drawn::offset_at(&document, &self.state.peek().doc.to_string(), at.x as f32, at.y as f32)
        }
        #[cfg(not(all(feature = "native", not(target_arch = "wasm32"))))]
        {
            let _ = event;
            None
        }
    }
}

#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
mod drawn {
    use blitz_dom::{BaseDocument, Node, local_name};

    /// The byte of `text` drawn at (`x`, `y`) in `document`'s window.
    pub(super) fn offset_at(document: &BaseDocument, text: &str, x: f32, y: f32) -> Option<usize> {
        let hit = document.hit(x, y)?;
        let mut node = document.get_node(hit.node_id)?;
        while !is_line(node) {
            if node.attr(local_name!("contenteditable")).is_some() {
                // The editor's own ground, no line under the pointer: it's below
                // the last (or in the padding above the first).
                let below = y > node.absolute_position(0.0, 0.0).y + 1.0;
                return Some(if below { text.len() } else { 0 });
            }
            node = document.get_node(node.parent?)?;
        }
        let start: usize = data(node, "data-tile-pos")?.parse().ok()?;
        let line = text.get(start..)?.split('\n').next()?;
        let along = document.find_text_position(x, y).filter(|(root, _)| *root == node.id).map_or(line.len(), |(_, along)| along);
        let mut along = along.min(line.len());
        while !line.is_char_boundary(along) {
            along -= 1;
        }
        Some(start + along)
    }

    fn is_line(node: &Node) -> bool {
        node.attr(local_name!("class")).is_some_and(|class| class.split(' ').any(|class| class == "cm-line"))
    }

    fn data<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
        let attrs = node.attrs()?;
        attrs.iter().find(|attr| &*attr.name.local == name).map(|attr| &*attr.value)
    }
}

/// The word round `at` (a chord with all its marks is one: spaces and bar
/// lines end it), or nothing at `at` between two spaces.
fn word_at(text: &str, at: usize) -> std::ops::Range<usize> {
    let ends = |c: char| c.is_whitespace() || c == '|';
    let at = at.min(text.len());
    let start = text[..at].rfind(ends).map_or(0, |space| space + text[space..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(ends).map_or(text.len(), |space| at + space);
    start..end
}

#[cfg(test)]
mod tests {
    use super::word_at;

    #[test]
    fn a_word_is_a_chord_with_its_marks() {
        let text = "VS 4\n| 'F#m7/A . | é7";
        let chord = text.find("'F").expect("the chord");
        for at in [chord, chord + 3, chord + 7] {
            assert_eq!(&text[word_at(text, at)], "'F#m7/A", "from {at}");
        }
        assert_eq!(&text[word_at(text, text.len())], "é7");
        assert_eq!(&text[word_at(text, 0)], "VS");
        assert!(word_at("a  b", 2).is_empty());
    }
}
