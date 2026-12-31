//! What a host draws inside an item, over its body: a MIDI item's notes,
//! edited where it lies (#895). The arrangement only says where that is, on
//! every frame the view moves, and keeps the pointer's presses there from
//! being its own; what's drawn is the host's.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use item::ItemId;

use crate::arrangement_view::LiveView;
use crate::fingers::SceneProp;

/// How tall the item's own name is, over what's inside it: there it's the
/// item that's pressed. Where the look's item pages start their notes and
/// peaks (`%notes`, `%peaks`).
const NAME_H: f64 = 12.0;
/// How wide the strip left of what's inside is (its keys).
const STRIP: f64 = 22.0;
/// The narrowest strip, and the smallest box, there's any use in.
const LEAST: (f64, f64) = (12.0, 24.0);

/// Something drawn inside `item`.
#[derive(Clone, Copy, PartialEq)]
pub struct Inside {
    pub item: ItemId,
    pub draw: Callback<InItem, Element>,
}

/// Where the inside of an item is: the box it's drawn in (its own top left
/// is 0, 0), and what part of the song that is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InItem {
    pub width: f64,
    pub height: f64,
    /// How much of the box's left is the strip.
    pub strip: f64,
    /// The song's second right of the strip.
    pub from: f64,
    pub seconds_per_pixel: f64,
}

/// An item on the lanes: when it starts and ends, and its row's top and
/// height at a rows' zoom of 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OnLanes {
    pub start: f64,
    pub end: f64,
    pub top: f64,
    pub height: f64,
}

/// The view the lanes are drawn at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seen {
    /// Pixels a second, and the rows' zoom.
    pub zoom: (f64, f64),
    /// How far it's scrolled, pixels.
    pub scroll: (f64, f64),
    /// The lanes' box, pixels.
    pub size: (f64, f64),
}

/// The part of an item's inside that's seen: a box on the lanes that cuts
/// it off, how far up of that the inside starts, and the inside itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cut {
    pub left: f64,
    pub top: f64,
    pub height: f64,
    pub up: f64,
    pub inside: InItem,
}

/// Where the inside of `item` is, seen as `seen` says; none when there's
/// too little of it.
pub(crate) fn cut(item: OnLanes, seen: Seen) -> Option<Cut> {
    let ((zoom, rows), (across, down), (width, height)) = (seen.zoom, seen.scroll, seen.size);
    // A pixel of the item's edge shows all round.
    let (start, end) = (item.start * zoom - across + 1.0, item.end * zoom - across - 1.0);
    let (roll_left, right) = (start.max(0.0), end.min(width));
    // The strip hangs out over the lane before the item; scrolled past its
    // start, over its first notes seen.
    let (left, strip) = if start >= 0.0 {
        let strip = STRIP.min(roll_left);
        let strip = if strip < LEAST.0 { 0.0 } else { strip };
        (roll_left - strip, strip)
    } else {
        (0.0, STRIP)
    };
    // As the lanes draw an item in its row, then as tall as the rows are:
    // a pixel down, three short.
    let top = (item.top + 1.0) * rows + NAME_H - down;
    let bottom = (item.top + item.height - 2.0) * rows - down;
    let (shown_top, shown_bottom) = (top.max(0.0), bottom.min(height));
    let room = right - left - strip;
    if room < LEAST.1 || bottom - top < LEAST.1 || shown_bottom - shown_top < 1.0 {
        return None;
    }
    Some(Cut {
        left,
        top: shown_top,
        height: shown_bottom - shown_top,
        up: top - shown_top,
        inside: InItem {
            width: right - left,
            height: bottom - top,
            strip,
            from: (left + strip + across) / zoom,
            seconds_per_pixel: 1.0 / zoom,
        },
    })
}

