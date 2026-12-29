//! What a surface that takes every press says of the thing drawn under the
//! pointer: its words, and where in the surface it is.

use dioxus::prelude::*;

/// Words, and the box they belong to: left, top, width and height, px from
/// the surface's corner.
pub(super) type Words = (String, [f64; 4]);

/// The words, for the window's tips. They read them of a surface marked
/// `data-tips` in this, its child: a leaf, so a pointer going over many
/// things renders this and nothing else.
#[component]
pub(super) fn Told(words: ReadSignal<Option<Words>>) -> Element {
    let words = words.read();
    let Some((says, [x, y, w, h])) = words.as_ref() else {
        return rsx! {};
    };
    rsx! {
        div { title: "{says}", "data-tip-at": "{x} {y} {w} {h}", style: "display:none;" }
    }
}
