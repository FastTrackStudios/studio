//! Ignition's audio, said at the window's top right beside the link: the
//! device the reference plays on and the master's outputs (`MiniFuse 4 ·
//! 1–2`), or that nothing is heard here (`off`: a lights-only engine), and
//! while following whether the reference is monitored. A press turns the
//! reference monitor on or off (`audio_output.set_reference_monitor`).

use dioxus::prelude::*;

/// Its width, px.
pub const WIDTH: f64 = 150.0;

/// How often it looks again, ms (the device and settings have no signal).
const LOOK_MS: u64 = 1000;

/// What it shows, read from the engine and the song.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Audio {
    /// The output's name; `null` when the engine hears nothing.
    pub device: String,
    /// The master's first outputs, counted from 1 (first, last).
    pub outputs: Option<(u32, u32)>,
    /// The reference monitor on.
    pub monitor: bool,
    /// Following an outside player.
    pub following: bool,
}

/// Its two lines: the head (`Audio` or `Audio off`) and under it where.
#[must_use]
pub fn words(audio: &Audio) -> (String, String) {
    if audio.device == "null" || audio.device.is_empty() {
        let why = if audio.following { "lights only, following" } else { "lights only" };
        return ("Audio off".to_owned(), why.to_owned());
    }
    let pair = audio.outputs.map_or_else(String::new, |(first, last)| {
        if first == last {
            format!(" · {first}")
        } else {
            format!(" · {first}–{last}")
        }
    });
    let head = if audio.following && !audio.monitor {
        "Audio · ref off"
    } else {
        "Audio"
    };
    (head.to_owned(), format!("{}{pair}", audio.device))
}

/// The face. `read` gives what's now; `on_monitor` is told the monitor
/// turned to on or off.
#[component]
pub fn AudioFace(read: Callback<(), Audio>, on_monitor: EventHandler<bool>) -> Element {
    let mut now = use_signal(|| read.call(()));
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(LOOK_MS)).await;
            let fresh = read.call(());
            if *now.peek() != fresh {
                now.set(fresh);
            }
        }
    });
    let shown = now();
    let (head, under) = words(&shown);
    let heard = shown.device != "null" && !shown.device.is_empty();
    let dot = if !heard {
        "#6b6f76"
    } else if shown.following && !shown.monitor {
        "#f5a524"
    } else {
        "#3ecf6e"
    };
    let title = if shown.monitor {
        "The reference is heard: press to turn it off"
    } else {
        "The reference isn't heard: press to turn it on"
    };
    rsx! {
        div {
            style: "flex:none; width:{WIDTH}px; height:100%; display:flex; align-items:center; gap:8px; padding:0 10px; box-sizing:border-box; \
                    border-left:1px solid #23262b; color:#9a9ca3; cursor:pointer; overflow:hidden;",
            title: "{title}",
            "data-audio-face": "{head}",
            onpointerdown: move |event| event.stop_propagation(),
            onclick: move |_| {
                let on = !now.peek().monitor;
                on_monitor.call(on);
                now.write().monitor = on;
            },
            div { style: "flex:none; width:10px; height:10px; border-radius:5px; background:{dot};" }
            div {
                style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column; gap:1px; overflow:hidden;",
                span { style: "font-size:13px; line-height:16px; font-weight:700; color:#e8e8ea; white-space:nowrap; overflow:hidden;", "{head}" }
                span { style: "font-size:10px; line-height:12px; font-weight:600; white-space:nowrap; overflow:hidden;", "{under}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_the_device_and_pair_or_that_nothing_is_heard() {
        let minifuse = Audio {
            device: "MiniFuse 4".into(),
            outputs: Some((1, 2)),
            monitor: true,
            following: false,
        };
        assert_eq!(words(&minifuse), ("Audio".to_owned(), "MiniFuse 4 · 1–2".to_owned()));
        let quiet = Audio {
            device: "null".into(),
            following: true,
            ..Audio::default()
        };
        assert_eq!(words(&quiet), ("Audio off".to_owned(), "lights only, following".to_owned()));
        let unmonitored = Audio {
            monitor: false,
            following: true,
            ..minifuse
        };
        assert_eq!(words(&unmonitored).0, "Audio · ref off");
    }
}