/// What's drawn inside an item: a leaf of its own, rendered again with
/// every move of the view (`moved`), so it's over the item on the same
/// frame.
#[component]
pub(crate) fn InsideItem(
    inside: Inside,
    on: OnLanes,
    moved: ReadSignal<u64>,
    live: LiveView,
    scene: SceneProp,
    /// The lanes' top left in the box this is in, and their size.
    lanes: (f64, f64, f64, f64),
    /// What's behind it, so the item's own picture isn't seen between its
    /// rows.
    ground: String,
) -> Element {
    let _ = moved();
    // Whether the button went down in it: then what follows is its too, and
    // a drag begun on the lanes stays theirs over it.
    let held = use_hook(|| Rc::new(Cell::new(false)));
    let (left, top, width, height) = lanes;
    let seen = Seen {
        zoom: (scene.0.borrow().timeline.view.zoom, live.rows_moved.get()),
        scroll: live.scrolled.get(),
        size: (width, height),
    };
    let Some(cut) = cut(on, seen) else { return rsx! {} };
    let (pressed, moving, released) = (held.clone(), held.clone(), held);
    rsx! {
        div {
            "data-inside-item": "{inside.item.0}",
            // A press in it holds the pointer for it, not for the lanes.
            "data-pointer-capture": "inside",
            style: "position:absolute; z-index:4; overflow:hidden; left:{left + cut.left}px; top:{top + cut.top}px; width:{cut.inside.width}px; height:{cut.height}px; background:{ground};",
            onmousedown: move |evt: MouseEvent| {
                pressed.set(true);
                evt.stop_propagation();
            },
            onmousemove: move |evt: MouseEvent| {
                if moving.get() || evt.held_buttons().is_empty() {
                    evt.stop_propagation();
                }
            },
            onmouseup: move |evt: MouseEvent| {
                if released.replace(false) {
                    evt.stop_propagation();
                }
            },
            ondoubleclick: move |evt: MouseEvent| evt.stop_propagation(),
            ontouchstart: move |evt: TouchEvent| evt.stop_propagation(),
            ontouchmove: move |evt: TouchEvent| evt.stop_propagation(),
            ontouchend: move |evt: TouchEvent| evt.stop_propagation(),
            div { style: "position:absolute; left:0; top:{cut.up}px; width:{cut.inside.width}px; height:{cut.inside.height}px; display:flex;",
                {inside.draw.call(cut.inside)}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ITEM: OnLanes = OnLanes {
        start: 2.0,
        end: 6.0,
        top: 60.0,
        height: 60.0,
    };

    fn seen(scroll: (f64, f64)) -> Seen {
        Seen {
            zoom: (100.0, 2.0),
            scroll,
            size: (800.0, 400.0),
        }
    }

    #[test]
    fn it_fills_the_item_under_its_name_with_the_strip_before_it() {
        let cut = cut(ITEM, seen((0.0, 0.0))).expect("seen");
        assert_eq!(
            (cut.left, cut.top, cut.up),
            (179.0, 134.0, 0.0),
            "the item is 200 across, its row 120 down"
        );
        assert_eq!((cut.inside.width, cut.inside.height, cut.inside.strip), (420.0, 102.0, 22.0));
        assert!((cut.inside.from - 2.01).abs() < 1e-9, "a pixel into it");
    }

    #[test]
    fn scrolled_its_cut_where_the_lanes_are_and_its_time_goes_on() {
        let cut = cut(ITEM, seen((300.0, 150.0))).expect("seen");
        assert_eq!((cut.left, cut.top), (0.0, 0.0));
        assert_eq!(cut.up, -16.0, "its top is over the lanes' top");
        assert_eq!(cut.inside.height, 102.0, "its rows stay as tall as they are");
        assert_eq!((cut.inside.width, cut.inside.strip), (299.0, 22.0));
        assert!((cut.inside.from - 3.22).abs() < 1e-9);
    }

    #[test]
    fn at_the_songs_start_theres_no_room_for_the_strip() {
        let first = OnLanes { start: 0.0, ..ITEM };
        let cut = cut(first, seen((0.0, 0.0))).expect("seen");
        assert_eq!((cut.left, cut.inside.strip), (1.0, 0.0), "nothing of it is covered");
    }

    #[test]
    fn too_little_of_it_is_nothing() {
        assert_eq!(cut(ITEM, seen((590.0, 0.0))), None, "nine pixels across");
        assert_eq!(cut(ITEM, seen((0.0, 500.0))), None, "scrolled off");
        let low = Seen {
            zoom: (100.0, 0.5),
            ..seen((0.0, 0.0))
        };
        assert_eq!(cut(ITEM, low), None, "a row too low to hit a note in");
    }
}
