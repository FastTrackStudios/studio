//! The furniture both panels' combo fields share.
//!
//! The mixer's record-input field and the track panel's input combo show
//! the same fact and close with the same triangle. Each panel had its own
//! copy of both — the next `RecordInput` variant got added to one and not
//! the other, and the two carets were one refactor from disagreeing — so
//! the shared halves live here.

use crate::prelude::*;

// The input's name (`record_input_name`) is the view model's
// (`mixer_view_model::input`), on the `mixer` contract's `Input`.

/// A dropdown's caret. A triangle rather than a glyph, so it does not
/// depend on a font having one. Positioned absolutely inside the field it
/// closes.
#[component]
pub fn Caret(x: f32, y: f32, ink: String) -> Element {
    rsx! {
        svg {
            style: "position:absolute; left:{x}px; top:{y}px;",
            width: "7", height: "4", view_box: "0 0 7 4",
            xmlns: "http://www.w3.org/2000/svg",
            path { d: "M 0 0 h 7 l -3.5 4 z", fill: "{ink}" }
        }
    }
}
