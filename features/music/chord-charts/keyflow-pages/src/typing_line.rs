//! What a field open on the page (a chord, words, a name) is typed into by
//! finger: a real text field, so the phone's keyboard comes up. The page's
//! own field does the work, told key by key what changed here.

use app_shell::ui::Icon;
use chart::VERSES;
use dioxus::prelude::*;
use notation_view::gesture::{Entry, Typing};
use notation_view::keys::Held;

use crate::state::Keyflow;
use crate::touch_bar::{BACK, DOWN, Key, ON, SIDE, UP};

/// A key beside a field: its mark, what it's called, the key it presses with
/// Shift or without, and its picture when it isn't its name.
type Beside = (&'static str, &'static str, (&'static str, bool), Option<Icon>);

/// What a phone's keyboard lacks or hides for `entry`, in the order the
/// thumb goes: back, what's written between, on.
fn beside(entry: Entry) -> Vec<Beside> {
    let back = ("typing-back", "The one before", (" ", true), Some(BACK));
    let on = ("typing-on", "The next one", (" ", false), Some(ON));
    let signs = [
        ("typing-flat", "\u{266d}", ("b", false), None),
        ("typing-sharp", "\u{266f}", ("#", false), None),
        ("typing-slash", "/", ("/", false), None),
    ];
    match entry {
        Entry::Syllable(spot) => {
            let above = (spot.verse > 1).then_some(("typing-verse-above", "The verse above", ("ArrowUp", false), Some(UP)));
            let below = (spot.verse < VERSES).then_some(("typing-verse-below", "The verse below", ("ArrowDown", false), Some(DOWN)));
            let between = [
                ("typing-hyphen", "Hyphen", ("-", false), None),
                ("typing-hold", "Hold", ("_", false), None),
            ];
            std::iter::once(back).chain(between).chain(above).chain(below).chain([on]).collect()
        }
        Entry::Chord => std::iter::once(back).chain(signs).chain([on]).collect(),
        Entry::Retype => signs.into(),
        Entry::Frets => vec![
            ("typing-silent", "x", ("x", false), None),
            ("typing-dash", "\u{2013}", ("-", false), None),
        ],
        _ => Vec::new(),
    }
}

/// The keys beside `entry`'s field that show in `room`: all of them on a row
/// over the field, or where there's no room for that row, those pressed
/// between any two words, at the field's two ends, and the others in their
/// place once asked for (`rest`).
fn shown_in(entry: Entry, room: Option<f64>, rest: bool) -> (Vec<Beside>, bool) {
    let keys = beside(entry);
    let one_row = room.is_some_and(|room| room < 2.0 * SIDE);
    if !one_row {
        return (keys, false);
    }
    let often = |mark: &str| ["typing-back", "typing-hyphen", "typing-on"].contains(&mark);
    (keys.into_iter().filter(|(mark, ..)| often(mark) != rest).collect(), true)
}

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

/// What the field holds once `now` came of typing over all of `had`, selected
/// on the page. A browser's field has it selected too; one that can't select
/// was typed into after it.
fn typed_over<'a>(had: &str, now: &'a str) -> &'a str {
    if cfg!(target_arch = "wasm32") {
        return now;
    }
    now.strip_prefix(had).filter(|rest| !rest.is_empty()).unwrap_or(now)
}

/// Selects all of the field, once it shows the text sent.
#[cfg(target_arch = "wasm32")]
const SELECT: &str = r#"
    const text = await dioxus.recv();
    for (let frame = 0; frame < 10; frame++) {
        const field = document.querySelector("[data-touch-typing] input");
        if (field?.value === text) { field.setSelectionRange(0, text.length); break; }
        await new Promise((drawn) => requestAnimationFrame(drawn));
    }
"#;

