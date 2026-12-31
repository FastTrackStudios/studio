//! A panel that lists something: its head (what it is, a filter, which
//! ones, how many), its columns' names and its rows. Every manager and bay
//! is made of these, so they filter and pick alike.

use dioxus::prelude::*;

use crate::Field;

/// Whether every word of `words` is in one of `said`, ignoring case: what a
/// list's filter keeps. All of them for no words.
#[must_use]
pub fn matches(words: &str, said: &[&str]) -> bool {
    let said: Vec<String> = said.iter().map(|text| text.to_lowercase()).collect();
    words
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|word| said.iter().any(|text| text.contains(&word)))
}

/// `12 tracks`, or `3 of 12 tracks` while a filter hides some.
#[must_use]
pub fn counted(shown: usize, all: usize, what: &str) -> String {
    if shown == all {
        format!("{all} {what}")
    } else {
        format!("{shown} of {all} {what}")
    }
}

/// A list's head: its title and filter, then which ones (`children`: a row
/// of [`Choices`](crate::Choices), a button) and how many.
#[component]
pub fn ListHead(
    #[props(into)] title: String,
    /// The filter is found by it (`data-list-filter`).
    #[props(into)]
    mark: String,
    /// What the filter finds by.
    #[props(into)]
    hint: String,
    words: String,
    onwords: EventHandler<String>,
    #[props(into)] count: String,
    children: Element,
) -> Element {
    rsx! {
        div { class: "fts-w-list-head",
            span { class: "fts-w-list-title", "{title}" }
            Field {
                style: "flex:0 1 220px;",
                "data-list-filter": "{mark}",
                placeholder: hint,
                value: words,
                oninput: onwords,
            }
            {children}
            span { class: "fts-w-list-count", "{count}" }
        }
    }
}

/// A row of a list, told the keys held over a press.
#[component]
pub fn ListRow(
    #[props(default)] picked: bool,
    /// Its own class beside the row's, for its columns.
    #[props(into, default)]
    look: String,
    onpress: EventHandler<Modifiers>,
    onopen: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let picked = if picked { " picked" } else { "" };
    rsx! {
        div {
            class: "fts-w-line {look}{picked}",
            onclick: move |event| onpress.call(event.modifiers()),
            ondoubleclick: move |_| if let Some(open) = onopen { open.call(()) },
            ..attributes,
            {children}
        }
    }
}
