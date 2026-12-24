//! The Keyflow editor pane.
//!
//! The real editor, with Keyflow wired in as a *language*: syntax
//! decorations, IDE diagnostics, and hover; a Vim toggle. No command
//! palette: `/` is a beat in a chart. The resolved-chord overlays are off — they annotate every
//! chord at once, which is a lot of text laid across text someone is
//! trying to write.
//!
//! Host-neutral: it reads no browser storage and touches no DOM, so it
//! mounts the same in the keyflow site and in a Blitz window. What a host
//! owns comes in through props — whether Vim is on (and where that is
//! remembered), extra decorations (collaborators' carets), a transaction
//! sink (a shared document), header controls.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::PoisonError;

use dioxus::prelude::*;
use editor_view::editor_state::{
    Changes, EditorState, HoverSource, Keymap, Selection, TransactionSpec, commands,
};
use editor_view::{DecorationSource, EDITOR_CSS, Editor, TransactionEvent, WordAt, dispatch_spec};
use futures_util::StreamExt;

use super::control::{self, Command, Control};
use super::style::PANE_CSS;
use crate::lang::{HighlightTheme, highlight_css, keyflow_decorations, keyflow_hover};

/// A hover source for [`KeyflowEditor`]: the same function is the same
/// hover (compared by address, as a prop must be).
#[derive(Clone, Copy)]
pub struct Hover(pub HoverSource);

