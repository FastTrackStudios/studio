//! The list of places worth a listen, the worst first: beside the lanes,
//! or, where there's no room for both, a line under them that opens it.

use std::rc::Rc;

use dioxus::html::geometry::PixelsVector2D;
use dioxus::prelude::*;

use crate::controls::icon;
use components::{FINGER, Press};

/// How wide it is beside the lanes.
pub const WIDE: f64 = 264.0;
/// An editor narrower than this has no room for it there.
pub const NARROW: f64 = 600.0;
/// How tall the line is.
pub const LINE: f64 = 52.0;

/// What locking says it does.
const LOCK: &str = "The edit is finished: nothing moves its clips from now on";

/// How tall its parts are, pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sizes {
    row: f64,
    head: f64,
    foot: f64,
}

const BESIDE: Sizes = Sizes {
    row: 32.0,
    head: 36.0,
    foot: 44.0,
};
const SHEET: Sizes = Sizes {
    row: FINGER,
    head: 52.0,
    foot: 56.0,
};

/// A place, as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// Bar, beat and hundredths.
    pub count: String,
    pub kind: &'static str,
    pub amount: String,
    /// Its drum's colour.
    pub ink: Option<String>,
    /// What there is to say of it.
    pub why: String,
    /// It could go to another line.
    pub other: bool,
}

/// How far down the list is once `row` shows whole in `room` px of it,
/// `each` px a row: moved no further than it must be.
fn kept(row: usize, down: f64, room: f64, each: f64) -> f64 {
    let top = row as f64 * each;
    down.clamp((top + each - room).max(0.0).min(top), top)
}

/// How many there are, in words.
fn counted(count: usize, more: bool, working: bool) -> String {
    match count {
        0 if working => "Listening\u{2026}".to_owned(),
        0 => "Nothing to hear".to_owned(),
        _ if more => format!("{count}+ to hear"),
        _ => format!("{count} to hear"),
    }
}