/// `typing`'s field, and the keys that write it or leave it, in `room` when
/// it's given: whole rows, the field always.
#[component]
pub fn TypingLine(typing: Typing, #[props(default)] room: Option<f64>) -> Element {
    let keyflow: Keyflow = use_context();
    let Typing { entry, text, selected } = typing;
    let mut shown = use_signal(|| text.clone());
    // On to another place: what's typed there, though it's the same word.
    use_effect(use_reactive!(|entry, text| {
        let _ = entry;
        if *shown.peek() != text {
            shown.set(text);
        }
    }));
    // Selected on the page is selected here: typing replaces it.
    #[cfg(target_arch = "wasm32")]
    use_effect(use_reactive!(|entry, text, selected| {
        let _ = entry;
        if selected {
            let _ = document::eval(SELECT).send(text);
        }
    }));
    // A field over it closed (a chart's name): this one is typed in again.
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    use_effect(move || {
        if keyflow.naming.read().is_none()
            && !*keyflow.transposing.read()
            && let Some(field) = field.read().clone()
        {
            spawn(async move {
                let _ = field.set_focus(true).await;
            });
        }
    });
    let press = move |name: &str| {
        let _ = keyflow.keys().type_key(name, Held::default());
    };
    // A root in capitals and what follows it not: `Dm`. A degree's `b` is a flat.
    let capitals = if matches!(entry, Entry::Chord | Entry::Retype | Entry::Key) && !keyflow.last_page.peek().in_numbers() {
        "words"
    } else {
        "none"
    };
    let sideways = keyflow.sideways();
    let mut rest = use_signal(|| false);
    let (keys, one_row) = shown_in(entry, room.filter(|_| !sideways), rest());
    let more = one_row && !shown_in(entry, room, true).0.is_empty();
    let resting = more && rest();
    let (before, after): (Vec<_>, Vec<_>) = keys
        .into_iter()
        .partition(|(mark, ..)| !one_row || !["typing-hyphen", "typing-on"].contains(mark));
    // The field's own two keys: in one row with back and on, only the one that writes.
    let leaves = !one_row || resting || before.is_empty();
    let ends = if one_row {
        SIDE * (after.len() + 1 + usize::from(leaves)) as f64
    } else {
        104.0
    };
    let row = if sideways {
        format!("flex:0 0 {}px;", before.len() * 64)
    } else if one_row {
        format!("flex:0 0 {}px;", SIDE * (before.len() + usize::from(more)) as f64)
    } else {
        "flex:1 0 100%;".into()
    };
    let wraps = if sideways || one_row { "nowrap" } else { "wrap" };
    rsx! {
        div {
            "data-touch-typing": "{entry.name()}",
            style: "flex:none; z-index:3; display:flex; flex-wrap:{wraps}; align-items:center; padding-bottom:env(safe-area-inset-bottom, 0px); box-sizing:border-box; background:#1b1c20; color:#EDEDEF;",
            if !before.is_empty() {
                div {
                    style: "{row} display:flex;",
                    // A key pressed leaves the field its focus, and the phone its keyboard.
                    onmousedown: move |event: MouseEvent| event.prevent_default(),
                    onpointerdown: move |event| crate::touch_bar::keeps_keyboard(&event),
                    if more {
                        Key { mark: "typing-more", says: "More keys", lit: resting, icon: crate::touch_bar::MORE, onpress: move |()| rest.toggle() }
                    }
                    for (mark, says, (name, shift), icon) in before {
                        Key { key: "{mark}", mark, says, lit: false, icon,
                            onpress: move |()| {
                                let _ = keyflow.keys().type_key(name, Held { shift, ..Held::default() });
                            },
                        }
                    }
                }
            }
            input {
                r#type: "text",
                aria_label: "{entry.name()}",
                placeholder: "{entry.name()}",
                autocapitalize: capitals,
                autocomplete: "off",
                "autocorrect": "off",
                spellcheck: "false",
                enterkeyhint: "done",
                inputmode: if entry == Entry::Frets { "numeric" } else { "text" },
                value: "{shown}",
                // 16 px: smaller, Safari zooms the page to it.
                style: "flex:1 1 0; min-width:0; height:44px; box-sizing:border-box; padding:0 14px; border:none; border-top:1px solid {crate::touch_bar::HAIR}; outline:none; background:transparent; color:inherit; font:600 17px system-ui, sans-serif;",
                onmounted: move |event: MountedEvent| field.set(Some(event.data())),
                oninput: move |event: FormEvent| {
                    let mut now = event.value();
                    let had = shown.peek().clone();
                    // All of it selected on the page: one key takes it away.
                    let had = if selected {
                        press("Backspace");
                        now = typed_over(&had, &now).to_owned();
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
            div {
                style: "flex:none; width:{ends}px; display:flex;",
                onmousedown: move |event: MouseEvent| event.prevent_default(),
                onpointerdown: move |event| crate::touch_bar::keeps_keyboard(&event),
                for (mark, says, (name, shift), icon) in after {
                    Key { key: "{mark}", mark, says, lit: false, icon,
                        onpress: move |()| {
                            let _ = keyflow.keys().type_key(name, Held { shift, ..Held::default() });
                        },
                    }
                }
                if leaves {
                    Key { mark: "typing-leave", says: "Leave it", lit: false, icon: crate::touch_bar::LEAVE, onpress: move |()| press("Escape") }
                }
                Key { mark: "typing-write", says: "Write it", lit: true, icon: crate::touch_bar::WRITE, onpress: move |()| press("Enter") }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notation_view::syllables::Spot;

    #[test]
    fn the_keys_beside_a_field_are_what_its_entry_needs() {
        let marks = |entry| beside(entry).into_iter().map(|(mark, ..)| mark).collect::<Vec<_>>();
        let verse = |verse| {
            marks(Entry::Syllable(Spot {
                bar: 1,
                verse,
                ..Spot::default()
            }))
        };
        assert_eq!(
            verse(1),
            ["typing-back", "typing-hyphen", "typing-hold", "typing-verse-below", "typing-on"]
        );
        assert!(verse(2).contains(&"typing-verse-above"));
        assert!(!verse(VERSES).contains(&"typing-verse-below"), "no verse after the last");
        assert_eq!(marks(Entry::Frets), ["typing-silent", "typing-dash"]);
        assert!(marks(Entry::Cue).is_empty());
    }

    #[test]
    fn a_short_room_keeps_the_field_with_back_and_on() {
        let marks = |entry, room| {
            let (keys, one_row) = shown_in(entry, room, false);
            (keys.into_iter().map(|(mark, ..)| mark).collect::<Vec<_>>(), one_row)
        };
        let words = Entry::Syllable(Spot::default());
        assert_eq!(marks(words, None).0.len(), beside(words).len());
        assert_eq!(marks(words, Some(88.0)), marks(words, None), "two whole rows");
        assert_eq!(marks(words, Some(87.0)), (vec!["typing-back", "typing-hyphen", "typing-on"], true));
        assert_eq!(marks(words, Some(44.0)), (vec!["typing-back", "typing-hyphen", "typing-on"], true));
        assert_eq!(marks(Entry::Cue, Some(44.0)), (Vec::new(), true));
        // The others are a press away: none is lost.
        let others = shown_in(words, Some(44.0), true).0.len();
        assert_eq!(others + marks(words, Some(44.0)).0.len(), beside(words).len());
    }

    #[test]
    fn typed_over_a_field_that_cant_select_the_old_is_gone() {
        assert_eq!(typed_over("C", "CD"), "D");
        assert_eq!(typed_over("C", "D"), "D");
        assert_eq!(typed_over("Dm", "D"), "D");
        assert_eq!(typed_over("", "D"), "D");
    }

    #[test]
    fn a_change_typed_by_touch_is_the_keys_that_make_it() {
        assert_eq!(keys_between("Am", "Am7"), ["7"]);
        assert_eq!(keys_between("Am7", "Am"), ["Backspace"]);
        assert_eq!(keys_between("Amj", "Amaj7"), ["Backspace", "a", "j", "7"]);
        assert_eq!(keys_between("don", "don\u{2019}t"), ["'", "t"]);
        assert!(keys_between("G", "G").is_empty());
    }
}
