//! What a frame costs while a song plays, page by page (`PERF.md`).

use std::time::Duration;

use dioxus::prelude::{ReadableExt, VirtualDom, WritableExt};
use headless_window::Headless;

use crate::made_up::{Asked, MadeUp, MadeUpProps, Moving, State};

const FRAMES: u32 = 120;

fn middle_and_worst(mut all: Vec<Duration>) -> (f64, f64) {
    all.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    (ms(all[all.len() / 2]), ms(all[all.len() * 95 / 100]))
}

/// `cargo test -p ignition-pages --test integration frame_times -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, for PERF.md"]
fn frame_times() {
    println!("| page | size | playing | 19 in 20 | with a light changing | 19 in 20 |");
    for size in [(402, 874), (1194, 834), (1920, 1080)] {
        for words in ["", "show", "tab=show,at=40,show", "tab=looks", "tab=groups", "tab=fx", "tab=rig"] {
            let vdom = VirtualDom::new_with_props(
                MadeUp,
                MadeUpProps {
                    state: State {
                        size,
                        words: words.to_owned(),
                    },
                },
            );
            let moving = Moving::default();
            vdom.provide_root_context(Asked::default());
            vdom.provide_root_context(moving.clone());
            let mut window = Headless::new(vdom, size, 0.0);
            window.settle(100.0);
            let (mut at, mut desk) = moving.0.borrow().expect("the page is made");
            let mut now = 1000.0_f64;
            let mut run = |lights: bool| {
                let costs = (0..FRAMES).map(|frame| {
                    now += 1000.0 / 60.0;
                    window.in_runtime(|| {
                        let next = *at.peek() + 1.0 / 60.0;
                        at.set(next);
                        if lights {
                            desk.write().groups[(frame % 29) as usize].columns[0].level = f64::from(frame % 100) as f32 / 100.0;
                        }
                    });
                    let start = std::time::Instant::now();
                    window.prepare(now);
                    start.elapsed()
                });
                middle_and_worst(costs.collect())
            };
            let (playing, changing) = (run(false), run(true));
            // The cue list follows the song's place, so the clock above was
            // the page's own.
            if words.starts_with("tab=show") {
                let before = window.tree().snapshot();
                window.in_runtime(|| {
                    let next = *at.peek() + 60.0;
                    at.set(next);
                });
                window.prepare(now + 20.0);
                assert_ne!(window.tree().snapshot(), before, "a minute on, another cue is live");
            }
            let page = if words.is_empty() { "busk" } else { words };
            println!(
                "| {page} | {}x{} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms |",
                size.0, size.1, playing.0, playing.1, changing.0, changing.1
            );
        }
    }
}