/// The list, `tall` px of it on screen.
#[component]
pub fn Judging(
    places: ReadSignal<Vec<Listed>>,
    /// The row being heard.
    now: ReadSignal<Option<usize>>,
    tall: f64,
    looping: bool,
    /// There are more than are listed.
    #[props(default)]
    more: bool,
    /// Being judged again.
    #[props(default)]
    working: bool,
    /// Over the lanes from the foot, not beside them.
    #[props(default)]
    sheet: bool,
    /// The sheet put away.
    onclose: EventHandler<()>,
    onpick: EventHandler<usize>,
    onloop: EventHandler<bool>,
    onaccept: EventHandler<()>,
    onback: EventHandler<()>,
    onother: EventHandler<()>,
    /// Nothing is left to hear: the finished edit locked in place.
    #[props(default)]
    onlock: Option<EventHandler<()>>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let Sizes { row: each, head, foot } = if sheet { SHEET } else { BESIDE };
    let room = (tall - head - foot).max(each);
    // How far down it's scrolled, px.
    let mut down = use_signal(|| 0.0f64);
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    // The row being heard stays on screen.
    use_effect(use_reactive!(|(room, each)| {
        let (Some(row), Some(list)) = (now(), list()) else { return };
        let was = *down.peek();
        let to = kept(row, was, room, each);
        if to != was {
            down.set(to);
            spawn(async move {
                // A list that can't be scrolled stays where it is.
                let _ = list.scroll(PixelsVector2D::new(0.0, to), ScrollBehavior::Instant).await;
            });
        }
    }));
    let places = places.read();
    let chosen = now().and_then(|row| places.get(row));
    let count = places.len();
    let long = count as f64 * each;
    // Only the rows on screen.
    let first = (down().min(long - room).max(0.0) / each) as usize;
    let rows: Vec<(usize, Listed)> = places
        .iter()
        .cloned()
        .enumerate()
        .skip(first)
        .take((room / each).ceil() as usize + 1)
        .collect();
    let said = counted(count, more, working);
    let faded = if working { "0.55" } else { "1" };
    let other = chosen.is_some_and(|place| place.other);
    let any = chosen.is_some();
    let border = chrome.border.css();
    let placed = if sheet {
        format!(
            "position:absolute; left:0; right:0; bottom:0; z-index:41; height:{tall}px; overflow:hidden; border-top:1px solid {border}; border-radius:12px 12px 0 0;"
        )
    } else {
        format!("flex:none; width:{WIDE}px; border-left:1px solid {border};")
    };
    rsx! {
        if sheet {
            components::OnTop { on_close: move |()| onclose.call(()) }
            div {
                "data-judge-shade": "",
                style: "position:absolute; left:0; top:0; right:0; bottom:0; z-index:40; background:rgba(0,0,0,0.5);",
                onclick: move |_| onclose.call(()),
            }
        }
        div {
            "data-judge": "{count}",
            style: "{placed} min-height:0; display:flex; flex-direction:column; background:{chrome.surface_sunken.css()};",
            div {
                style: "flex:none; height:{head}px; box-sizing:border-box; padding:0 6px 0 12px; display:flex; align-items:center; border-bottom:1px solid {chrome.border.css()};",
                span { style: "flex:1 1 0; font-size:12px; font-weight:600; color:{chrome.text_bright.css()};", "{said}" }
                Press { name: "Loop round each", icon: icon::LOOP, on: looping, tall: sheet, onpress: move |()| onloop.call(!looping) }
                if sheet {
                    Press { name: "Close", icon: icon::CLOSE, tall: true, onpress: move |()| onclose.call(()) }
                }
            }
            div {
                style: "flex:1 1 0; min-height:0; overflow-x:hidden; overflow-y:auto; opacity:{faded};",
                onmounted: move |event| list.set(Some(event.data())),
                onscroll: move |event| down.set(event.scroll_top()),
                div {
                    style: "position:relative; height:{long}px;",
                    for (row, place) in rows {
                        Place { key: "{row}", row, place, tall: each, on: now() == Some(row), onpick }
                    }
                }
            }
            div {
                style: "flex:none; height:{foot}px; box-sizing:border-box; padding:0 8px; display:flex; align-items:center; gap:4px; border-top:1px solid {chrome.border.css()};",
                if let Some(onlock) = onlock.filter(|_| count == 0 && !working) {
                    div { style: "flex:1 1 0;" }
                    Press { name: LOCK, word: "Lock in place", tall: sheet, onpress: move |()| onlock.call(()) }
                } else {
                    Press { name: "Put back as recorded", word: "Put back", off: !any, tall: sheet, onpress: move |()| onback.call(()) }
                    Press { name: "To the other line", word: "Other line", off: !other, tall: sheet, onpress: move |()| onother.call(()) }
                    div { style: "flex:1 1 0;" }
                    Press { name: "Accept", word: "Accept", on: any, off: !any, tall: sheet, onpress: move |()| onaccept.call(()) }
                }
            }
        }
    }
}

