//! The big clock: where the song is, readable from across a room. Its main
//! line and the one under it count two different ways (bars, time,
//! timecode, samples); a press on either counts the next way. Under them
//! the tempo and meter, the section playing and the next with the bars left
//! before it.
//!
//! It's as large as its panel lets it be: a full screen, a floating window
//! or a strip, where it all goes on one row. What it says is [`read`]'s,
//! from the playhead the window already has.

mod reading;
#[cfg(test)]
mod tests;

pub use reading::{Counting, Next, Reading, read, sections};

use dioxus::prelude::*;
use project::ProjectState;
use timeline::Clock;

/// How wide a figure is, of its height.
const FIGURE: f64 = 0.6;
/// Wider than this times its height, it all goes on one row.
const STRIP: f64 = 5.5;

/// How large the main line is, px, where `figures` of them have
/// `width` by `height` to be read in.
fn size((width, height): (f64, f64), figures: usize) -> f64 {
    let (across, down) = if width > height * STRIP { (0.46, 0.72) } else { (0.94, 0.4) };
    let widest = width * across / (figures.max(6) as f64 * FIGURE);
    widest.min(height * down).max(14.0)
}

/// The clock over `project`, the playhead at `playhead` seconds; a press on
/// a line sends how it counts from then on to `onclock`.
#[component]
pub fn BigClock(
    project: ReadSignal<ProjectState>,
    playhead: ReadSignal<f32>,
    counting: Counting,
    onclock: EventHandler<Clock>,
    /// How large it is until its box is measured.
    #[props(default = (480.0, 240.0))]
    room: (f64, f64),
) -> Element {
    let mut room = use_signal(|| room);
    let song = use_memo(move || {
        let project = project.read();
        (sections(&project), project.tempo.clone())
    });
    let now = use_memo(use_reactive!(|counting| {
        let song = song.read();
        read(&song.0, &song.1, f64::from(playhead()), counting)
    }));
    let Reading {
        main,
        second,
        bpm,
        meter,
        section,
        colour,
        next,
    } = now();
    let clock = counting.clock;
    let (width, height) = room();
    let strip = width > height * STRIP;
    let size = size((width, height), main.chars().count());
    rsx! {
        style { {include_str!("big_clock.css")} }
        div {
            class: if strip { "fts-bc strip" } else { "fts-bc" },
            "data-big-clock": "",
            style: "font-size:{size}px;",
            onresize: move |event| {
                if let Ok(now) = event.get_content_box_size()
                    && now.width > 0.0
                    && now.height > 0.0
                    && *room.peek() != (now.width, now.height)
                {
                    room.set((now.width, now.height));
                }
            },
            button {
                class: "main",
                "data-clock": "main",
                title: clock.main.name(),
                onclick: move |_| onclock.call(clock.next_main()),
                "{main}"
            }
            button {
                class: "second",
                "data-clock": "second",
                title: clock.second.name(),
                onclick: move |_| onclock.call(clock.next_second()),
                "{second}"
            }
            div { class: "tempo", "data-clock": "tempo",
                span { "{bpm}" }
                span { "{meter}" }
            }
            if section.is_some() || next.is_some() {
                div { class: "sections",
                    if let Some(section) = section {
                        span { class: "now", "data-clock": "section",
                            i { style: "background:{colour};" }
                            "{section}"
                        }
                    }
                    if let Some(next) = next {
                        span { class: "next", "data-clock": "next",
                            "{next.name}"
                            b { "{next.bars_left}" }
                        }
                    }
                }
            }
        }
    }
}
