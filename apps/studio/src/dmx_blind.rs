//! Whether the room sees the lights, at the window's top beside the lights'
//! sync: `DMX · LIVE` (what plays goes out) or `DMX · BLIND` (the room's
//! lights hold the frame going out when it was pressed, while the show,
//! the desk and the visualizer go on with what would go out, so a look can
//! be tried without the room seeing it). A press turns it over; back to
//! live, the output crossfades to the live frame (`dmx_output.set_blind`).
//! Every start is live: blind is never remembered.

use dioxus::prelude::*;

/// Its width, px.
pub const WIDTH: f64 = 112.0;

/// How often it looks again, ms (an MCP call changes it too).
const LOOK_MS: u64 = 250;

/// Its two lines, its background and its text colour.
#[must_use]
pub fn words(blind: bool) -> (&'static str, &'static str, &'static str, &'static str) {
    if blind {
        ("DMX · Blind", "room held: press for live", "#7c3aed", "#ffffff")
    } else {
        ("DMX · Live", "press for blind", "transparent", "#9a9ca3")
    }
}

/// The face. `read` gives whether the output is blind now; `on_blind` is
/// told to turn it blind (true) or live (false).
#[component]
pub fn DmxBlindFace(read: Callback<(), bool>, on_blind: EventHandler<bool>) -> Element {
    let mut blind = use_signal(|| read.call(()));
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(LOOK_MS)).await;
            let fresh = read.call(());
            if *blind.peek() != fresh {
                blind.set(fresh);
            }
        }
    });
    let shown = blind();
    let (head, under, bg, fg) = words(shown);
    let title = if shown {
        "BLIND: the room's lights hold one frame; the show, the desk and the visualizer show what would go out. Press for live (a short crossfade)"
    } else {
        "LIVE: what plays goes out. Press for blind: the room holds what it sees now while you try things"
    };
    let state = if shown { "blind" } else { "live" };
    rsx! {
        div {
            style: "flex:none; width:{WIDTH}px; height:100%; display:flex; align-items:center; gap:8px; padding:0 10px; box-sizing:border-box; \
                    border-left:1px solid #23262b; background:{bg}; color:{fg}; cursor:pointer; overflow:hidden;",
            title: "{title}",
            "data-dmx-output": "{state}",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| {
                let on = !*blind.peek();
                on_blind.call(on);
                blind.set(read.call(()));
            },
            div {
                style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column; gap:1px; overflow:hidden;",
                span { style: "font-size:12px; line-height:16px; font-weight:700; white-space:nowrap; overflow:hidden; text-transform:uppercase;", "{head}" }
                span { style: "font-size:10px; line-height:12px; font-weight:600; white-space:nowrap; overflow:hidden;", "{under}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn it_says_whether_the_room_sees_the_lights() {
        assert_eq!(words(false).0, "DMX · Live");
        assert_eq!(words(true).0, "DMX · Blind");
        assert_ne!(words(true).2, words(false).2, "blind is coloured, unmistakably");
    }
}
