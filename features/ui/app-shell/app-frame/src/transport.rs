//! The transport's pill: back a section, play, stop (the playhead stays
//! where it stopped), record, on a section. What each press does is the
//! app's; the pill only draws what it's told.

use dioxus::prelude::*;

use crate::bar::{Pill, pill_button};
use crate::look::{GREEN, INK, RED};

/// Where the transport is, for the pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shown {
    pub playing: bool,
    pub recording: bool,
    /// Tracks armed to record.
    pub armed: usize,
}

/// The pill's presses. `record: None`: no record button (an app with no
/// tracks to record, Keyflow).
#[derive(Clone, Copy, PartialEq)]
pub struct Presses {
    pub back: EventHandler<()>,
    pub play: EventHandler<()>,
    pub stop: EventHandler<()>,
    pub record: Option<EventHandler<()>>,
    pub forward: EventHandler<()>,
}

/// What the record button says, recording or not, with `armed` tracks.
#[must_use]
pub fn record_title(recording: bool, armed: usize) -> String {
    match (recording, armed) {
        (true, _) => "Stop recording".to_owned(),
        (false, 0) => "Record (arm a track first)".to_owned(),
        (false, n) => format!("Record ({n} armed)"),
    }
}

/// Back · Play · Stop · (Record) · On.
#[component]
pub fn TransportPill(shown: Shown, presses: Presses) -> Element {
    let Shown { playing, recording, armed } = shown;
    let back =
        rsx! { path { d: "M3.5 3.5v9M12.5 3.5 6 8l6.5 4.5z", fill: INK, stroke: INK, stroke_width: "1.4", stroke_linejoin: "round" } };
    let on =
        rsx! { path { d: "M12.5 3.5v9M3.5 3.5 10 8l-6.5 4.5z", fill: INK, stroke: INK, stroke_width: "1.4", stroke_linejoin: "round" } };
    let play_ink = if playing { "#ffffff" } else { INK };
    let play = rsx! { path { d: "M5 3.2v9.6L12.8 8z", fill: play_ink } };
    let stop = rsx! { rect { x: "4", y: "4", width: "8", height: "8", rx: "1.2", fill: INK } };
    let record_ink = if recording { "#ffffff" } else { RED };
    let record = rsx! { circle { cx: "8", cy: "8", r: if armed > 0 || recording { "4.8" } else { "4.2" }, fill: record_ink } };
    rsx! {
        div { "data-title-transport": if recording { "recording" } else if playing { "playing" } else { "stopped" }, style: "display:flex;",
            Pill {
                {pill_button("back", "Back a section (again at its start: the one before)".to_owned(), None, back, presses.back)}
                {pill_button("play", (if playing { "Play again from where it started" } else { "Play" }).to_owned(), playing.then_some(GREEN), play, presses.play)}
                {pill_button("stop", "Stop (the playhead stays where it stopped)".to_owned(), None, stop, presses.stop)}
                if let Some(pressed) = presses.record {
                    {pill_button("record", record_title(recording, armed), recording.then_some(RED), record, pressed)}
                }
                {pill_button("forward", "On to the next section".to_owned(), None, on, presses.forward)}
            }
        }
    }
}
