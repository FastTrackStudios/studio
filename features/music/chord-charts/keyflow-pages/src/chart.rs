//! The chart as Keyflow draws it, here and inside Session: the engraved
//! page (`notation_view::EngravedPage`) of a chart's text moved by a
//! person's transpose, the bar playing lit and followed, a press on a bar
//! going there; and the bar of what a reader chooses (part, transpose).
//!
//! As written (no transpose) the page is the one given and edits go to
//! `execute`; moved, the page is drawn again from the moved text and is
//! read only, since an edit there would land in the wrong key.

use chart::{ChartAction, ChartPage};
use dioxus::prelude::*;
use tempo_map::TempoMap;

use crate::model::{Reading, key_moved, key_of, transposed};

/// A song's chart at `width`, moved by `transpose` semitones; `playhead`
/// seconds (negative: none); `on_seek` a bar pressed; `execute` an edit
/// (none: read only). `stand`, `quiet`, `bleed`: as `EngravedPage`'s.
#[component]
pub fn ChartSheet(
    title: String,
    text: String,
    page: ChartPage,
    tempo: TempoMap,
    width: f32,
    #[props(default)] transpose: i8,
    #[props(default = -1.0)] playhead: f64,
    #[props(default)] on_seek: Option<EventHandler<f64>>,
    #[props(default)] execute: Option<Callback<ChartAction, Result<(), String>>>,
    #[props(default)] stand: bool,
    #[props(default)] quiet: bool,
    #[props(default)] bleed: bool,
) -> Element {
    let moved = transpose != 0;
    let shown_text = if moved { transposed(&text, transpose) } else { text };
    let shown_page = if moved {
        chart_editing::page_of(&shown_text, &tempo, &title).unwrap_or(page)
    } else {
        page
    };
    let refuse = use_callback(|_: ChartAction| Err::<(), String>("Set the transpose back to the written key to edit the chart".to_owned()));
    let execute = match execute {
        Some(execute) if !moved => execute,
        _ => refuse,
    };
    rsx! {
        notation_view::EngravedPage {
            reading: moved,
            stand,
            quiet,
            bleed,
            song: title,
            text: shown_text,
            page: shown_page,
            execute,
            width: Some(width),
            playhead,
            onseek: move |seconds: f64| {
                if let Some(on_seek) = on_seek {
                    on_seek.call(seconds);
                }
            },
        }
    }
}

/// The key a chart's `text` reads in once moved by `transpose`: "G", "A
/// (+2)"; none when the chart has no key, written or inferred.
#[must_use]
pub fn key_label(text: &str, transpose: i8) -> Option<String> {
    let written = key_of(text)?;
    if transpose == 0 {
        return Some(written.short_name());
    }
    let moved = key_moved(&written, transpose)?;
    Some(format!("{} ({transpose:+})", moved.short_name()))
}

/// What a reader chooses for the chart open: its part (one chip a chart of
/// the song) and its transpose (− the key +). `parts` empty: no chips.
#[component]
pub fn ReadingBar(
    reading: Signal<Reading>,
    parts: Vec<String>,
    written_in: Option<String>,
    #[props(default)] children: Element,
) -> Element {
    let mut reading = reading;
    let now = reading();
    rsx! {
        div { class: "kf-tools", "data-keyflow-tools": "",
            for (at, label) in parts.iter().enumerate() {
                button {
                    key: "{at}",
                    class: "kf-chip",
                    "aria-pressed": "{now.part == at}",
                    "data-keyflow-part": "{label}",
                    onclick: move |_| reading.set(Reading { part: at, ..reading() }),
                    "{label}"
                }
            }
            div { class: "kf-spacer" }
            button { class: "kf-round", "aria-label": "Transpose down", "data-keyflow-transpose": "down", onclick: move |_| reading.set(reading().transposed(-1)), "−" }
            span { class: "kf-key", "data-keyflow-key": "{written_in.clone().unwrap_or_default()}", {written_in.clone().unwrap_or_else(|| "No key".to_owned())} }
            button { class: "kf-round", "aria-label": "Transpose up", "data-keyflow-transpose": "up", onclick: move |_| reading.set(reading().transposed(1)), "+" }
            {children}
        }
    }
}
