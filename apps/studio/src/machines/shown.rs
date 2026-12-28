//! Where the engine is, at the bottom of the window: this computer or
//! another, how the line there is, and the projects it has.

use std::time::Duration;

use dioxus::prelude::*;

use super::{Do, Line, Shown, There, machines};
use crate::screen::Screen;

/// How things are, looked at four times a second; none in an app without
/// other computers.
pub(crate) fn use_shown() -> Signal<Option<Shown>> {
    let look = || machines().map(|machines| machines.shown());
    let mut shown = use_signal(look);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(Duration::from_millis(250)).await;
            let next = look();
            if *shown.peek() != next {
                shown.set(next);
            }
        }
    });
    shown
}

/// The line in a few words.
pub(super) fn line(there: &There) -> String {
    match there.line {
        Line::Connecting => "Connecting…".into(),
        Line::Dropped => "Connection lost · Joining again…".into(),
        Line::NotLetIn => "Not paired there".into(),
        Line::Up if !there.inside => "Connected".into(),
        Line::Up => {
            if let Some((theirs, ours)) = there.rates_differ {
                return format!("No sound: {theirs} Hz there, {ours} Hz here");
            }
            match (&there.open, &there.opening) {
                (_, Some(name)) => return format!("Opening {name}…"),
                (None, None) => return "No song open there".into(),
                (Some(_), None) => {}
            }
            if !there.sounds {
                return "Waiting for sound…".into();
            }
            let way = there.direct.map(|direct| if direct { "Direct" } else { "Relay" }.to_owned());
            let delay = there.delay_ms.map(|ms| format!("{ms} ms"));
            let said: Vec<String> = delay.into_iter().chain(way).collect();
            if said.is_empty() { "Connected".into() } else { said.join(" · ") }
        }
    }
}

/// What the chip says.
fn label(shown: &Shown) -> String {
    match shown.there.as_ref().filter(|there| there.inside) {
        Some(there) => format!("Engine: {}   ·   {}", there.name, line(there)),
        None => "Engine: This computer".into(),
    }
}

fn act(action: Do) {
    if let Some(machines) = machines() {
        machines.act(action);
    }
}

/// The chip, and the list over it.
#[component]
pub(crate) fn EngineChip() -> Element {
    let shown = use_shown();
    let mut open = use_signal(|| false);
    let screen: Screen = use_context();
    let chrome = theme::current::use_look().chrome;
    // The words alone: the list over it redraws by itself.
    let words = use_memo(move || shown.read().as_ref().map(label));
    let warns = use_memo(move || {
        let shown = shown.read();
        let there = shown.as_ref().and_then(|shown| shown.there.as_ref());
        there.is_some_and(|there| there.inside && (there.line != Line::Up || there.rates_differ.is_some()))
    });
    let Some(words) = words() else { return rsx! {} };
    if screen.platform.home.is_none() {
        return rsx! {};
    }
    let ink = if warns() {
        theme::current::use_look().meters.warn.css()
    } else {
        chrome.text_dim.css()
    };
    rsx! {
        button {
            "data-testid": "engine-chip",
            title: "Where the song is played",
            aria_expanded: open(),
            style: "flex:none; padding:0 12px; font-size:12px; white-space:nowrap; color:{ink}; background:transparent; \
                    border-left:1px solid {chrome.border.css()}; cursor:pointer;",
            onclick: move |_| open.toggle(),
            "{words} ▾"
        }
        if open() {
            EngineList { shown, open }
        }
        super::account::Came { shown }
    }
}

#[component]
fn EngineList(shown: Signal<Option<Shown>>, open: Signal<bool>) -> Element {
    let chrome = theme::current::use_look().chrome;
    let mut open = open;
    let screen: Screen = use_context();
    let settings = crate::screen::use_open_settings_on(&screen);
    super::account::use_looking();
    let Some(now) = shown() else { return rsx! {} };
    let signs_in = now.home.account.as_ref().is_some_and(|account| !account.signed_in);
    let away = now.there.as_ref().is_some_and(|there| there.inside);
    let offers: Vec<_> = now.home.known.iter().filter(|machine| machine.offers).cloned().collect();
    let (dim, rule) = (chrome.text_dim.css(), chrome.border.css());
    rsx! {
        div {
            "data-testid": "engine-list",
            style: "position:absolute; bottom:22px; right:0; width:380px; max-height:70%; overflow-y:auto; z-index:67; display:flex; \
                    flex-direction:column; background:{chrome.surface_raised.css()}; color:{chrome.text.css()}; \
                    border:1px solid {rule}; font-size:13px; padding:6px 0;",
            onclick: move |e| e.stop_propagation(),
            Computer {
                name: "This computer", on: !away, says: "",
                onpress: move |()| { if away { act(Do::Back); } open.set(false); }
            }
            for machine in offers {
                {
                    let there = now.there.clone().filter(|there| there.key == machine.key);
                    let says = there.as_ref().map_or_else(|| super::account::there(&now, &machine).to_owned(), line);
                    let key = machine.key.clone();
                    rsx! {
                        Computer {
                            key: "{machine.key}", name: machine.name, on: there.as_ref().is_some_and(|there| there.inside), says,
                            onpress: move |()| act(Do::Look { key: key.clone() })
                        }
                        if let Some(there) = there { Songs { there, open } }
                    }
                }
            }
            if let Some(problem) = now.problem {
                div { style: "padding:6px 14px; color:{theme::current::use_look().meters.warn.css()}; white-space:normal;", "{problem}" }
            }
            button {
                "data-testid": "engine-pair",
                style: "text-align:left; padding:8px 14px; color:{dim}; background:transparent; cursor:pointer; border-top:1px solid {rule};",
                onclick: move |_| {
                    open.set(false);
                    settings.call(Some(crate::settings::Section::Devices));
                },
                if signs_in { "Sign in to find your computers…" } else { "Your computers…" }
            }
        }
    }
}

