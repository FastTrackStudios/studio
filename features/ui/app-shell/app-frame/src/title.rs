//! The title bar's empty parts move the window, as a Mac's do.

use dioxus::prelude::*;

/// How far apart two presses of a double press may be, px: Blitz allows 2,
/// a browser a little more.
const SAME_SPOT: f64 = 4.0;

/// How the strip lays its row out in a window (app-shell's `DragArea`).
const ROW: &str = if cfg!(feature = "window") {
    "align-self:stretch; display:flex; align-items:center;"
} else {
    ""
};

/// Whether a double press at `at` was the strip's own: its last press was
/// there. A press on something in the strip stops there (`stop_propagation`
/// on `onpointerdown`), but the double press after it comes up all the same.
#[must_use]
pub fn is_own(last: Option<(f64, f64)>, at: (f64, f64)) -> bool {
    last.is_some_and(|last| (last.0 - at.0).abs() <= SAME_SPOT && (last.1 - at.1).abs() <= SAME_SPOT)
}

/// A row of the title bar whose every empty part moves the window (a
/// double press zooms it): what's in it that takes a press stops it
/// (`stop_propagation` on `onpointerdown`), and pressing that twice is two
/// presses of it, never the strip's double press. Headless, only the row.
#[component]
pub fn TitleDrag(style: &'static str, #[props(default)] children: Element) -> Element {
    let controls = try_use_context::<app_shell::ui::WindowControls>();
    let drag = controls.and_then(|c| c.drag);
    let zoom = controls.and_then(|c| c.toggle_maximize);
    let mut last = use_hook(|| CopyValue::new(None::<(f64, f64)>));
    rsx! {
        div {
            style: "{style} {ROW}",
            onpointerdown: move |event| {
                let at = event.client_coordinates();
                last.set(Some((at.x, at.y)));
                if let Some(drag) = drag {
                    drag.call(());
                }
            },
            ondoubleclick: move |event| {
                let at = event.client_coordinates();
                if is_own(last.take(), (at.x, at.y))
                    && let Some(zoom) = zoom
                {
                    zoom.call(());
                }
            },
            {children}
        }
    }
}

/// The free middle of a [`TitleDrag`], which has its presses: a press moves
/// the window, a double press zooms it.
#[component]
pub fn TitleSpace(#[props(default)] children: Element) -> Element {
    rsx! {
        div { style: "flex:1 1 0; min-width:0; height:100%; position:relative; {ROW}", {children} }
    }
}