/// The place being heard, on one line under the lanes: pressed, the list.
#[component]
pub fn JudgeLine(
    places: ReadSignal<Vec<Listed>>,
    now: ReadSignal<Option<usize>>,
    #[props(default)] more: bool,
    #[props(default)] working: bool,
    onopen: EventHandler<()>,
    /// To the next place, or back to the one before.
    onstep: EventHandler<bool>,
    onaccept: EventHandler<()>,
    onback: EventHandler<()>,
    /// As the list's.
    #[props(default)]
    onlock: Option<EventHandler<()>>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let places = places.read();
    let none = places.is_empty();
    let chosen = now().and_then(|row| places.get(row)).cloned();
    let any = chosen.is_some();
    let dot = chosen
        .as_ref()
        .and_then(|place| place.ink.clone())
        .unwrap_or_else(|| chrome.border_strong.css());
    let said = counted(places.len(), more, working);
    rsx! {
        div {
            "data-judge-line": "{places.len()}",
            style: "flex:none; height:{LINE}px; box-sizing:border-box; padding:0 4px; display:flex; align-items:center; border-top:1px solid {chrome.border.css()}; background:{chrome.surface_sunken.css()};",
            Press { name: "Previous place", icon: icon::PREVIOUS, off: none, tall: true, onpress: move |()| onstep.call(false) }
            div {
                "data-judge-open": "",
                role: "button",
                "aria-label": "Places worth a listen",
                style: "flex:1 1 0; min-width:0; height:{FINGER}px; padding:0 4px; display:flex; align-items:center; justify-content:center; gap:7px; color:{chrome.text_bright.css()}; font-size:12px; font-variant-numeric:tabular-nums; white-space:nowrap; cursor:pointer;",
                onclick: move |_| onopen.call(()),
                if let Some(place) = &chosen {
                    div { style: "flex:none; width:8px; height:8px; border-radius:4px; background:{dot};" }
                    span { style: "flex:none;", "{place.count}" }
                    span { style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; color:{chrome.text.css()};", "{place.kind}" }
                    span { style: "flex:none; color:{chrome.text.css()};", "{place.amount}" }
                } else {
                    "{said}"
                }
            }
            Press { name: "Next place", icon: icon::NEXT, off: none, tall: true, onpress: move |()| onstep.call(true) }
            if let Some(onlock) = onlock.filter(|_| none && !working) {
                Press { name: LOCK, word: "Lock in place", tall: true, onpress: move |()| onlock.call(()) }
            } else {
                Press { name: "Put back as recorded", icon: icon::PUT_BACK, off: !any, tall: true, onpress: move |()| onback.call(()) }
                Press { name: "Accept", icon: icon::ACCEPT, on: any, off: !any, tall: true, onpress: move |()| onaccept.call(()) }
            }
        }
    }
}

#[component]
fn Place(row: usize, place: Listed, tall: f64, on: bool, onpick: EventHandler<usize>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on {
        (chrome.accent.css(), chrome.text_bright.css())
    } else {
        ("transparent".to_owned(), chrome.text.css())
    };
    let top = row as f64 * tall;
    let dot = place.ink.clone().unwrap_or_else(|| chrome.border_strong.css());
    rsx! {
        div {
            "data-place": "{row}",
            "data-on": "{on}",
            role: "option",
            "aria-label": "{place.kind} {place.count}",
            title: "{place.why}",
            style: "position:absolute; left:0; right:0; top:{top}px; height:{tall}px; box-sizing:border-box; padding:0 12px; display:flex; align-items:center; gap:8px; background:{ground}; color:{ink}; font-size:12px; font-variant-numeric:tabular-nums; white-space:nowrap; cursor:pointer;",
            onclick: move |_| onpick.call(row),
            div { style: "flex:none; width:8px; height:8px; border-radius:4px; background:{dot};" }
            span { style: "flex:none; width:70px;", "{place.count}" }
            span { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis;", "{place.kind}" }
            span { style: "flex:none;", "{place.amount}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_heard_row_is_brought_in_and_no_further() {
        for each in [BESIDE.row, SHEET.row] {
            let room = 4.0 * each;
            assert_eq!(kept(2, 0.0, room, each), 0.0);
            assert_eq!(kept(4, 0.0, room, each), each);
            assert_eq!(kept(1, 5.0 * each, room, each), each);
            assert_eq!(kept(6, 5.0 * each, room, each), 5.0 * each);
            // A list shorter than a row shows the row's head.
            assert_eq!(kept(3, 0.0, each / 2.0, each), 3.0 * each);
        }
    }

    #[test]
    fn whats_left_is_said_in_words() {
        assert_eq!(counted(0, false, true), "Listening\u{2026}");
        assert_eq!(counted(0, false, false), "Nothing to hear");
        assert_eq!(counted(3, false, true), "3 to hear");
        assert_eq!(counted(200, true, false), "200+ to hear");
    }
}
