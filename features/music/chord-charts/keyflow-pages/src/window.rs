//! Keyflow's window: the family's frame in Keyflow's configuration. The
//! strip's tabs are its spaces (Home, Chart); the control bar its
//! transport and the chart's tempo, meter and key; the centre Home or the
//! engraved chart.

use app_frame::bar::{Divider, Group};
use app_frame::frame::{Frame, use_strip};
use app_frame::look::{DIM, FAINT, Grounds, INK, RIM};
use app_frame::tabs::TabFace;
use app_frame::title::{TitleDrag, TitleSpace};
use app_frame::transport::{Presses, Shown, TransportPill};
use chart::ChartAction;
use dioxus::prelude::*;
use notation_view::{EngravedPage, PageState};

use crate::actions::{Action, SpaceId};
use crate::chart::OpenChart;
use crate::parts::{self, ACCENT};
use crate::state::{Entry, Keyflow};
use crate::theory::shown;

/// Keyflow's window.
///
/// - `library`: the charts Home offers.
/// - `open`: the chart to open on (else the library's first; none: Home).
/// - `saved`: told the chart each time it changes (the app writes it).
#[component]
pub fn KeyflowWindow(
    title: String,
    library: Vec<Entry>,
    open: Option<Entry>,
    saved: Option<EventHandler<OpenChart>>,
    #[props(default)] phone: bool,
    /// Told the window's state once, as it opens: what an agent's commands
    /// run on ([`Keyflow::command`]).
    ready: Option<EventHandler<Keyflow>>,
) -> Element {
    let keyflow = use_hook(|| Keyflow::new(library.clone(), open.clone(), saved));
    use_context_provider(|| keyflow);
    use_hook(move || {
        if let Some(ready) = ready {
            ready.call(keyflow);
        }
    });
    let layout = keyflow.spaces.read().current().layout;
    let space = keyflow.space();
    rsx! {
        div {
            "data-keyflow-window": "{space.id()}",
            style: "position:absolute; inset:0; display:flex; outline:none; background:{Grounds::KEYFLOW.seam}; color:{INK}; font-family:system-ui, sans-serif; font-size:13px;",
            tabindex: "-1",
            onkeydown: move |event: KeyboardEvent| {
                if key_down(keyflow, &event) {
                    event.prevent_default();
                    event.stop_propagation();
                }
            },
            Frame { title, phone, grounds: Grounds::KEYFLOW,
                inside: rsx! { SpaceTabs {} },
                control_bar: rsx! { ControlBar {} },
                layout,
                registry: parts::registry(),
                over: rsx! { HelpSheet {} },
                match space {
                    SpaceId::Home => rsx! { Home {} },
                    SpaceId::Chart => rsx! { ChartCentre {} },
                }
            }
        }
    }
}

/// A key pressed in the window ([`Keyflow::press`]). True when one ran.
fn key_down(keyflow: Keyflow, event: &KeyboardEvent) -> bool {
    let held = event.modifiers();
    keyflow.press(&event.key().to_string(), held.ctrl() || held.meta(), held.alt(), held.shift())
}

/// The spaces as the strip's tabs, right of the traffic lights.
#[component]
fn SpaceTabs() -> Element {
    let keyflow: Keyflow = use_context();
    use_strip("keyflow/spaces", move || rsx! { SpaceStrip { keyflow: Same(keyflow) } });
    rsx! {}
}

/// A value compared by nothing: the strip's renders read the signals inside.
#[derive(Clone, Copy)]
struct Same<T>(T);

impl<T> PartialEq for Same<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn SpaceStrip(keyflow: Same<Keyflow>) -> Element {
    let keyflow = keyflow.0;
    let on = keyflow.space();
    let chart = keyflow.last_page.read().title.clone();
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px; padding:0; min-width:0;",
            TabFace { title: "Home", colour: None, open: on == SpaceId::Home, onpress: move |()| keyflow.run(Action::Space(SpaceId::Home)) }
            TabFace { title: if chart.is_empty() { "Chart".to_owned() } else { chart }, colour: Some(0xE8_47_9A), open: on == SpaceId::Chart, onpress: move |()| keyflow.run(Action::Space(SpaceId::Chart)) }
            TitleSpace {}
            span { style: "flex:none; padding:0 12px; font-size:12px; font-weight:700; letter-spacing:0.04em; color:{ACCENT};", "Keyflow" }
        }
    }
}

/// The transport, then the chart's tempo, meter and key.
#[component]
fn ControlBar() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.last_page.read().clone();
    let tempo = page.tempo.map_or_else(|| "–".to_owned(), |bpm| format!("{bpm:.0}"));
    let key = page.key.clone().unwrap_or_else(|| "–".into());
    let run = move |action: Action| EventHandler::new(move |()| keyflow.run(action));
    rsx! {
        TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; justify-content:center; gap:6px; min-width:0;",
            TransportPill {
                shown: Shown::default(),
                presses: Presses { back: run(Action::Stop), play: run(Action::Play), stop: run(Action::Stop), record: None, forward: run(Action::Stop) },
            }
            Group { mark: "song",
                Cell { name: "BPM", value: tempo }
                Divider {}
                Cell { name: "METER", value: format!("{}/{}", page.meter.0, page.meter.1) }
                Divider {}
                Cell { name: "KEY", value: shown(&key) }
            }
        }
    }
}

