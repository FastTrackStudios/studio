//! Whether the programmed show drives the lights, at the window's top
//! beside the audio: `LIGHTS · SYNCED` (the show plays, the busk layers on
//! it) or `LIGHTS · MANUAL` (the show is out of the lights while the
//! transport runs; only the desk drives them). A press, or ⌘/Ctrl+Shift+L,
//! turns it over: back to synced, the lights rejoin the show at the
//! playhead over `playback::RESYNC_SECONDS` (`playback.set_manual`).

use dioxus::prelude::*;

/// Its width, px.
pub const WIDTH: f64 = 128.0;

/// How often it looks again, ms (an MCP press changes it too).
const LOOK_MS: u64 = 250;

/// Its two lines and its dot's colour: what drives the lights, and what a
/// press does.
#[must_use]
pub fn words(manual: bool) -> (&'static str, &'static str, &'static str) {
    if manual { ("Lights · Manual", "press to resync", "#f5a524") } else { ("Lights · Synced", "press for manual", "#3ecf6e") }
}

/// The face. `read` gives whether the lights are manual now; `on_manual`
/// is told to turn them to manual (true) or synced (false).
#[component]
pub fn LightsSyncFace(read: Callback<(), bool>, on_manual: EventHandler<bool>) -> Element {
    let mut manual = use_signal(|| read.call(()));
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(LOOK_MS)).await;
            let fresh = read.call(());
            if *manual.peek() != fresh {
                manual.set(fresh);
            }
        }
    });
    let shown = manual();
    let (head, under, dot) = words(shown);
    let title = if shown { "The show is out of the lights: press (⌘/Ctrl+Shift+L) to rejoin it at the playhead" } else { "The show drives the lights: press (⌘/Ctrl+Shift+L) to take them by hand" };
    let state = if shown { "manual" } else { "synced" };
    rsx! {
        div {
            style: "flex:none; width:{WIDTH}px; height:100%; display:flex; align-items:center; gap:8px; padding:0 10px; box-sizing:border-box; \
                    border-left:1px solid #23262b; color:#9a9ca3; cursor:pointer; overflow:hidden;",
            title: "{title}",
            "data-lights-sync": "{state}",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| {
                let on = !*manual.peek();
                on_manual.call(on);
                manual.set(on);
            },
            div { style: "flex:none; width:10px; height:10px; border-radius:5px; background:{dot};" }
            div {
                style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column; gap:1px; overflow:hidden;",
                span { style: "font-size:12px; line-height:16px; font-weight:700; color:#e8e8ea; white-space:nowrap; overflow:hidden; text-transform:uppercase;", "{head}" }
                span { style: "font-size:10px; line-height:12px; font-weight:600; white-space:nowrap; overflow:hidden;", "{under}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn it_says_what_drives_the_lights_and_what_a_press_does() {
        assert_eq!(words(false).0, "Lights · Synced");
        assert_eq!(words(true).0, "Lights · Manual");
        assert_eq!(words(true).1, "press to resync");
    }
}
