//! Where the engine is, at the bottom of the window: this computer or
//! another, how the line there is, and the projects it has.

use std::time::Duration;

use dioxus::prelude::*;
use elsewhere_view::{Known, Line, There, line};
use launcher_model::RunningOrder;
use setlist::SetlistId;

use super::account::Ask;
use super::{Do, Shown, machines};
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

/// What the chip says.
fn label(shown: &Shown) -> String {
    match shown.there.as_ref().filter(|there| there.inside) {
        Some(there) => format!("Engine: {}   ·   {}", there.name, line(there)),
        None => "Engine: This computer".into(),
    }
}

/// The person's other computers as `elsewhere-view` shows them, on a phone's
/// pages.
pub(crate) fn use_known() -> Memo<Known> {
    let shown = use_shown();
    use_memo(move || {
        let Some(shown) = &*shown.read() else { return Known::default() };
        let account = shown.home.account.as_ref();
        let by_code_only = || account.and_then(super::account::by_code_only);
        Known {
            account: account.and_then(super::account::listed),
            me: account.and_then(|signed| super::account::writer(signed, &crate::agent_devices::host_name())),
            computers: shown.home.known.clone(),
            pairing: shown.pairing.clone(),
            problem: shown.problem.clone().or_else(|| shown.home.problem.clone()).or_else(by_code_only),
            there: shown.there.clone(),
        }
    })
}

/// The set of one song that a song elsewhere is on a phone's pages; none
/// while the one here is this device's, or its own isn't here yet.
pub(crate) fn as_a_set(known: &Known) -> Option<RunningOrder> {
    let there = known.there.as_ref().filter(|there| there.inside && there.opening.is_none())?;
    let id = SetlistId(elsewhere_view::SET.into());
    let song = there.open.as_ref().or(there.closed.as_ref().map(|(_, name)| name));
    Some(RunningOrder::of_one(id, there.name.clone(), song?.clone()))
}

/// What's pressed there, done.
pub(crate) fn pressed(asked: elsewhere_view::Do) {
    use elsewhere_view::Do as Asked;
    // A phone's songs are its own: the account's others don't open them.
    let account = |ask| Do::Account { ask };
    act(match asked {
        Asked::SignIn => account(Ask::SignIn {
            offer: false,
            when_closed: false,
        }),
        Asked::Confirm => account(Ask::Confirm),
        Asked::SignOut => account(Ask::SignOut),
        Asked::Pair { code } => Do::Pair { code },
        Asked::Forget { key } => Do::Forget { key },
        Asked::Look { key } => Do::Look { key },
        Asked::Open { project, copy } => Do::Open { project, copy },
        Asked::New { name, bpm } => Do::New { name, bpm },
        Asked::Join => Do::Join,
        Asked::Back => Do::Back,
        Asked::Listen { closely } => Do::Listen { closely },
        Asked::Undisturbed { on } => {
            if let Some(machines) = machines() {
                machines.undisturbed(on);
            }
            return;
        }
    });
}

/// The line to the computer the song is on, for a phone's pages.
pub(crate) fn use_far() -> Memo<Option<session_touch::Far>> {
    let known = use_known();
    use_memo(move || {
        let known = known.read();
        let there = known.there.as_ref().filter(|there| there.inside)?;
        Some(session_touch::Far {
            project: there.open_id.map(|id| (there.key.clone(), id)),
            delay_ms: there.delay_ms,
            name: there.name.clone(),
            says: there.mark(),
            asks: there.asks_for_a_tap(),
            cut: there.is_cut_off(),
            heard: there.is_heard(),
            closed: there.to_open_again().map(|(_, song)| session_touch::Closed {
                song: song.clone(),
                opens: there.opening.is_some(),
                problem: known.problem.clone(),
            }),
        })
    })
}

/// The song that computer closed, asked for again.
pub(crate) fn open_again() {
    let there = machines().and_then(|machines| machines.shown().there);
    if let Some((project, _)) = there.and_then(|there| there.to_open_again().cloned()) {
        act(Do::Open { project, copy: false });
    }
}

