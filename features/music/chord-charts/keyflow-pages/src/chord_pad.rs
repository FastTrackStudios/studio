//! The chord pad: a root, a quality, what's over it and a bass, each press
//! written on the selected beat at once and lit from what's written there.

use dioxus::prelude::*;
use keyflow_lang::edit::chords;

use crate::state::Keyflow;
use crate::touch_bar::{Key, Line};
use crate::touch_edit::{is_on, quality, rooted, signed};

/// Whole qualities, as written and as the key says them.
pub(crate) const QUALITIES: [(&str, &str); 9] = [
    ("m", "m"),
    ("7", "7"),
    ("maj7", "maj7"),
    ("m7", "m7"),
    ("sus4", "sus4"),
    ("sus2", "sus2"),
    ("dim", "dim"),
    ("aug", "aug"),
    ("m7b5", "ø"),
];
/// What goes over them.
pub(crate) const EXTENSIONS: [(&str, &str); 8] = [
    ("6", "6"),
    ("9", "9"),
    ("11", "11"),
    ("13", "13"),
    ("add9", "add9"),
    ("b9", "♭9"),
    ("#9", "♯9"),
    ("#11", "♯11"),
];

#[component]
pub fn ChordPad() -> Element {
    let keyflow: Keyflow = use_context();
    let mut touch = keyflow.touch;
    let page = keyflow.last_page.read().clone();
    let symbol = keyflow
        .chord_at()
        .and_then(|(bar, beat)| notation_view::touch::chord_on(page.bar(bar)?, beat));
    let bass = touch().bass;
    // Another beat: its root first again.
    let at = keyflow.chord_at();
    use_effect(use_reactive!(|at| {
        let _ = at;
        if touch.peek().bass {
            touch.write().bass = false;
        }
    }));
    let (root, had, under) = symbol
        .as_deref()
        .and_then(chords::parts)
        .map(|(_, root, quality, under)| (root.to_owned(), quality.to_owned(), under.trim_start_matches('/').to_owned()))
        .unwrap_or_default();
    let shown = if bass { under.clone() } else { root.clone() };
    let bare = shown.trim_matches(|c| matches!(c, '#' | 'b')).to_owned();
    let roots = if page.in_numbers() {
        ["1", "2", "3", "4", "5", "6", "7"]
    } else {
        ["C", "D", "E", "F", "G", "A", "B"]
    };
    let write = move |chord: Option<String>, else_say: &str| match chord {
        Some(chord) => keyflow.write_chord(chord),
        None => {
            let mut said = keyflow.said;
            said.set(Some(else_say.to_owned()));
        }
    };
    rsx! {
        Line {
            for name in roots {
                {
                    let symbol = symbol.clone();
                    rsx! {
                        Key { key: "{name}", mark: "root-{name}", says: name, lit: bare == name, strong: true, onpress: move |()| {
                            write(rooted(symbol.as_deref(), name, bass), "Press the chord's root first");
                        } }
                    }
                }
            }
            for (sign, says) in [('b', "♭"), ('#', "♯")] {
                {
                    let symbol = symbol.clone();
                    rsx! {
                        Key { key: "{sign}", mark: "sign-{says}", says, lit: shown.contains(sign), onpress: move |()| {
                            write(symbol.as_deref().and_then(|symbol| signed(symbol, sign, bass)), "Press the chord's root first");
                        } }
                    }
                }
            }
        }
        for (row, keys) in [&QUALITIES[..], &EXTENSIONS[..]].into_iter().enumerate() {
            Line { key: "{row}",
                for (written, says) in keys.iter().copied() {
                    {
                        let (symbol, now) = (symbol.clone(), quality(&had, written));
                        let lit = is_on(&had, written);
                        rsx! {
                            Key { key: "{written}", mark: "quality-{written}", says, lit, onpress: move |()| {
                                write(symbol.as_deref().and_then(|symbol| chords::with_quality(symbol, &now)), "Press the chord's root first");
                            } }
                        }
                    }
                }
                if row == 1 {
                    Key { mark: "bass", says: if under.is_empty() { "/".to_owned() } else { format!("/{}", crate::theory::shown(&under)) }, lit: bass || !under.is_empty(), onpress: move |()| {
                        let had = (keyflow.chord_at()).and_then(|(bar, beat)| notation_view::touch::chord_on(keyflow.last_page.peek().bar(bar)?, beat));
                        let bare = had.as_deref().and_then(|symbol| symbol.split_once('/')).map(|(over, _)| over.to_owned());
                        match bare {
                            // One there, and not being chosen: taken off.
                            Some(over) if !bass => keyflow.write_chord(over),
                            _ => touch.write().bass = !bass,
                        }
                    } }
                }
            }
        }
    }
}
