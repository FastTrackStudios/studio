//! What a field open on the page (a chord, words, a name) is typed into by
//! finger: a real text field, so the phone's keyboard comes up. The page's
//! own field does the work, told key by key what changed here.

use dioxus::prelude::*;
use notation_view::gesture::{Entry, Typing};
use notation_view::keys::Held;

use crate::state::Keyflow;
use crate::touch_bar::Key;

/// The keys that make `had` into `now`: back over what went, then what came,
/// a phone's curly quotes straight.
#[must_use]
pub fn keys_between(had: &str, now: &str) -> Vec<String> {
    let same = had.chars().zip(now.chars()).take_while(|(a, b)| a == b).count();
    let gone = had.chars().count() - same;
    let straight = |c: char| match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        '\u{a0}' => ' ',
        c => c,
    };
    std::iter::repeat_n("Backspace".to_owned(), gone)
        .chain(now.chars().skip(same).map(|c| straight(c).to_string()))
        .collect()
}

/// `typing`'s field, and the keys that write it or leave it.
#[component]
pub fn TypingLine(typing: Typing) -> Element {
    let keyflow: Keyflow = use_context();
    let Typing { entry, text, selected } = typing;
    let mut shown = use_signal(|| text.clone());
    use_effect(use_reactive!(|text| {
        if *shown.peek() != text {
            shown.set(text);
        }
    }));
    let press = move |name: &str| {
        let _ = keyflow.keys().type_key(name, Held::default());
    };
    let capitals = if matches!(entry, Entry::Chord | Entry::Retype | Entry::Key) {
        "characters"
    } else {
        "none"
    };
    rsx! {
        div {
            "data-touch-typing": "{entry.name()}",
            style: "flex:none; z-index:3; display:flex; align-items:center; gap:4px; padding:4px 8px calc(4px + env(safe-area-inset-bottom, 0px)); box-sizing:border-box; background:#1b1c20; border-top:1px solid rgba(255,255,255,0.12); color:#EDEDEF;",
            input {
                r#type: "text",
                aria_label: "{entry.name()}",
                placeholder: "{entry.name()}",
                autocapitalize: capitals,
                autocomplete: "off",
                "autocorrect": "off",
                spellcheck: "false",
                enterkeyhint: "done",
                value: "{shown}",
                // 16 px: smaller, Safari zooms the page to it.
                style: "flex:1 1 0; min-width:0; height:44px; box-sizing:border-box; padding:0 12px; border-radius:9px; border:none; outline:none; background:rgba(255,255,255,0.09); color:inherit; font:600 17px system-ui, sans-serif;",
                onmounted: move |event: MountedEvent| async move {
                    let _ = event.set_focus(true).await;
                },
                oninput: move |event: FormEvent| {
                    let now = event.value();
                    let had = shown.peek().clone();
                    // All of it selected on the page: one key takes it away.
                    let had = if selected {
                        press("Backspace");
                        String::new()
                    } else {
                        had
                    };
                    for name in keys_between(&had, &now) {
                        press(&name);
                    }
                    // A space alone went on to the next beat or note: the field starts again.
                    shown.set(if now.trim().is_empty() { String::new() } else { now });
                },
                // Its keys are its own; these are the page's field's.
                onkeydown: move |event: KeyboardEvent| {
                    event.stop_propagation();
                    let name = event.key().to_string();
                    if ["Enter", "Escape", "Tab"].contains(&name.as_str()) {
                        event.prevent_default();
                        press(&name);
                    }
                },
            }
            div { style: "flex:none; width:104px; display:flex;",
                Key { mark: "typing-leave", says: "Leave it", lit: false, icon: crate::touch_bar::LEAVE, onpress: move |()| press("Escape") }
                Key { mark: "typing-write", says: "Write it", lit: true, icon: crate::touch_bar::WRITE, onpress: move |()| press("Enter") }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_typed_by_touch_is_the_keys_that_make_it() {
        assert_eq!(keys_between("Am", "Am7"), ["7"]);
        assert_eq!(keys_between("Am7", "Am"), ["Backspace"]);
        assert_eq!(keys_between("Amj", "Amaj7"), ["Backspace", "a", "j", "7"]);
        assert_eq!(keys_between("don", "don\u{2019}t"), ["'", "t"]);
        assert!(keys_between("G", "G").is_empty());
    }
}
