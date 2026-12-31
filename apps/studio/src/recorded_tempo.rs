//! A song's tempo taken from its own recording, in a window and for agents:
//! listen, say which beat is bar 1, lay the map as one step
//! (`recording_tempo` says what is found and what is laid).

use std::{sync::Arc, time::Duration};

use dioxus::prelude::*;
use project::{Project as _, ProjectAction, ProjectState};
use recording_tempo::{Heard, Place, Report};
use serde_json::{Value, json};
use transport::TransportAction;
use window_parts::{Button, Choices, Dialog, Field, Tone, look};

use crate::screen::Screen;

/// How many places for bar 1 are offered.
const OFFERED: usize = 4;

/// What an agent asked: the answer, and the edits when it confirmed bar 1.
pub(crate) fn requested(engine: &studio_engine::Engine, song: &ProjectState, args: &Value) -> Result<(Value, Vec<ProjectAction>), String> {
    let heard = engine.listen_for_tempo(song, args["bpm"].as_f64())?;
    let mut places = heard.places();
    places.truncate(OFFERED);
    let confirmed = args["bar_one"].as_u64().and_then(|beat| usize::try_from(beat).ok());
    let beat = confirmed
        .or_else(|| places.first().map(|place| place.beat))
        .ok_or("No bars found")?;
    let map = heard.report(beat)?;
    let edits = if confirmed.is_some() { heard.lay(beat, song)? } else { Vec::new() };
    Ok((json!({"laid": confirmed.is_some(), "map": map, "bar_one_may_be": places}), edits))
}

/// `at` seconds as minutes and seconds.
fn clock(at: f64) -> String {
    format!("{}:{:05.2}", (at / 60.0) as u64, at % 60.0)
}

#[cfg(test)]
thread_local! {
    /// The window drawn on this thread: a test opens it as the menu does.
    static OPEN: std::cell::RefCell<Option<Signal<bool>>> = const { std::cell::RefCell::new(None) };
}

#[component]
pub(crate) fn Window(open: Signal<bool>) -> Element {
    #[cfg(test)]
    OPEN.with(|kept| *kept.borrow_mut() = Some(open));
    if !open() {
        return rsx! {};
    }
    rsx! { Listening { open } }
}

/// What was heard, and in which song.
#[derive(Clone)]
struct Found {
    heard: Arc<Heard>,
    song: ProjectState,
}

#[component]
fn Listening(open: Signal<bool>) -> Element {
    let screen: Screen = use_context();
    let mut bpm = use_signal(String::new);
    let working = use_signal(|| false);
    let mut why = use_signal(String::new);
    let found = use_signal(|| None::<Found>);
    let mut chosen = use_signal(|| 0_usize);
    let listen = {
        let screen = screen.clone();
        move |()| {
            chosen.set(0);
            begin(&screen, bpm.peek().trim().parse().ok(), working, why, found);
        }
    };
    use_hook({
        let mut listen = listen.clone();
        move || listen(())
    });
    let places: Vec<Place> = found.read().as_ref().map(|found| found.heard.places()).unwrap_or_default();
    let place = places.get(chosen()).cloned();
    let report = found
        .read()
        .as_ref()
        .zip(place.as_ref())
        .and_then(|(found, place)| found.heard.report(place.beat).ok());
    let hear = {
        let (screen, place) = (screen.clone(), place.clone());
        move |()| {
            if let Some(place) = &place {
                screen.run_action(TransportAction::Seek { seconds: place.at }.into());
                screen.run_action(TransportAction::Play.into());
            }
        }
    };
    let lay = {
        let (screen, place) = (screen.clone(), place.clone());
        move |()| {
            let (Some(place), Some(found)) = (&place, &*found.peek()) else {
                return;
            };
            if *screen.project.peek() != found.song {
                why.set("The song changed since. Listen again".into());
                return;
            }
            match found.heard.lay(place.beat, &found.song) {
                Ok(edits) => {
                    screen.run(timeline_view_model::Edit::Together(edits));
                    open.set(false);
                }
                Err(said) => why.set(said),
            }
        }
    };
    let dim = look::SECOND;
    rsx! {
        Dialog { title: "Tempo from the recording", width: 480, over: 9999, onclose: move |()| open.set(false), "data-recorded-tempo": if working() { "listening" } else { "heard" },
            div { style: "display:flex;flex-direction:column;gap:14px;padding:14px 16px;overflow:auto;line-height:1.45;",
                if working() {
                    span { style: "color:{dim};", "Listening to the drums and the bass…" }
                }
                if !why.read().is_empty() {
                    span { role: "alert", style: "color:{look::WARN};", "{why}" }
                }
                if let Some(place) = place {
                    div { style: "display:flex;flex-direction:column;gap:7px;",
                        strong { "Bar 1 is at" }
                        Choices {
                            names: places.iter().take(OFFERED).map(|place| clock(place.at)).collect::<Vec<_>>(),
                            lit: vec![chosen()],
                            mark: "bar-one",
                            onpick: move |n| chosen.set(n),
                        }
                        span { "data-because": "", style: "color:{dim};", {place.because.join(" · ")} }
                    }
                }
                if let Some(report) = report {
                    Told { report }
                }
                label { style: "display:flex;align-items:center;gap:9px;color:{dim};",
                    "Half or double? About"
                    Field { value: bpm(), placeholder: "bpm", oninput: move |text| bpm.set(text), onenter: listen.clone(), style: "width:70px;", "data-about-bpm": "" }
                    Button { disabled: working(), onpress: listen, "Listen again" }
                }
                div { style: "display:flex;gap:9px;justify-content:flex-end;flex-wrap:wrap;",
                    Button { disabled: places.is_empty(), onpress: hear, "data-hear": "", "Hear bar 1" }
                    Button { tone: Tone::Main, disabled: places.is_empty() || working(), onpress: lay, "data-lay-tempo": "", "Use this tempo" }
                }
            }
        }
    }
}