#[component]
fn Computer(name: String, on: bool, says: String, onpress: EventHandler<()>) -> Element {
    let chrome = theme::current::use_look().chrome;
    let mark = if on { "●" } else { "○" };
    rsx! {
        button {
            "data-testid": "engine-computer",
            style: "flex:none; display:flex; align-items:center; gap:10px; padding:8px 14px; color:inherit; background:transparent; cursor:pointer; text-align:left;",
            onclick: move |_| onpress.call(()),
            span { style: "width:12px;", "{mark}" }
            span { style: "flex:1; font-weight:600;", "{name}" }
            span { style: "color:{chrome.text_dim.css()}; font-size:12px;", "{says}" }
        }
    }
}

const SMALL: &str = "flex:none; padding:3px 9px; border-radius:5px; font-size:12px; color:inherit; cursor:pointer;";

/// What's on that computer, and how it's heard from there.
#[component]
fn Songs(there: There, open: Signal<bool>) -> Element {
    let chrome = theme::current::use_look().chrome;
    let mut open = open;
    let button = format!(
        "{SMALL}background:{};border:1px solid {};",
        chrome.surface.css(),
        chrome.border.css()
    );
    let dim = chrome.text_dim.css();
    let row = "display:flex; align-items:center; gap:8px; padding:4px 14px 4px 36px;";
    let elsewhere = there.open.clone().filter(|_| !there.inside);
    rsx! {
        if there.inside {
            div { style: "{row}",
                span { style: "flex:1; color:{dim};", "Listen" }
                for (closely, words) in [(false, "Mixing"), (true, "Closely")] {
                    button {
                        "data-testid": "engine-listen-{words}",
                        title: if closely { "A second and a half behind, so nothing the line does is heard" } else { "As little behind as the line allows" },
                        style: if there.closely == closely { format!("{button}border-color:{};", chrome.accent.css()) } else { button.clone() },
                        onclick: move |_| act(Do::Listen { closely }),
                        "{words}"
                    }
                }
            }
        }
        if let Some(name) = elsewhere {
            div { style: "{row}",
                span { style: "flex:1; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{name}" }
                button {
                    "data-testid": "engine-join", style: "{button}",
                    onclick: move |_| { act(Do::Join); open.set(false); },
                    "Open there now · Join"
                }
            }
        }
        if let Some(name) = &there.opening {
            div { style: "{row} color:{dim};", "Opening {name}…" }
        }
        for project in there.projects {
            div { key: "{project.id}", "data-testid": "engine-project", style: "{row}",
                span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", title: "{project.name}", "{project.name}" }
                if there.inside && there.open_id == Some(project.id) {
                    span { style: "color:{dim}; font-size:12px;", "Open now" }
                }
                for (copy, words) in [(false, "Open"), (true, "Open a copy")].into_iter().filter(|(copy, _)| *copy || !there.inside || there.open_id != Some(project.id)) {
                    button {
                        style: "{button}",
                        onclick: move |_| { act(Do::Open { project: project.id, copy }); open.set(false); },
                        "{words}"
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there() -> There {
        There {
            key: String::new(),
            name: "Studio".into(),
            line: Line::Up,
            open: Some("A song".into()),
            open_id: None,
            opening: None,
            projects: Vec::new(),
            inside: true,
            closely: false,
            sounds: true,
            direct: Some(true),
            delay_ms: Some(62),
            round_trip_ms: Some(12),
            breaks: 0,
            rates_differ: None,
        }
    }

    #[test]
    fn the_line_is_said_in_a_few_words() {
        assert_eq!(line(&there()), "62 ms · Direct");
        let relay = There {
            direct: Some(false),
            ..there()
        };
        assert_eq!(line(&relay), "62 ms · Relay");
        let between = There { direct: None, ..there() };
        assert_eq!(line(&between), "62 ms");
        let none = There { open: None, ..there() };
        assert_eq!(line(&none), "No song open there");
        let silent = There { sounds: false, ..there() };
        assert_eq!(line(&silent), "Waiting for sound…");
        let dropped = There {
            line: Line::Dropped,
            ..there()
        };
        assert_eq!(line(&dropped), "Connection lost · Joining again…");
        let rates = There {
            rates_differ: Some((48_000, 44_100)),
            ..there()
        };
        assert_eq!(line(&rates), "No sound: 48000 Hz there, 44100 Hz here");
    }
}