impl PartialEq for Hover {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// An editable Keyflow buffer.
///
/// Owns its `EditorState` unless given one, and mirrors the text out
/// through `on_change`, so the caller can drive a preview without knowing
/// about editor internals.
///
/// Mount it in a box with a height: the pane fills its parent
/// (`height: 100%`) and scrolls inside.
#[component]
pub fn KeyflowEditor(
    /// Initial chart source. Read once; `key` the component to start over.
    initial: String,
    /// Fired with the full text whenever it changes.
    on_change: EventHandler<String>,
    /// Optional aside for the pane header — "Opened from a link", say.
    #[props(default)]
    note: Option<String>,
    /// Controls for the pane header, to the left of the Vim toggle.
    ///
    /// A slot rather than a `save: bool`, because what belongs to a
    /// buffer is different in each screen that shows one. The pane should
    /// not know which of those it is inside.
    #[props(default)]
    actions: Option<Element>,
    /// The buffer, when the host owns it — a shared chart whose session
    /// writes remote edits into it. Absent, the editor owns its own,
    /// seeded from `initial`.
    #[props(default)]
    state: Option<Signal<EditorState>>,
    /// Whether Vim (modal) editing is on.
    ///
    /// With `on_vim`, this is controlled: the toggle reports the new value
    /// and the host passes it back here (and remembers it wherever it
    /// remembers things). Without `on_vim`, the pane keeps its own, seeded
    /// from this. Off by default: to someone who did not choose it, Normal
    /// mode is a text box that ignores typing.
    #[props(default)]
    vim: bool,
    /// Fired with the new value when the Vim toggle is pressed.
    #[props(default)]
    on_vim: Option<EventHandler<bool>>,
    /// Decorations drawn over Keyflow's own — other people's carets on a
    /// shared chart, say. Run on every decoration pass; signals read
    /// inside it re-run the pass when they change.
    #[props(default)]
    extra_decorations: Option<DecorationSource>,
    /// The editor's transaction sink: every edit and selection change,
    /// synchronously, before any effect runs — how a shared document
    /// stays in step with the buffer.
    #[props(default)]
    on_transaction: Option<EventHandler<TransactionEvent>>,
    /// Syntax colours supplied by the host; changing them restyles the editor.
    #[props(default)]
    highlight_theme: Option<HighlightTheme>,
    /// Emit the editor's stylesheets — editor-view's `EDITOR_CSS` and the
    /// pane chrome ([`PANE_CSS`](super::PANE_CSS)) — as `<style>`
    /// elements. On by default; a host that ships both in its own sheet
    /// turns this off. The highlight colours are always emitted.
    #[props(default = true)]
    stylesheet: bool,
    /// Reaches this editor from outside the UI thread: [`set_text`](super::set_text),
    /// [`focus`](super::focus) and [`state`](super::state) find it by this id
    /// while it is mounted. Read at mount. Absent, the editor is not reachable.
    #[props(default)]
    id: Option<String>,
    /// What hovering the text says; Keyflow's own (`keyflow_hover`) when
    /// absent. A host wraps it to know where the pointer is in the text.
    #[props(default)]
    hover: Option<Hover>,
    /// Whether the text has the keyboard, for a host that routes keys of
    /// its own (a key the editor's keymap takes still reaches the host).
    /// The editor writes it; a host may clear it when focus moves to
    /// something else of its own. Starts as the editor does: `true` on
    /// native, where it takes focus as it mounts.
    #[props(default)]
    focused: Option<Signal<bool>>,
    /// Escape pressed with nothing in the editor to close and Vim off: the
    /// host may take the keyboard back.
    #[props(default)]
    on_leave: Option<EventHandler<()>>,
) -> Element {
    let own = use_signal(|| EditorState::new(initial));
    let state = state.unwrap_or(own);

    // The host's sink and decorations, read through a cell so the props
    // the editor itself sees are built ONCE. A new callback or source per
    // render handed the editor a new prop mid-typing on every presence
    // update; a cell is not a signal, so reading it subscribes to nothing.
    let sink = use_hook(|| Rc::new(RefCell::new(None::<EventHandler<TransactionEvent>>)));
    *sink.borrow_mut() = on_transaction;
    let extra = use_hook(|| Rc::new(RefCell::new(None::<DecorationSource>)));
    if *extra.borrow() != extra_decorations {
        *extra.borrow_mut() = extra_decorations;
    }
    let forward = use_hook(|| {
        let sink = sink.clone();
        Callback::new(move |event: TransactionEvent| {
            let host = *sink.borrow();
            if let Some(host) = host {
                host.call(event);
            }
        })
    });
    let on_transaction = on_transaction.map(|_| forward);
    let decorations = use_hook(|| {
        let extra = extra.clone();
        DecorationSource::new(move |st: &EditorState| {
            let mut out = keyflow_decorations(st);
            if let Some(more) = extra.borrow().as_ref() {
                out.extend(more.run(st));
                // At one start, the longer first: it's the outer mark, and
                // a host's mark over several words (a selection) isn't
                // lost to the word it starts on.
                out.sort_by_key(|d| (d.from, std::cmp::Reverse(d.to)));
            }
            out
        })
    });

    let keymap = use_hook(chart_keymap);

    // What the control API reads and asks for. The editor writes `focused`,
    // and bumping `focus_req` asks it to take focus. They are the host's to
    // hold, so they live here and not inside the editor.
    let own_focus = use_signal(|| cfg!(feature = "native"));
    let focused = focused.unwrap_or(own_focus);
    let mut focus_req = use_signal(|| 0u64);

    // Registered for as long as the editor is mounted, when it has an id. The
    // drain task applies queued commands on the UI thread. It is spawned, not
    // a `use_future`, so the reads it makes are not tracked, and it runs
    // whether or not the editor has focus.
    let handle = use_hook(move || {
        let id = id?;
        let (handle, mut queue) = Control::register(&id);
        spawn(async move {
            while let Some(command) = queue.next().await {
                match command {
                    Command::SetText(text) => {
                        let len = state.peek().doc.len();
                        let spec = TransactionSpec::new()
                            .changes(Changes::replace(0..len, text.as_str()))
                            .selection(Selection::caret(text.len()));
                        dispatch_spec(state, spec, Some(forward));
                    }
                    Command::Focus => *focus_req.write() += 1,
                    Command::SetOffset(offset) => {
                        let len = state.peek().doc.len();
                        let spec =
                            TransactionSpec::new().selection(Selection::caret(offset.min(len)));
                        dispatch_spec(state, spec, Some(forward));
                    }
                    Command::SetLineCol { line, col } => {
                        let text = state.peek().doc.to_string();
                        let offset = super::control::line_col_offset(&text, line, col);
                        let spec = TransactionSpec::new().selection(Selection::caret(offset));
                        dispatch_spec(state, spec, Some(forward));
                    }
                }
            }
        });
        Some(Rc::new(handle))
    });

    // The snapshot the control API reads, brought up to date after each
    // render. The reads here are tracked, so a change to the text or to focus
    // publishes it.
    let snapshot = handle.as_ref().map(|h| h.snapshot.clone());
    use_effect(move || {
        let Some(snapshot) = &snapshot else { return };
        let buf = state.read();
        *snapshot.lock().unwrap_or_else(PoisonError::into_inner) = control::EditorState {
            text: buf.doc.to_string(),
            cursor: buf.selection.primary().head,
            focused: focused(),
        };
    });

    let mut own_vim = use_signal(|| vim);
    let vim_on = if on_vim.is_some() { vim } else { own_vim() };
    let vim_state = use_signal(editor_vim::VimState::new);
    // `None` is what actually disables it — the `Editor` takes an
    // `Option<Signal<VimState>>` and plain editing is the absent case.
    let vim_signal = vim_on.then_some(vim_state);

    // Mirror the text out. `use_effect` and not the transaction sink,
    // because the caller wants the resulting *text*, and a host-owned
    // buffer can change without a local transaction (a remote edit).
    use_effect(move || {
        on_change.call(state.read().doc.to_string());
    });

    let css = highlight_css(&highlight_theme.unwrap_or_else(HighlightTheme::default_dark));

    rsx! {
        if stylesheet {
            style { dangerous_inner_html: EDITOR_CSS }
            style { dangerous_inner_html: PANE_CSS }
        }
        style { dangerous_inner_html: "{css}" }

        div { class: "kf-code-editor",
            // A plain key typed here is the text's, whether the editor or
            // its keymap took it (Enter, a push's quote): it never goes on
            // to the host's own keys; nor do the text's clipboard keys
            // (select all, copy, cut, paste). Other Ctrl, Alt and Cmd keys do.
            onkeydown: move |event: KeyboardEvent| {
                let held = event.modifiers();
                let command = held.ctrl() || held.meta();
                let clipboard = command && !held.alt() && matches!(event.key().to_string().to_lowercase().as_str(), "a" | "c" | "v" | "x");
                if clipboard || !(command || held.alt()) {
                    event.stop_propagation();
                }
                // A popup the editor closed with it has kept its default.
                if event.key().to_string() == "Escape" && !vim_on && event.default_action_enabled()
                    && let Some(leave) = on_leave
                {
                    leave.call(());
                }
            },
            div {
                class: "kf-code-editor-pane",
                // In a browser the pane is what scrolls (by hand, and to the
                // bar selected on the page); on Blitz the editor itself does.
                style: if cfg!(target_arch = "wasm32") { "overflow-y:auto;" },
                div { class: "kf-code-editor-frame",
                    Editor {
                        state,
                        keymap: keymap.clone(),
                        decorations: decorations.clone(),
                        hover: hover.map_or(keyflow_hover as HoverSource, |hover| hover.0),
                        vim: vim_signal,
                        on_transaction,
                        focused: Some(focused),
                        focus_request: Some(focus_req),
                        // The page beside it moves its caret too, and keeps
                        // the keys when it does.
                        takes_focus: false,
                        // A chart is drawn as it's written.
                        text_mouse: chord_at as WordAt,
                    }
                }
            }
            div { class: "kf-pane-foot",
                if let Some(n) = note {
                    span { class: "kf-note", "{n}" }
                }
                span { class: "kf-pane-spacer" }
                if let Some(actions) = actions {
                    {actions}
                }
                button {
                    class: if vim_on { "kf-button kf-button-on" } else { "kf-button" },
                    // The foot: small indicators under the text, out of its way.
                    // The control says what it toggles, and its state
                    // says whether it is on — a button labelled "Vim: off"
                    // reads as a button that turns vim off.
                    "aria-pressed": if vim_on { "true" } else { "false" },
                    title: "Modal editing. Esc for Normal mode, i to insert.",
                    onclick: move |_| {
                        let next = !vim_on;
                        match on_vim {
                            Some(on_vim) => on_vim.call(next),
                            None => own_vim.set(next),
                        }
                    },
                    "Vim"
                }
            }
        }
    }
}

/// The word round `at` (a chord with all its marks is one: spaces and bar
/// lines end it), or nothing at `at` between two spaces.
fn chord_at(text: &str, at: usize) -> std::ops::Range<usize> {
    let ends = |c: char| c.is_whitespace() || c == '|';
    let at = at.min(text.len());
    let start = text[..at].rfind(ends).map_or(0, |space| space + text[space..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(ends).map_or(text.len(), |space| at + space);
    start..end
}

/// The bindings a chart buffer gets: select all, and Enter, Backspace and
/// Delete as plain text does them. A chart isn't Markdown: no bold, list,
/// heading or link keys (a host's own Ctrl keys, the palette's, the
/// chart's, reach it), Enter after a line starting `>` (an accent) is a
/// new line, not a quote carried on, and `'` (a push) comes alone.
fn chart_keymap() -> Keymap {
    Keymap::new()
        .with("Mod-a", |s: &_| commands::select_all(s))
        .with("Enter", |s: &_| commands::insert_newline(s))
        // A push (`'G`), never a quote: no closing one put after it.
        .with("'", |s: &EditorState| {
            let p = s.selection.primary();
            Some(TransactionSpec::new().changes(Changes::replace(p.from()..p.to(), "'")))
        })
        .with("Backspace", |s: &_| commands::delete_backward(s))
        .with("Delete", |s: &_| commands::delete_forward(s))
}

#[cfg(test)]
mod tests {
    use super::chord_at;

    #[test]
    fn a_word_is_a_chord_with_its_marks() {
        let text = "VS 4\n| 'F#m7/A . | é7";
        let chord = text.find("'F").expect("the chord");
        for at in [chord, chord + 3, chord + 7] {
            assert_eq!(&text[chord_at(text, at)], "'F#m7/A", "from {at}");
        }
        assert_eq!(&text[chord_at(text, text.len())], "é7");
        assert_eq!(&text[chord_at(text, 0)], "VS");
        assert!(chord_at("a  b", 2).is_empty());
    }
}