/// The map from the place chosen, and how far to trust it.
#[component]
fn Told(report: Report) -> Element {
    let (slow, middle, fast) = report.tempo;
    let range = if fast - slow < 0.2 {
        format!("{middle:.1} bpm")
    } else {
        format!("{middle:.1} bpm, {slow:.1} to {fast:.1}")
    };
    let from = if report.meters_from_chart { "from the chart" } else { "as heard" };
    let dim = look::SECOND;
    rsx! {
        div { "data-tempo-map": "", style: "display:flex;flex-direction:column;gap:3px;",
            strong { "{report.bars} bars · {range}" }
            span { style: "color:{dim};", {format!("{} {from}", report.meters.join(", "))} }
        }
        div { style: "display:flex;flex-direction:column;gap:5px;",
            for check in report.checks {
                div { key: "{check.name}", "data-check": if check.applies { "applies" } else { "silent" }, style: if check.applies { String::new() } else { format!("color:{dim};") },
                    "{check.name}: {check.found}"
                }
            }
        }
        if !report.differences.is_empty() {
            div { "data-differences": "", style: "display:flex;flex-direction:column;gap:5px;",
                for said in report.differences { span { "{said}" } }
            }
        }
        if !report.look_at.is_empty() {
            span { style: "color:{dim};", {format!("Listen to bars {}", report.look_at.iter().take(4).cloned().collect::<Vec<_>>().join("; "))} }
        }
    }
}

fn begin(screen: &Screen, bpm: Option<f64>, mut working: Signal<bool>, mut why: Signal<String>, mut found: Signal<Option<Found>>) {
    if *working.peek() {
        return;
    }
    why.set(String::new());
    found.set(None);
    let Some(hub) = &screen.platform.hub else {
        why.set("Only the computer with the song's audio can listen to it".into());
        return;
    };
    let engine = hub.borrow().engine().clone();
    let song = screen.project.peek().clone();
    if engine.project.state() != song {
        why.set("Wait for the engine to catch up with the open song".into());
        return;
    }
    working.set(true);
    let listened = song.clone();
    let task = std::thread::spawn(move || engine.listen_for_tempo(&listened, bpm));
    spawn(async move {
        while !task.is_finished() {
            futures_timer::Delay::new(Duration::from_millis(60)).await;
        }
        working.set(false);
        match task.join().unwrap_or_else(|_| Err("Listening stopped".into())) {
            Ok(heard) => found.set(Some(Found {
                heard: Arc::new(heard),
                song,
            })),
            Err(said) => why.set(said),
        }
    });
}

#[cfg(test)]
mod tests;
