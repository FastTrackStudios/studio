//! The list of places worth a listen, the worst first, beside the lanes.

use std::rc::Rc;

use dioxus::html::geometry::PixelsVector2D;
use dioxus::prelude::*;

use crate::controls::{Press, icon};

/// How wide it is.
pub const WIDE: f64 = 264.0;
/// How tall a place is: a finger's.
const ROW: f64 = 32.0;
/// Its head and its foot.
const HEAD: f64 = 36.0;
const FOOT: f64 = 44.0;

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

/// How far down the list is once `row` shows whole in `room` px of it:
/// moved no further than it must be.
fn kept(row: usize, down: f64, room: f64) -> f64 {
    let top = row as f64 * ROW;
    down.clamp((top + ROW - room).max(0.0).min(top), top)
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
    onpick: EventHandler<usize>,
    onloop: EventHandler<bool>,
    onaccept: EventHandler<()>,
    onback: EventHandler<()>,
    onother: EventHandler<()>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let room = (tall - HEAD - FOOT).max(ROW);
    // How far down it's scrolled, px.
    let mut down = use_signal(|| 0.0f64);
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    // The row being heard stays on screen.
    use_effect(use_reactive!(|(room,)| {
        let (Some(row), Some(list)) = (now(), list()) else { return };
        let was = *down.peek();
        let to = kept(row, was, room);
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
    let long = count as f64 * ROW;
    // Only the rows on screen.
    let first = (down().min(long - room).max(0.0) / ROW) as usize;
    let rows: Vec<(usize, Listed)> = places
        .iter()
        .cloned()
        .enumerate()
        .skip(first)
        .take((room / ROW).ceil() as usize + 1)
        .collect();
    let said = match count {
        0 if working => "Listening\u{2026}".to_owned(),
        0 => "Nothing to hear".to_owned(),
        _ if more => format!("{count}+ to hear"),
        _ => format!("{count} to hear"),
    };
    let faded = if working { "0.55" } else { "1" };
    let other = chosen.is_some_and(|place| place.other);
    let any = chosen.is_some();
    rsx! {
        div {
            "data-judge": "{count}",
            style: "flex:none; width:{WIDE}px; min-height:0; display:flex; flex-direction:column; border-left:1px solid {chrome.border.css()}; background:{chrome.surface_sunken.css()};",
            div {
                style: "flex:none; height:{HEAD}px; box-sizing:border-box; padding:0 6px 0 12px; display:flex; align-items:center; border-bottom:1px solid {chrome.border.css()};",
                span { style: "flex:1 1 0; font-size:12px; font-weight:600; color:{chrome.text_bright.css()};", "{said}" }
                Press { name: "Loop round each", icon: icon::LOOP, on: looping, onpress: move |()| onloop.call(!looping) }
            }
            div {
                style: "flex:1 1 0; min-height:0; overflow-x:hidden; overflow-y:auto; opacity:{faded};",
                onmounted: move |event| list.set(Some(event.data())),
                onscroll: move |event| down.set(event.scroll_top()),
                div {
                    style: "position:relative; height:{long}px;",
                    for (row, place) in rows {
                        Place { key: "{row}", row, place, on: now() == Some(row), onpick }
                    }
                }
            }
            div {
                style: "flex:none; height:{FOOT}px; box-sizing:border-box; padding:0 8px; display:flex; align-items:center; gap:4px; border-top:1px solid {chrome.border.css()};",
                Press { name: "Put back as recorded", word: "Put back", off: !any, onpress: move |()| onback.call(()) }
                Press { name: "To the other line", word: "Other line", off: !other, onpress: move |()| onother.call(()) }
                div { style: "flex:1 1 0;" }
                Press { name: "Accept", word: "Accept", on: any, off: !any, onpress: move |()| onaccept.call(()) }
            }
        }
    }
}

#[component]
fn Place(row: usize, place: Listed, on: bool, onpick: EventHandler<usize>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on {
        (chrome.accent.css(), chrome.text_bright.css())
    } else {
        ("transparent".to_owned(), chrome.text.css())
    };
    let top = row as f64 * ROW;
    let dot = place.ink.clone().unwrap_or_else(|| chrome.border_strong.css());
    rsx! {
        div {
            "data-place": "{row}",
            "data-on": "{on}",
            role: "option",
            "aria-label": "{place.kind} {place.count}",
            title: "{place.why}",
            style: "position:absolute; left:0; right:0; top:{top}px; height:{ROW}px; box-sizing:border-box; padding:0 12px; display:flex; align-items:center; gap:8px; background:{ground}; color:{ink}; font-size:12px; font-variant-numeric:tabular-nums; white-space:nowrap; cursor:pointer;",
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
        let room = 4.0 * ROW;
        assert_eq!(kept(2, 0.0, room), 0.0);
        assert_eq!(kept(4, 0.0, room), ROW);
        assert_eq!(kept(1, 5.0 * ROW, room), ROW);
        assert_eq!(kept(6, 5.0 * ROW, room), 5.0 * ROW);
        // A list shorter than a row shows the row's head.
        assert_eq!(kept(3, 0.0, ROW / 2.0), 3.0 * ROW);
    }
}