#[component]
fn Cell(name: &'static str, value: String) -> Element {
    rsx! {
        div { style: "display:flex; flex-direction:column; align-items:center; justify-content:center; gap:1px; padding:0 12px;",
            span { style: "font-size:15px; line-height:16px; font-weight:600; font-variant-numeric:tabular-nums; color:{INK};", "{value}" }
            span { style: "font-size:9px; line-height:10px; letter-spacing:0.08em; color:{FAINT};", "{name}" }
        }
    }
}

/// The chart engraved and edited on the page; every edit goes through the
/// chart's rule.
#[component]
fn ChartCentre() -> Element {
    let keyflow: Keyflow = use_context();
    let chart = keyflow.chart.read().clone();
    // The last page that read: a chart typed into a state that doesn't
    // read keeps its last engraving up while the text panel says why.
    let page = keyflow.last_page.read().clone();
    let execute = use_callback(move |action: ChartAction| {
        let mut refused = None;
        keyflow.change(|chart| refused = chart.apply(&action).err());
        refused.map_or(Ok(()), |why| Err(why.to_string()))
    });
    let mut told = keyflow.page;
    // What the pointer rests on in the Text panel, outlined on the chart.
    let hint = keyflow.text_hover.read().and_then(|at| {
        let text = keyflow.chart.peek().text.clone();
        let places = chart_document_text::places(&text).ok()?;
        let hinted = crate::link::selected_at(&places, &page, at);
        (hinted != notation_view::gesture::Selected::Nothing).then_some(hinted)
    });
    rsx! {
        div { "data-slot-centre": "chart", style: "position:absolute; inset:0; display:flex; background:#0A0609;",
            EngravedPage {
                text: chart.text.clone(),
                page,
                execute,
                revision: chart.revision,
                song: chart.title.clone(),
                keys: Some(keyflow.keys()),
                hint,
                onstate: move |state: PageState| {
                    if *told.peek() != state {
                        told.set(state);
                    }
                },
            }
        }
    }
}

/// Home: joining a session, then the library's charts.
#[component]
fn Home() -> Element {
    let keyflow: Keyflow = use_context();
    let library = keyflow.library.read().clone();
    rsx! {
        div { "data-home": "", style: "position:absolute; inset:0; overflow:auto; padding:32px 40px; background:#0A0609; color:{INK};",
            div { style: "max-width:720px; display:flex; flex-direction:column; gap:24px;",
                div { style: "padding:16px; border-radius:10px; border:1px solid {RIM}; background:#171016;",
                    div { style: "font-size:16px; font-weight:700;", "Join a session" }
                    div { style: "margin-top:4px; color:{DIM};", "Follow the chart Session is playing, or edit it together. Coming with the shared session." }
                }
                div {
                    div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin-bottom:8px;", "Library" }
                    if library.is_empty() {
                        div { style: "color:{DIM};", "No charts yet" }
                    }
                    for (n, entry) in library.into_iter().enumerate() {
                        div {
                            key: "{n}",
                            "data-library-chart": "{entry.title}",
                            style: "display:flex; align-items:baseline; gap:12px; padding:10px 12px; border-radius:8px; cursor:pointer; border-bottom:1px solid {RIM};",
                            onclick: move |_| keyflow.open(&entry),
                            span { style: "font-size:14px; font-weight:600;", "{entry.title}" }
                            span { style: "flex:1 1 0; min-width:0; color:{FAINT}; font-size:11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{entry.from}" }
                        }
                    }
                }
            }
        }
    }
}

/// `?`: every action and its key.
#[component]
fn HelpSheet() -> Element {
    let keyflow: Keyflow = use_context();
    if !(keyflow.help)() {
        return rsx! {};
    }
    let mut help = keyflow.help;
    rsx! {
        div {
            "data-help": "",
            style: "position:absolute; inset:0; z-index:50; display:flex; align-items:center; justify-content:center; background:rgba(0,0,0,0.55);",
            onclick: move |_| help.set(false),
            div { style: "width:640px; max-height:80%; overflow:auto; padding:18px; border-radius:12px; background:#171016; border:1px solid {RIM}; color:{INK}; \
                          display:grid; grid-template-columns:1fr 1fr; column-gap:24px; row-gap:2px;",
                for action in Action::all() {
                    div { key: "{action.id()}", style: "display:flex; justify-content:space-between; gap:8px; padding:3px 0; font-size:12px; border-bottom:1px solid {RIM};",
                        span { "{action.label()}" }
                        span { style: "color:{ACCENT}; font-family:ui-monospace, monospace;", "{action.key()}" }
                    }
                }
            }
        }
    }
}