/// The list of them on a phone's Home.
#[component]
pub(crate) fn Computers() -> Element {
    let known = use_known();
    rsx! { elsewhere_view::Computers { known, on: pressed } }
}

/// The song's line to its computer, under its name on a phone: `always`, or
/// while there's more to it than its sign says. Nothing for a song that's here.
#[component]
pub(crate) fn Elsewhere(always: bool) -> Element {
    let known = use_known();
    let known = known.read();
    let Some(there) = known.there.clone().filter(|there| there.inside && (always || there.wants_a_row())) else {
        return rsx! {};
    };
    rsx! {
        div { style: "padding:0 12px 4px", elsewhere_view::SongLine { there, on: pressed } }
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
            // The press is the chip's: the list shuts on any other.
            onmousedown: move |e| e.stop_propagation(),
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
    // Shut by a press anywhere else in the window, as the kit's menus.
    let presses = try_use_context::<components::WindowPresses>();
    let opened = use_hook(|| presses.map(|presses| *presses.0.peek()));
    use_effect(move || {
        if presses.map(|presses| (presses.0)()) != opened {
            open.set(false);
        }
    });
    let Some(now) = shown() else { return rsx! {} };
    let signs_in = now.home.account.as_ref().is_some_and(|account| !account.signed_in);
    let away = now.there.as_ref().is_some_and(|there| there.inside);
    let unified = crate::launch::product() == crate::launch::Product::Session;
    let offers: Vec<_> = now
        .home
        .known
        .iter()
        .filter(|machine| machine.offers && !unified)
        .cloned()
        .collect();
    let (dim, rule) = (chrome.text_dim.css(), chrome.border.css());
    rsx! {
        crate::dialogs::Escape { close: move |_| open.set(false) }
        div {
            "data-testid": "engine-list",
            style: "position:absolute; bottom:26px; right:6px; width:380px; max-height:70%; overflow-y:auto; z-index:67; display:flex; \
                    flex-direction:column; background:#1d1e22; color:{chrome.text.css()}; border:1px solid #34363c; border-radius:9px; \
                    box-shadow:0 10px 28px rgba(0,0,0,0.45); font-size:13px; padding:5px 0;",
            onmousedown: move |e| e.stop_propagation(),
            onclick: move |e| e.stop_propagation(),
            Computer {
                name: "This computer", on: !away, says: "",
                onpress: move |()| { if away { act(Do::Back); } open.set(false); }
            }
            if unified && let Some(there) = now.there.clone().filter(|there| there.inside) {
                Listening { there }
            }
            div { style: "padding:0 14px 0 36px;", crate::people_here::PeopleHere {} }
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

/// A song on that computer, in its list.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    /// Its number, for one it offers.
    project: Option<u64>,
    is_open: bool,
}

/// Its songs, each once: the open one is among those it offers, or on top.
fn rows(there: &There) -> Vec<Row> {
    let offered = there.projects.iter().map(|project| Row {
        name: project.name.clone(),
        project: Some(project.id),
        is_open: there.open_id == Some(project.id),
    });
    let mut rows: Vec<Row> = offered.collect();
    if let Some(name) = there.open.clone().filter(|_| !rows.iter().any(|row| row.is_open)) {
        rows.insert(
            0,
            Row {
                name,
                project: None,
                is_open: true,
            },
        );
    }
    rows
}

const SMALL: &str = "flex:none; padding:3px 9px; border-radius:5px; font-size:12px; color:inherit; cursor:pointer;";

#[component]
fn Listening(there: There) -> Element {
    let chrome = theme::current::use_look().chrome;
    let button = format!(
        "{SMALL}background:{};border:1px solid {};",
        chrome.surface.css(),
        chrome.border.css()
    );
    let dim = chrome.text_dim.css();
    let row = "display:flex; align-items:center; gap:8px; padding:4px 14px 4px 36px;";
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
    }
}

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
    rsx! {
        Listening { there: there.clone() }
        if let Some(name) = &there.opening {
            div { style: "{row} color:{dim};", "Opening {name}…" }
        } else if there.line == Line::Up {
            NewSong { button: button.clone(), row, open }
        }
        for Row { name, project, is_open } in rows(&there) {
            div { key: "{project:?}", "data-testid": "engine-project", style: "{row}",
                // Its state under it: beside three things, a name has no room.
                div { style: "flex:1; min-width:0;",
                    div { style: "overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", title: "{name}", "{name}" }
                    if is_open {
                        div { style: "color:{dim}; font-size:12px;", if there.inside { "Open now" } else { "Open there now" } }
                    }
                }
                if is_open && !there.inside {
                    button {
                        "data-testid": "engine-join", style: "{button}",
                        onclick: move |_| { act(Do::Join); open.set(false); },
                        "Join"
                    }
                }
                if let Some(project) = project {
                    for (copy, words) in [(false, "Open"), (true, "Open a copy")].into_iter().filter(|(copy, _)| *copy || !is_open) {
                        button {
                            style: "{button}",
                            onclick: move |_| { act(Do::Open { project, copy }); open.set(false); },
                            "{words}"
                        }
                    }
                }
            }
        }
    }
}

/// A new song on that computer: its name and its tempo, and it's opened.
#[component]
fn NewSong(button: String, row: &'static str, open: Signal<bool>) -> Element {
    let chrome = theme::current::use_look().chrome;
    let mut open = open;
    let mut asks = use_signal(|| false);
    let mut name = use_signal(String::new);
    let mut bpm = use_signal(|| "120".to_owned());
    if !asks() {
        return rsx! {
            div { style: "{row}",
                button { "data-testid": "engine-new", style: "{button}", onclick: move |_| asks.set(true), "New song…" }
            }
        };
    }
    let field = format!(
        "min-width:0; padding:4px 8px; border-radius:5px; font-size:13px; color:inherit; background:{}; border:1px solid {};",
        chrome.surface.css(),
        chrome.border.css()
    );
    let tempo = elsewhere_view::tempo(&bpm.read());
    let mut make = move || {
        if let Some(bpm) = elsewhere_view::tempo(&bpm.peek()) {
            act(Do::New {
                name: name.peek().trim().to_owned(),
                bpm: Some(bpm),
            });
            asks.set(false);
            open.set(false);
        }
    };
    let mut pressed = move |event: Event<KeyboardData>| {
        event.stop_propagation();
        match event.key().to_string().as_str() {
            "Enter" => make(),
            "Escape" => asks.set(false),
            _ => {}
        }
    };
    rsx! {
        div { style: "{row}",
            input { "data-testid": "engine-new-name", style: "{field} flex:1;", placeholder: "Name of the new song", aria_label: "Name of the new song", value: "{name}",
                onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                oninput: move |event| name.set(event.value()), onkeydown: move |event| pressed(event) }
            input { "data-testid": "engine-new-tempo", style: "{field} width:52px; flex:none;", title: "Beats a minute, 20 to 400", aria_label: "Tempo, beats a minute", value: "{bpm}",
                oninput: move |event| bpm.set(event.value()), onkeydown: move |event| pressed(event) }
            button { "data-testid": "engine-new-make", style: "{button}", disabled: tempo.is_none(), onclick: move |_| make(), "Make it" }
        }
    }
}

#[cfg(test)]
mod tests {
    use home_machine::desk::Offered;

    use super::*;

    fn there(open: Option<(u64, &str)>) -> There {
        let offered = |(id, name): (u64, &str)| Offered {
            id,
            name: name.into(),
            at_ms: 0,
        };
        There {
            open: open.map(|(_, name)| name.into()),
            open_id: open.map(|(id, _)| id),
            projects: [(1, "A song"), (2, "Another")].map(offered).into(),
            ..There::called("k".into(), "Studio".into())
        }
    }

    /// The names in the list, the open one's marked.
    fn listed(there: &There) -> Vec<String> {
        let mark = |row: Row| format!("{}{}", row.name, if row.is_open { " *" } else { "" });
        rows(there).into_iter().map(mark).collect()
    }

    #[test]
    fn the_song_open_there_is_listed_once() {
        assert_eq!(listed(&there(None)), ["A song", "Another"]);
        assert_eq!(listed(&there(Some((2, "Another")))), ["A song", "Another *"]);
        assert_eq!(
            listed(&there(Some((3, "Untitled")))),
            ["Untitled *", "A song", "Another"],
            "one it doesn't offer"
        );
    }
}

/// The launcher has one list. Only a press can start a visit.
///
/// An app that lists none (not `listing`) asks nobody and offers none.
pub(crate) fn use_library(known: Memo<Known>, listing: bool) {
    use elsewhere_view::Library;
    use launcher_view::OtherSessions;
    let mut cached = use_signal(|| {
        machines()
            .filter(|_| listing)
            .and_then(|m| std::fs::read(m.folder.join("other-sessions.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<Library>(&bytes).ok())
            .unwrap_or_default()
    });
    let mut pending = use_signal(|| None::<(String, u64)>);
    let list = use_memo(move || cached.read().list(&known.read(), pending.read().as_ref()));
    use_future(move || async move {
        if !listing {
            return;
        }
        loop {
            if let Some(m) = machines() {
                let devices = known.peek().clone();
                let mut next = cached.peek().clone();
                next.retain(&devices);
                let (send, receive) = std::sync::mpsc::channel();
                for device in devices.computers.into_iter().filter(|d| d.offers) {
                    let send = send.clone();
                    super::apart(move || {
                        let result = m.remote.library(&device.key);
                        _ = send.send((device.key, result));
                    });
                }
                drop(send);
                loop {
                    match receive.try_recv() {
                        Ok((key, Err(studio_assembly::remote::AskError::Refused(_)))) => next.refused(&key),
                        Ok((key, result)) => next.heard(&key, result.ok()),
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            futures_timer::Delay::new(Duration::from_millis(100)).await;
                            continue;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                    }
                    if *cached.peek() != next {
                        cached.set(next.clone());
                    }
                }
                next.retain(&known.peek());
                if *cached.peek() != next {
                    cached.set(next.clone());
                }
                super::apart(move || {
                    let file = m.folder.join("other-sessions.json");
                    if let Ok(bytes) = serde_json::to_vec(&next)
                        && std::fs::read(&file).ok().as_ref() != Some(&bytes)
                    {
                        use std::io::Write as _;
                        let mut options = std::fs::File::options();
                        options.create(true).write(true).truncate(true);
                        #[cfg(unix)]
                        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                        if let Ok(mut output) = options.open(file) {
                            _ = output.write_all(&bytes);
                        }
                    }
                });
            }
            futures_timer::Delay::new(Duration::from_secs(30)).await;
        }
    });
    let mut connect = move |key: String, which: super::Which, id: u64| {
        let Some(m) = machines() else { return };
        if pending.peek().is_some() {
            return;
        }
        pending.set(Some((key.clone(), id)));
        let (send, receive) = std::sync::mpsc::channel();
        super::apart(move || {
            match m.look(&key) {
                Ok(()) if m.visit().is_some_and(|visit| visit.key == key) => m.goes(which),
                Ok(()) => {}
                Err(why) => m.say(Err(why)),
            }
            _ = send.send(());
        });
        spawn(async move {
            while matches!(receive.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                futures_timer::Delay::new(Duration::from_millis(50)).await;
            }
            pending.set(None);
        });
    };
    let offered = move || OtherSessions {
        create_here: true,
        set: elsewhere_view::SET,
        settings: Callback::new(move |()| rsx! { Computers {} }),
        list,
        open: Callback::new(move |device: launcher_model::OnDevice| {
            let which = if device.open {
                super::Which::Open(Some(device.project))
            } else {
                super::Which::Offered(device.project, false)
            };
            connect(device.key, which, device.project);
        }),
        copy: Callback::new(move |device: launcher_model::OnDevice| {
            connect(device.key, super::Which::Offered(device.project, true), device.project)
        }),
        new: Callback::new(move |(key, name, bpm)| connect(key, super::Which::New(name, Some(bpm)), 0)),
        leave: Callback::new(move |()| act(Do::Back)),
        pause: Callback::new(move |()| {
            if let Some(m) = machines().filter(|m| m.is_away()) {
                _ = transport::Transport::execute(&*m.engine.transport, transport::TransportAction::Stop);
            }
        }),
    };
    use_hook(|| listing.then(|| provide_context(offered())));
}
