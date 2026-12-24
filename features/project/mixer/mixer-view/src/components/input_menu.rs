//! A strip's input menu: its input field pressed opens the `input-select`
//! crate's menu (REAPER's), as the track panel's does; each choice is the
//! one action an agent sends for it.

use crate::prelude::*;
use mixer::StripId;
use mixer_view_model::Strip as Track;

/// About how tall the menu's own list is: what keeps it inside the strips'
/// box when it's opened near the bottom.
const MENU_H: f64 = 300.0;

/// Where a strip's input menu drops: at the press, raised to fit in a box
/// `height` tall.
#[must_use]
pub fn menu_top(pressed_y: f64, height: f64) -> f64 {
    pressed_y.min(height - MENU_H).max(0.0)
}

/// Strip `track`'s input menu at `left`, `top`; `onchosen` once it shuts.
/// Nothing for the master, which records nothing.
#[component]
pub fn StripInputMenu(track: Track, left: f64, top: f64, onchosen: EventHandler<()>) -> Element {
    let StripId::Track(id) = track.id else {
        return rsx! {};
    };
    rsx! {
        input_select::InputMenu {
            track: id,
            input: track.record_input,
            port: track.input_port.clone(),
            monitoring: track.input_monitor,
            left: left as f32,
            top: top as f32,
            onchosen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_drops_at_the_press_raised_to_fit() {
        assert_eq!(menu_top(40.0, 600.0), 40.0, "room below: where it was pressed");
        assert_eq!(menu_top(500.0, 600.0), 300.0, "near the bottom: raised");
        assert_eq!(menu_top(100.0, 200.0), 0.0, "never above the box");
    }
}
